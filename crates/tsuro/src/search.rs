//! Busca textual no documento: consulta, hits e mapeamento de bytes.
//!
//! Extraído de `session.rs` sem mudança de comportamento: `Search` guarda a
//! consulta e os hits ordenados por (página, byte inicial); `find_hits` acha
//! ranges case-insensitive em `TextLayer.plain` e resolve cada um para um
//! `Quad` caminhando os clusters dos glifos.

use crate::page::{Glyph, PageNo, Quad, TextLayer};
use crate::session::TextRange;
use unicode_normalization::UnicodeNormalization;

/// Teto de hits da busca do documento: consulta comum não materializa
/// centenas de milhares de hits nem deixa a UI varrer todos a cada frame.
pub(crate) const MAX_SEARCH_HITS: usize = 2_000;

#[derive(Debug, Clone)]
pub struct Search {
    query: String,
    hits: Vec<Hit>,
    current: Option<usize>,
    truncated: bool,
    incomplete: bool,
}

impl Search {
    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn hits(&self) -> &[Hit] {
        &self.hits
    }

    /// Índice do hit atual (Enter/F3); `None` = digitando, sem seleção.
    pub fn current(&self) -> Option<usize> {
        self.current
    }

    pub fn current_hit(&self) -> Option<&Hit> {
        self.current.and_then(|i| self.hits.get(i))
    }

    /// `true` quando o teto de [`MAX_SEARCH_HITS`] cortou o total.
    pub fn truncated(&self) -> bool {
        self.truncated
    }

    /// `true` quando alguma página que a busca varreu teve o texto lido só em
    /// parte: o total encontrado não cobre o documento todo.
    pub fn incomplete(&self) -> bool {
        self.incomplete
    }

    /// Idem, só quando `partial`: página densa fora da busca ou texto cortado
    /// no teto derrubaram a cobertura do documento.
    pub(crate) fn mark_text_partial(&mut self, partial: bool) {
        self.incomplete |= partial;
    }

    /// Passo com wrap: do vazio, +1 vai ao primeiro e −1 ao último.
    ///
    /// Numa busca truncada o fim da lista não é o fim do documento: a borda
    /// para em vez de dar a volta, porque voltar ao primeiro hit em silêncio
    /// faria o usuário achar que percorreu tudo.
    pub(crate) fn step(&mut self, delta: i32) {
        if self.hits.is_empty() {
            self.current = None;
            return;
        }
        let len = self.hits.len() as i32;
        let next = match self.current {
            None if delta >= 0 => 0,
            None => len - 1,
            Some(i) => {
                let raw = i as i32 + delta;
                if self.truncated && (raw < 0 || raw >= len) {
                    i as i32
                } else {
                    raw.rem_euclid(len)
                }
            }
        };
        self.current = Some(next as usize);
    }

    /// Ancora o hit atual direto no índice (confirmação do `DocHit`), sem
    /// caminhar de passo em passo.
    pub(crate) fn select(&mut self, index: usize) {
        if index < self.hits.len() {
            self.current = Some(index);
        }
    }

    pub(crate) fn derive(query: &str, pages: &[Option<TextLayer>]) -> Self {
        Self::derive_capped(query, pages, MAX_SEARCH_HITS)
    }

    /// Como `derive`, mas para após `cap` hits: a paleta lista com teto
    /// por fonte, sem varrer o documento inteiro a cada tecla (F2).
    pub(crate) fn derive_capped(query: &str, pages: &[Option<TextLayer>], cap: usize) -> Self {
        if query.is_empty() || cap == 0 {
            return Search {
                query: query.to_string(),
                hits: Vec::new(),
                current: None,
                truncated: false,
                incomplete: false,
            };
        }
        let mut hits = Vec::new();
        let mut stopped = false;
        for layer in pages.iter().flatten() {
            // Teto restante desde a varredura: a página para de produzir no
            // limite em vez de materializar todos os hits para o truncate.
            let remaining = cap.saturating_sub(hits.len());
            let (page_hits, more) = find_hits_capped(query, layer, remaining);
            hits.extend(page_hits);
            if more {
                stopped = true;
                break;
            }
        }
        hits.sort_by_key(|hit| (hit.page.index(), hit.range.start));
        Search {
            query: query.to_string(),
            hits,
            current: None,
            truncated: stopped,
            incomplete: false,
        }
    }

    pub(crate) fn extend_page(&mut self, layer: &TextLayer) {
        if self.query.is_empty() {
            return;
        }
        let page_idx = layer.page.index();
        let cur = self.current_hit().map(|hit| (hit.page, hit.range));
        self.hits.retain(|hit| hit.page != layer.page);
        // O teto vale também aqui: a página chega tarde e não pode materializar
        // todos os hits só para o truncate abaixo descartá-los.
        let (mut page_hits, more) = find_hits_capped(&self.query, layer, MAX_SEARCH_HITS);
        page_hits.sort_by_key(|hit| hit.range.start);
        let pos = self
            .hits
            .partition_point(|hit| (hit.page.index(), hit.range.start) < (page_idx, 0));
        self.hits.splice(pos..pos, page_hits);
        if more || self.hits.len() > MAX_SEARCH_HITS {
            self.hits.truncate(MAX_SEARCH_HITS);
            self.truncated = true;
        }
        self.current = cur.and_then(|(page, range)| {
            self.hits
                .iter()
                .position(|hit| hit.page == page && hit.range == range)
        });
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Hit {
    pub page: PageNo,
    pub range: TextRange,
    pub quad: Quad,
}

/// Agulha na mesma forma do dobrado da página: NFC e minúscula. Regra única
/// para ASCII e texto misto — a página inteira já chega dobrada, então o que
/// sobra por tecla é só esta dobra curta e o `str::find`.
fn fold_query(query: &str) -> String {
    query
        .chars()
        .nfc()
        .flat_map(char::to_lowercase)
        .collect::<String>()
}

fn case_insensitive_byte_ranges(
    layer: &TextLayer,
    needle: &str,
    cap: usize,
) -> (Vec<(usize, usize)>, bool) {
    let needle_fold = fold_query(needle);
    if needle_fold.is_empty() {
        return (Vec::new(), false);
    }
    let hay = layer.folded();
    let mut out = Vec::new();
    let mut from = 0usize;
    while let Some(rel) = hay[from..].find(&needle_fold) {
        if out.len() == cap {
            return (out, true);
        }
        let start = from + rel;
        // Solapado como o caminho ASCII antigo (`aaa` casa `aa` duas vezes),
        // agora pulando char a char: o dobrado é UTF-8 e cortar em
        // `start + 1` pode cair no meio de um char.
        from = next_boundary(hay, start + 1);
        out.push(layer.plain_range(start, start + needle_fold.len()));
    }
    (out, false)
}

fn next_boundary(text: &str, at: usize) -> usize {
    let mut at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at += 1;
    }
    at
}

/// Sem teto, só para os testes: o código de produção sempre passa um `cap`.
#[cfg(test)]
fn find_hits(query: &str, layer: &TextLayer) -> Vec<Hit> {
    find_hits_capped(query, layer, usize::MAX).0
}

/// Varre a página e para em `cap` hits; o `bool` diz se ela tinha mais.
/// O teto vale desde a varredura: nenhum range além dele é materializado.
fn find_hits_capped(query: &str, layer: &TextLayer, cap: usize) -> (Vec<Hit>, bool) {
    let (ranges, more) = case_insensitive_byte_ranges(layer, query, cap);
    let mut hits = Vec::with_capacity(ranges.len());
    let mut glyph_idx = 0usize;
    let mut byte_cursor = 0usize;
    for (start, end) in ranges {
        let quad =
            quads_for_range_monotonic(&layer.glyphs, start, end, &mut glyph_idx, &mut byte_cursor);
        hits.push(Hit {
            page: layer.page,
            range: TextRange { start, end },
            quad,
        });
    }
    (hits, more)
}

pub(crate) fn quads_for_range_monotonic(
    glyphs: &[Glyph],
    start: usize,
    end: usize,
    glyph_idx: &mut usize,
    byte_cursor: &mut usize,
) -> Quad {
    while *glyph_idx < glyphs.len() {
        let next = *byte_cursor + glyphs[*glyph_idx].byte_len();
        if next > start {
            break;
        }
        *byte_cursor = next;
        *glyph_idx += 1;
    }
    let mut acc: Option<Quad> = None;
    let mut cursor = *byte_cursor;
    for glyph in &glyphs[*glyph_idx..] {
        let next = cursor + glyph.byte_len();
        if cursor < end && next > start {
            acc = Some(match acc {
                None => glyph.quad(),
                Some(q) => q.union(glyph.quad()),
            });
        }
        cursor = next;
        if cursor >= end {
            break;
        }
    }
    acc.unwrap_or(Quad::from_rect(0.0, 0.0, 0.0, 0.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page::{Glyph, PageNo, Quad, TextLayer};

    #[test]
    fn search_keeps_portuguese_accents() {
        let layer = TextLayer::new(
            PageNo::first(),
            "texto ação extra".into(),
            vec![Glyph::new(
                "texto ação extra",
                Quad::from_rect(0.0, 0.0, 10.0, 10.0),
            )],
        );
        let hits = Search::derive("ação", &[Some(layer.clone())]);
        assert_eq!(hits.hits().len(), 1);
        let none = Search::derive("acao", &[Some(layer)]);
        assert!(none.hits().is_empty());
    }

    #[test]
    fn lazy_search_skips_unloaded_pages() {
        let layer = TextLayer::new(
            PageNo::first(),
            "texto ação extra".into(),
            vec![Glyph::new(
                "texto ação extra",
                Quad::from_rect(0.0, 0.0, 10.0, 10.0),
            )],
        );
        let mut pages: Vec<Option<TextLayer>> = vec![None; 200];
        pages[0] = Some(layer);
        let hits = Search::derive("ação", &pages);
        assert_eq!(hits.hits().len(), 1);
        assert_eq!(pages.len(), 200);
    }

    #[test]
    fn search_many_unicode_matches_share_glyph_walk() {
        let mut glyphs = Vec::new();
        let mut plain = String::new();
        for _ in 0..50 {
            plain.push_str("ação ");
            glyphs.push(Glyph::new("ação ", Quad::from_rect(0.0, 0.0, 10.0, 10.0)));
        }
        let layer = TextLayer::new(PageNo::first(), plain, glyphs);
        let hits = find_hits("ação", &layer);
        assert_eq!(hits.len(), 50);
    }

    #[test]
    fn search_overlapping_ranges_keep_glyph_quads() {
        let layer = TextLayer::new(
            PageNo::first(),
            "aa".into(),
            vec![
                Glyph::new("a", Quad::from_rect(0.0, 0.0, 1.0, 1.0)),
                Glyph::new("a", Quad::from_rect(1.0, 0.0, 2.0, 1.0)),
            ],
        );
        let hits = find_hits("aa", &layer);
        assert_eq!(hits.len(), 1);
        assert!(hits[0].quad.x1 > 1.0);
    }

    #[test]
    fn step_wraps_and_first_prev_goes_last() {
        let layer = TextLayer::new(
            PageNo::first(),
            "a a a".into(),
            vec![Glyph::new("a a a", Quad::from_rect(0.0, 0.0, 10.0, 10.0))],
        );
        let mut search = Search::derive("a", &[Some(layer)]);
        assert_eq!(search.hits().len(), 3);
        assert_eq!(search.current(), None);
        search.step(1);
        assert_eq!(search.current(), Some(0));
        search.step(1);
        assert_eq!(search.current(), Some(1));
        search.step(1);
        assert_eq!(search.current(), Some(2));
        search.step(1);
        assert_eq!(search.current(), Some(0), "wrap no fim");
        search.step(-1);
        assert_eq!(search.current(), Some(2), "wrap no início");
        let mut fresh = Search::derive(
            "a",
            &[Some(TextLayer::new(
                PageNo::first(),
                "a a".into(),
                vec![Glyph::new("a a", Quad::from_rect(0.0, 0.0, 10.0, 10.0))],
            ))],
        );
        fresh.step(-1);
        assert_eq!(fresh.current(), Some(1), "Shift+Enter abre no último");
        let mut empty = Search::derive("", &[]);
        empty.step(1);
        assert_eq!(empty.current(), None);
    }

    #[test]
    fn extend_page_preserves_current_hit() {
        let first = TextLayer::new(
            PageNo::first(),
            "nada aqui".into(),
            vec![Glyph::new(
                "nada aqui",
                Quad::from_rect(0.0, 0.0, 10.0, 10.0),
            )],
        );
        let mut search = Search::derive("alvo", &[Some(first)]);
        assert!(search.hits().is_empty());
        let second = TextLayer::new(
            PageNo::from_index(1),
            "um alvo só".into(),
            vec![Glyph::new(
                "um alvo só",
                Quad::from_rect(0.0, 0.0, 10.0, 10.0),
            )],
        );
        search.extend_page(&second);
        assert_eq!(search.hits().len(), 1);
        search.step(1);
        assert_eq!(search.current(), Some(0));
        // Página anterior chega depois: o hit atual segue o mesmo trecho.
        let zero = TextLayer::new(
            PageNo::first(),
            "alvo no início".into(),
            vec![Glyph::new(
                "alvo no início",
                Quad::from_rect(0.0, 0.0, 10.0, 10.0),
            )],
        );
        search.extend_page(&zero);
        assert_eq!(search.hits().len(), 2);
        assert_eq!(search.current(), Some(1));
        assert_eq!(
            search.current_hit().map(|hit| hit.page),
            Some(PageNo::from_index(1))
        );
    }

    #[test]
    fn decomposed_acute_keeps_x_quad_on_x() {
        // #79: `e` + combining + `x` sem a segunda NFC — o `x` cai no glifo
        // do `x`, nunca no acento.
        let e = Quad::from_rect(0.0, 0.0, 10.0, 10.0);
        let accent = Quad::from_rect(10.0, 0.0, 20.0, 10.0);
        let x = Quad::from_rect(20.0, 0.0, 30.0, 10.0);
        let layer = TextLayer::new(
            PageNo::first(),
            "e\u{301}x".into(),
            vec![
                Glyph::new("e", e),
                Glyph::new("\u{301}", accent),
                Glyph::new("x", x),
            ],
        );
        assert_eq!(layer.plain.len(), 4, "sem NFC o plain soma os clusters");
        let hits = find_hits("x", &layer);
        assert_eq!(hits.len(), 1);
        assert_eq!((hits[0].quad.x0, hits[0].quad.x1), (20.0, 30.0));
    }

    #[test]
    fn nfc_query_matches_nfd_text() {
        let layer = TextLayer::new(
            PageNo::first(),
            "e\u{301}x".into(),
            vec![Glyph::new(
                "e\u{301}x",
                Quad::from_rect(0.0, 0.0, 30.0, 10.0),
            )],
        );
        let hits = find_hits("\u{e9}", &layer);
        assert_eq!(hits.len(), 1, "NFC é vs NFD e+combining");
    }

    #[test]
    fn nfd_query_matches_nfc_text() {
        let layer = TextLayer::new(
            PageNo::first(),
            "\u{e9}x".into(),
            vec![Glyph::new("\u{e9}x", Quad::from_rect(0.0, 0.0, 30.0, 10.0))],
        );
        let hits = find_hits("e\u{301}", &layer);
        assert_eq!(hits.len(), 1, "NFD e+combining vs NFC é");
    }

    #[test]
    fn ascii_case_insensitive_uses_plain_byte_offsets() {
        let layer = TextLayer::new(
            PageNo::first(),
            "The the THE".into(),
            vec![Glyph::new(
                "The the THE",
                Quad::from_rect(0.0, 0.0, 30.0, 10.0),
            )],
        );
        let ranges: Vec<(usize, usize)> = find_hits("the", &layer)
            .iter()
            .map(|hit| (hit.range.start, hit.range.end))
            .collect();
        assert_eq!(ranges, vec![(0, 3), (4, 7), (8, 11)]);
        let upper: Vec<(usize, usize)> = find_hits("THE", &layer)
            .iter()
            .map(|hit| (hit.range.start, hit.range.end))
            .collect();
        assert_eq!(upper, ranges, "caixa da agulha não muda o resultado");
    }

    #[test]
    fn ascii_fast_path_keeps_overlapping_matches() {
        let layer = TextLayer::new(
            PageNo::first(),
            "aaaa".into(),
            vec![Glyph::new("aaaa", Quad::from_rect(0.0, 0.0, 4.0, 10.0))],
        );
        let ranges: Vec<(usize, usize)> = find_hits("aa", &layer)
            .iter()
            .map(|hit| (hit.range.start, hit.range.end))
            .collect();
        assert_eq!(ranges, vec![(0, 2), (1, 3), (2, 4)]);
    }

    #[test]
    fn unicode_fallback_matches_uppercase_accents() {
        let layer = TextLayer::new(
            PageNo::first(),
            "AÇÃO ação AÇÃO".into(),
            vec![Glyph::new(
                "AÇÃO ação AÇÃO",
                Quad::from_rect(0.0, 0.0, 30.0, 10.0),
            )],
        );
        let ranges: Vec<(usize, usize)> = find_hits("ação", &layer)
            .iter()
            .map(|hit| (hit.range.start, hit.range.end))
            .collect();
        assert_eq!(ranges, vec![(0, 6), (7, 13), (14, 20)]);
    }

    fn mixed_layer(plain: &str) -> TextLayer {
        TextLayer::new(
            PageNo::first(),
            plain.into(),
            vec![Glyph::new(plain, Quad::from_rect(0.0, 0.0, 10.0, 10.0))],
        )
    }

    fn ranges_of(query: &str, layer: &TextLayer) -> Vec<(usize, usize)> {
        find_hits(query, layer)
            .iter()
            .map(|hit| (hit.range.start, hit.range.end))
            .collect()
    }

    #[test]
    fn mixed_page_hit_ranges_land_on_the_original_bytes() {
        let layer = mixed_layer("Résumé ÉTÉ ação");
        let hits = find_hits("été", &layer);
        assert_eq!(hits.len(), 1, "caixa da agulha não muda o resultado");
        let hit = &hits[0];
        assert_eq!(
            &layer.plain[hit.range.start..hit.range.end],
            "ÉTÉ",
            "o range fica nos bytes do plain, com o acento junto"
        );
        let folded = find_hits("résumé", &layer);
        assert_eq!(
            &layer.plain[folded[0].range.start..folded[0].range.end],
            "Résumé"
        );
    }

    #[test]
    fn nfd_page_range_covers_the_decomposed_cluster() {
        let layer = mixed_layer("e\u{301}x e\u{301} fim");
        let ranges = ranges_of("\u{e9}", &layer);
        assert_eq!(ranges.len(), 2);
        for (start, end) in ranges {
            assert_eq!(&layer.plain[start..end], "e\u{301}");
        }
    }

    #[test]
    fn multibyte_needle_keeps_overlapping_matches() {
        // Solapado como no caminho ASCII: cada passo avança um caractere e
        // nunca corta um char UTF-8 ao meio.
        let layer = mixed_layer("ããã");
        assert_eq!(ranges_of("ãã", &layer), vec![(0, 4), (2, 6)]);
        let layer = mixed_layer("çãoção");
        assert_eq!(ranges_of("ção", &layer).len(), 2);
    }

    #[test]
    fn expanded_lowercase_keeps_the_offsets_after_it() {
        // O minúsculo de `İ` tem dois chars no dobrado: um hit depois dele
        // continua caindo no byte certo do `plain`.
        let layer = mixed_layer("\u{130}x");
        assert_eq!(layer.plain.len(), 3);
        assert_eq!(ranges_of("x", &layer), vec![(2, 3)]);
        let dotted = find_hits("i", &layer);
        assert_eq!(dotted.len(), 1);
        assert_eq!(
            &layer.plain[dotted[0].range.start..dotted[0].range.end],
            "\u{130}"
        );
    }

    #[test]
    fn expanded_lowercase_hit_covers_the_whole_original_char() {
        // `İ` vira `i` + marca: uma agulha que casa só o começo do minúsculo
        // continua destacando o char original inteiro.
        let layer = mixed_layer("a\u{130}");
        assert_eq!(ranges_of("ai", &layer), vec![(0, 3)]);
        let dotted = find_hits("i\u{307}", &layer);
        assert_eq!(dotted.len(), 1);
        assert_eq!(
            &layer.plain[dotted[0].range.start..dotted[0].range.end],
            "\u{130}"
        );
    }

    #[test]
    fn reordered_marks_keep_the_next_char_on_its_byte() {
        // `A` + acento + ponto recompoõe na ordem das marcas: o `b` depois do
        // cluster fica no byte 6 do plain, não no 7.
        let plain = "xA\u{301}\u{323}b";
        let layer = mixed_layer(plain);
        assert_eq!(ranges_of("b", &layer), vec![(6, 7)]);
        assert_eq!(&layer.plain[6..7], "b");
        let cluster = find_hits("\u{1ea1}\u{301}", &layer);
        assert_eq!(cluster.len(), 1);
        assert_eq!(
            &layer.plain[cluster[0].range.start..cluster[0].range.end],
            "A\u{301}\u{323}"
        );
    }

    #[test]
    fn fold_is_built_once_per_layer() {
        let layer = mixed_layer("AÇÃO aç");
        assert_eq!(layer.folded(), "ação aç", "o dobrado já nasce com a camada");
        let first = ranges_of("ação", &layer);
        let second = ranges_of("AÇÃO", &layer);
        assert_eq!(first, second, "a mesma varredura para as duas caixas");
    }

    #[test]
    fn already_folded_ascii_page_holds_no_copy() {
        let layer = mixed_layer("texto ja minusculo");
        assert_eq!(layer.fold_bytes(), 0, "sem dobra não há cópia a reter");
        let upper = mixed_layer("Texto JA minusculo");
        assert!(upper.fold_bytes() > 0);
        assert_eq!(ranges_of("texto", &upper), vec![(0, 5)]);
    }

    #[test]
    fn derive_capped_stops_at_cap_in_page_order() {
        let layer = |index: u32| {
            TextLayer::new(
                PageNo::from_index(index),
                "alvo e alvo".into(),
                vec![Glyph::new(
                    "alvo e alvo",
                    Quad::from_rect(0.0, 0.0, 10.0, 10.0),
                )],
            )
        };
        let pages = vec![Some(layer(0)), None, Some(layer(2)), Some(layer(3))];
        let capped = Search::derive_capped("alvo", &pages, 5);
        assert_eq!(capped.hits().len(), 5);
        assert!(capped.truncated());
        let order: Vec<u32> = capped.hits().iter().map(|hit| hit.page.index()).collect();
        assert_eq!(order, vec![0, 0, 2, 2, 3]);
        let full = Search::derive("alvo", &pages);
        assert_eq!(full.hits().len(), 6);
        assert!(!full.truncated());
        let zero = Search::derive_capped("alvo", &pages, 0);
        assert!(zero.hits().is_empty());
        assert!(!zero.truncated());
        let empty = Search::derive_capped("", &pages, 5);
        assert!(empty.hits().is_empty());
        assert!(!empty.truncated());
    }

    fn hits_layer(index: u32, count: usize) -> TextLayer {
        let plain = "a ".repeat(count);
        TextLayer::new(
            PageNo::from_index(index),
            plain.clone(),
            vec![Glyph::new(&plain, Quad::from_rect(0.0, 0.0, 10.0, 10.0))],
        )
    }

    #[test]
    fn derive_caps_document_hits_and_flags_truncation() {
        let pages: Vec<_> = (0..3).map(|index| Some(hits_layer(index, 1_000))).collect();
        let search = Search::derive("a", &pages);
        assert_eq!(search.hits().len(), MAX_SEARCH_HITS);
        assert!(search.truncated());
        assert_eq!(
            search.hits().last().map(|hit| hit.page),
            Some(PageNo::from_index(1)),
            "o teto para no meio da 2ª página, sem pular página"
        );
    }

    #[test]
    fn derive_under_cap_is_not_truncated() {
        let search = Search::derive("a", &[Some(hits_layer(0, 3))]);
        assert_eq!(search.hits().len(), 3);
        assert!(!search.truncated());
        let none = Search::derive("zzz", &[Some(hits_layer(0, 3))]);
        assert!(none.hits().is_empty());
        assert!(!none.truncated());
    }

    #[test]
    fn derive_exact_cap_is_not_truncated() {
        // Teto exato não é truncamento: nada foi descartado. Com `>=` o `+`
        // do contador aparecia mesmo sem hit de fora.
        let spread: Vec<_> = (0..2)
            .map(|index| Some(hits_layer(index, MAX_SEARCH_HITS / 2)))
            .collect();
        let search = Search::derive("a", &spread);
        assert_eq!(search.hits().len(), MAX_SEARCH_HITS);
        assert!(!search.truncated());

        let single = Search::derive("a", &[Some(hits_layer(0, MAX_SEARCH_HITS))]);
        assert_eq!(single.hits().len(), MAX_SEARCH_HITS);
        assert!(!single.truncated());
    }

    #[test]
    fn find_hits_stops_collecting_at_the_cap() {
        let layer = hits_layer(0, 100);
        // A prova é o tamanho do que voltou: os ranges são extraídos um a um
        // e a varredura para no teto, sem materializar o resto da página.
        let (hits, more) = find_hits_capped("a", &layer, 10);
        assert_eq!(hits.len(), 10);
        assert!(more, "há hit além do teto");
        let (exact, more) = find_hits_capped("a", &layer, 100);
        assert_eq!(exact.len(), 100);
        assert!(!more, "teto exato não é truncamento");
        let (none, more) = find_hits_capped("a", &layer, 0);
        assert!(none.is_empty());
        assert!(more, "teto zero ainda enxerga que há hit");

        // O mesmo vale no caminho Unicode (plain com acento).
        let plain = "ação ".repeat(100);
        let glyphs = vec![Glyph::new(&plain, Quad::from_rect(0.0, 0.0, 10.0, 10.0))];
        let accented = TextLayer::new(PageNo::first(), plain, glyphs);
        let (hits, more) = find_hits_capped("ação", &accented, 10);
        assert_eq!(hits.len(), 10);
        assert!(more);
        let (exact, more) = find_hits_capped("ação", &accented, 100);
        assert_eq!(exact.len(), 100);
        assert!(!more);
        let (none, more) = find_hits_capped("ação", &accented, 0);
        assert!(none.is_empty());
        assert!(more, "teto zero no caminho Unicode enxerga que há hit");
    }

    #[test]
    fn derive_capped_caps_accented_hits() {
        let accented = |index: u32| {
            let plain = "ação ".repeat(4);
            let glyphs = vec![Glyph::new(&plain, Quad::from_rect(0.0, 0.0, 10.0, 10.0))];
            TextLayer::new(PageNo::from_index(index), plain, glyphs)
        };
        let pages = vec![Some(accented(0)), Some(accented(1))];
        let capped = Search::derive_capped("ação", &pages, 5);
        assert_eq!(capped.hits().len(), 5);
        assert!(
            capped.truncated(),
            "o teto para no meio da 2ª página, com hit de fora"
        );
        let exact = Search::derive_capped("ação", &pages, 8);
        assert_eq!(exact.hits().len(), 8);
        assert!(!exact.truncated(), "teto exato não é truncamento");
    }

    #[test]
    fn extend_page_dense_page_stops_at_the_cap() {
        // A página chega sozinha e é maior que o teto: a varredura para no
        // limite e o que ficou de fora aparece no sinalizador.
        let mut search = Search::derive("a", &[]);
        search.extend_page(&hits_layer(0, MAX_SEARCH_HITS + 1));
        assert_eq!(search.hits().len(), MAX_SEARCH_HITS);
        assert!(search.truncated());
    }

    #[test]
    fn truncated_search_stops_at_the_last_hit_instead_of_wrapping() {
        // "2000 de 2000+" com Enter não pode voltar ao primeiro em silêncio:
        // o fim da lista não é o fim do documento.
        let mut search = Search::derive("a", &[Some(hits_layer(0, 3))]);
        search.truncated = true;
        assert_eq!(search.current(), None);
        search.step(1);
        assert_eq!(search.current(), Some(0));
        search.step(1);
        assert_eq!(search.current(), Some(1));
        search.step(1);
        assert_eq!(search.current(), Some(2));
        search.step(1);
        assert_eq!(search.current(), Some(2), "não volta para o primeiro");
        search.step(-1);
        assert_eq!(search.current(), Some(1));
        search.step(-1);
        assert_eq!(search.current(), Some(0));
        search.step(-1);
        assert_eq!(search.current(), Some(0), "não pula para o último");
    }

    #[test]
    fn untruncated_search_keeps_wrapping() {
        // Documento inteiro percorrido: a volta é o comportamento certo.
        let mut search = Search::derive("a", &[Some(hits_layer(0, 3))]);
        assert!(!search.truncated());
        search.step(-1);
        assert_eq!(search.current(), Some(2), "Shift+Enter abre no último");
        search.step(1);
        assert_eq!(search.current(), Some(0), "do último dá a volta");
        search.step(-1);
        assert_eq!(search.current(), Some(2), "do primeiro dá a volta");
    }

    #[test]
    fn select_anchors_a_hit_without_stepping() {
        let mut search = Search::derive("a", &[Some(hits_layer(0, 5))]);
        search.select(3);
        assert_eq!(search.current(), Some(3));
        search.select(5);
        assert_eq!(search.current(), Some(3), "fora da lista não muda nada");
    }

    #[test]
    fn extend_page_respects_search_cap() {
        let mut search = Search::derive("a", &[Some(hits_layer(0, 1))]);
        search.step(1);
        assert_eq!(
            search.current_hit().map(|hit| hit.page),
            Some(PageNo::first())
        );

        search.extend_page(&hits_layer(1, MAX_SEARCH_HITS + 500));
        assert_eq!(search.hits().len(), MAX_SEARCH_HITS);
        assert!(search.truncated());
        assert_eq!(
            search.current_hit().map(|hit| hit.page),
            Some(PageNo::first()),
            "hit atual anterior ao corte continua selecionado"
        );

        // Atual no último hit da página 1; a página 0 cheia empurra o rabo
        // para fora do teto e o hit atual é cortado.
        search.step(MAX_SEARCH_HITS as i32 - 1);
        assert_eq!(search.current(), Some(MAX_SEARCH_HITS - 1));
        search.extend_page(&hits_layer(0, 100));
        assert_eq!(search.hits().len(), MAX_SEARCH_HITS);
        assert!(search.truncated());
        assert_eq!(search.current(), None, "hit cortado vira None");
    }
}
