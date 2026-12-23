use std::sync::Arc;

use unicode_normalization::char::canonical_combining_class;
use unicode_normalization::UnicodeNormalization;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PageNo(u32);

impl PageNo {
    pub fn first() -> Self {
        PageNo(0)
    }

    pub fn from_index(i: u32) -> Self {
        PageNo(i)
    }

    pub fn index(self) -> u32 {
        self.0
    }
}

/// PDF user space, 1 unit = 1 pt.
#[derive(Debug, Clone, Copy)]
pub struct MediaBox {
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct Viewport {
    pub width: f32,
    pub height: f32,
}

/// Discrete render scale so cache keys are exact (thousandths).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Scale(u16);

impl Scale {
    pub fn from_factor(f: f32) -> Self {
        let q = (f * 1000.0).round().clamp(1.0, 65_000.0) as u16;
        Scale(q.max(1))
    }

    pub fn factor(self) -> f32 {
        self.0 as f32 / 1000.0
    }

    pub fn key(self) -> u16 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Quad {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    pub x2: f32,
    pub y2: f32,
    pub x3: f32,
    pub y3: f32,
}

impl Quad {
    pub fn from_rect(left: f32, bottom: f32, right: f32, top: f32) -> Self {
        Self {
            x0: left,
            y0: bottom,
            x1: right,
            y1: bottom,
            x2: right,
            y2: top,
            x3: left,
            y3: top,
        }
    }

    pub fn contains(self, x: f32, y: f32) -> bool {
        let min_x = self.x0.min(self.x1).min(self.x2).min(self.x3);
        let max_x = self.x0.max(self.x1).max(self.x2).max(self.x3);
        let min_y = self.y0.min(self.y1).min(self.y2).min(self.y3);
        let max_y = self.y0.max(self.y1).max(self.y2).max(self.y3);
        x >= min_x && x <= max_x && y >= min_y && y <= max_y
    }

    pub fn union(self, other: Self) -> Self {
        let left = self
            .x0
            .min(self.x1)
            .min(self.x2)
            .min(self.x3)
            .min(other.x0)
            .min(other.x1)
            .min(other.x2)
            .min(other.x3);
        let right = self
            .x0
            .max(self.x1)
            .max(self.x2)
            .max(self.x3)
            .max(other.x0)
            .max(other.x1)
            .max(other.x2)
            .max(other.x3);
        let bottom = self
            .y0
            .min(self.y1)
            .min(self.y2)
            .min(self.y3)
            .min(other.y0)
            .min(other.y1)
            .min(other.y2)
            .min(other.y3);
        let top = self
            .y0
            .max(self.y1)
            .max(self.y2)
            .max(self.y3)
            .max(other.y0)
            .max(other.y1)
            .max(other.y2)
            .max(other.y3);
        Self::from_rect(left, bottom, right, top)
    }
}

#[derive(Debug, Clone)]
pub struct Bitmap {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Um cluster do texto da página: `len` bytes do `TextLayer::plain`, em
/// ordem (o início é a soma dos anteriores), e o retângulo dele no espaço da
/// página. Sem `String` por glifo nem `Quad` de 8 floats: com a busca lendo o
/// documento inteiro, uma página densa tem dezenas de milhares de glifos.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Glyph {
    pub len: u32,
    /// `[left, bottom, right, top]` — os glifos do Pdfium são retângulos.
    rect: [f32; 4],
}

impl Glyph {
    /// Glifo de `cluster` com o retângulo que envolve `quad`.
    pub fn new(cluster: &str, quad: Quad) -> Self {
        Self::with_len(cluster.len(), quad)
    }

    /// Glifo de `len` bytes do `plain` (a extração escreve direto nele).
    pub fn with_len(len: usize, quad: Quad) -> Self {
        let xs = [quad.x0, quad.x1, quad.x2, quad.x3];
        let ys = [quad.y0, quad.y1, quad.y2, quad.y3];
        Self {
            len: len as u32,
            rect: [
                xs.iter().copied().fold(f32::INFINITY, f32::min),
                ys.iter().copied().fold(f32::INFINITY, f32::min),
                xs.iter().copied().fold(f32::NEG_INFINITY, f32::max),
                ys.iter().copied().fold(f32::NEG_INFINITY, f32::max),
            ],
        }
    }

    pub fn quad(&self) -> Quad {
        let [left, bottom, right, top] = self.rect;
        Quad::from_rect(left, bottom, right, top)
    }

    /// Bytes do cluster no `plain`.
    pub fn byte_len(&self) -> usize {
        self.len as usize
    }
}

/// Quanto do texto da página o motor conseguiu ler. O usuário sente a
/// diferença: `Skipped` some da busca, `Capped` deixa a busca parcial.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextRead {
    /// Texto inteiro (ou página que de fato não tem texto).
    Whole,
    /// Página fora da busca: densa demais para o `text page` ou texto que o
    /// Pdfium não entregou.
    Skipped,
    /// Texto cortado no teto de caracteres: busca parcial nessa página.
    Capped,
}

impl TextRead {
    /// `true` quando o total da busca não cobre a página.
    pub fn is_partial(self) -> bool {
        !matches!(self, TextRead::Whole)
    }
}

#[derive(Debug, Clone)]
pub struct TextLayer {
    pub page: PageNo,
    pub plain: String,
    pub glyphs: Vec<Glyph>,
    fold: Folded,
}

/// O recorte dobrado é a minúscula do recorte do `plain` char a char, nos
/// mesmos bytes? Então a correspondência de offsets é a identidade e o mapa não
/// precisa de recorte.
fn lowers_in_place(plain: &str, folded: &str) -> bool {
    let mut lower_chars = folded.chars();
    plain.chars().all(|ch| {
        lower_chars.next().is_some_and(|lower| {
            let mut to_lower = ch.to_lowercase();
            let one = to_lower.next() == Some(lower) && to_lower.next().is_none();
            one && lower.len_utf8() == ch.len_utf8()
        })
    }) && lower_chars.next().is_none()
}

/// Bytes do cluster no começo de `text`: o char base e as marcas combinantes
/// que o seguem. Página que abre com marca conta a marca como base.
fn cluster_end(text: &str) -> usize {
    let mut end = 0usize;
    for ch in text.chars() {
        if end > 0 && canonical_combining_class(ch) == 0 {
            break;
        }
        end += ch.len_utf8();
    }
    end
}

/// Quantos chars do começo de `rest` o NFC de `piece` cobre (0 = não abre).
fn nfc_prefix_len(piece: &str, rest: &[char]) -> usize {
    let mut covered = 0usize;
    for ch in piece.chars().nfc() {
        if rest.get(covered) != Some(&ch) {
            return 0;
        }
        covered += 1;
    }
    covered
}

impl TextLayer {
    pub fn new(page: PageNo, plain: String, glyphs: Vec<Glyph>) -> Self {
        let fold = Folded::of(&plain);
        Self {
            page,
            plain,
            glyphs,
            fold,
        }
    }

    /// Texto dobrado que a busca varre: NFC, minúsculo.
    pub(crate) fn folded(&self) -> &str {
        self.fold.text(&self.plain)
    }

    /// Bytes do `plain` que o trecho dobrado `fold_start..fold_end` cobre.
    pub(crate) fn plain_range(&self, fold_start: usize, fold_end: usize) -> (usize, usize) {
        let start = self.fold.start(fold_start);
        let end = self.fold.end(&self.plain, fold_end);
        // Trecho que termina no meio de um minúsculo expandido (`İ` vira
        // `i` + acento) ainda cobre o char original inteiro.
        (
            start,
            if end > start {
                end
            } else {
                next_char_boundary(&self.plain, start + 1)
            },
        )
    }

    #[cfg(test)]
    pub(crate) fn fold_bytes(&self) -> usize {
        self.fold.bytes()
    }

    pub fn hit(&self, page_pt: [f32; 2]) -> Option<usize> {
        let [x, y] = page_pt;
        self.glyphs.iter().position(|g| g.quad().contains(x, y))
    }

    /// Linha mais próxima em y e, nela, o glifo mais próximo em x (0 se dentro).
    /// Para o arrasto acompanhar o cursor mesmo no vão entre linhas —
    /// equivale ao `FPDFText_GetCharIndexAtPos` com tolerância.
    /// A linha (vertical) manda antes do deslocamento horizontal: logo além do
    /// fim de uma linha curta o ponteiro continua nela, sem pular para a linha
    /// vizinha. Dentro da linha quem decide é o x, porque as caixas são tight e
    /// letras da mesma linha têm alturas diferentes.
    pub fn hit_nearest(&self, page_pt: [f32; 2]) -> Option<usize> {
        self.nearest(page_pt, f32::INFINITY)
    }

    /// `hit_nearest` com folga vertical de `reach` pt: ancora no vão logo
    /// acima ou abaixo de uma linha, mas não no branco longe do texto. Sem o
    /// teto, o press numa folha alta rolada — quase toda branca na tela —
    /// puxava a linha mais próxima da página inteira e o arrasto selecionava
    /// texto fora de vista (CLA-140).
    pub fn hit_near(&self, page_pt: [f32; 2], reach: f32) -> Option<usize> {
        self.nearest(page_pt, reach)
    }

    fn nearest(&self, page_pt: [f32; 2], reach: f32) -> Option<usize> {
        let [x, y] = page_pt;
        // A faixa vertical da linha mais próxima manda: é ela que segura o
        // arrasto além do fim de uma linha curta.
        let mut line: Option<(f32, f32, f32, usize)> = None;
        for (i, glyph) in self.glyphs.iter().enumerate() {
            let (min_y, max_y) = v_span(glyph.quad());
            let dy = gap(y, min_y, max_y);
            if dy > reach {
                continue;
            }
            if line.is_none_or(|(bd, _, _, _)| dy < bd) {
                line = Some((dy, min_y, max_y, i));
            }
        }
        let (_, min_y, max_y, anchor) = line?;
        // Nessa linha, o glifo mais próximo em x. `min_y..max_y` é a faixa de um
        // glifo real, não do texto: letras sem ascendente nem descendente não a
        // encostam, mas continuam na mesma linha.
        let mut best: Option<(f32, usize)> = None;
        for (i, glyph) in self.glyphs.iter().enumerate() {
            let q = glyph.quad();
            let (glyph_min_y, glyph_max_y) = v_span(q);
            if max_y < glyph_min_y || min_y > glyph_max_y {
                continue;
            }
            let (min_x, max_x) = h_span(q);
            let dx = gap(x, min_x, max_x);
            if best.is_none_or(|(bd, _)| dx < bd) {
                best = Some((dx, i));
            }
        }
        Some(best.map_or(anchor, |(_, i)| i))
    }

    pub fn slice(&self, range: crate::session::TextRange) -> String {
        let start = next_char_boundary(&self.plain, range.start.min(self.plain.len()));
        let end = next_char_boundary(&self.plain, range.end.min(self.plain.len()));
        if start >= end {
            String::new()
        } else {
            self.plain[start..end].to_string()
        }
    }
}

/// Dobra do texto para a busca: NFC + minúscula, montada uma vez quando a
/// camada nasce. A busca procura no dobrado com `str::find` e volta aos bytes
/// do `plain` por `chars`, então o hit continua no lugar original — o
/// destaque, a cópia e o trecho leem o `plain`.
#[derive(Debug, Clone, Default)]
pub(crate) struct Folded {
    /// `None` = o `plain` já é o dobrado (ASCII minúsculo, sem cópia).
    text: Option<String>,
    /// Cluster do dobrado cujo recorte no `plain` não é o próprio cluster:
    /// acento composto (`e` + marca vira `é`), minúsculo que expande (`İ` vira
    /// `i` + marca) e marca reordenada. Fora deles os dois textos andam juntos
    /// byte a byte. Um recorte por cluster, não por char.
    chars: Vec<Span>,
}

/// Recorte de um char do dobrado no `plain`: `fold_start..fold_end` é o char
/// no texto dobrado, `plain_start..plain_end` são os bytes originais.
#[derive(Debug, Clone, Copy)]
struct Span {
    fold_start: u32,
    fold_end: u32,
    plain_start: u32,
    plain_end: u32,
}

impl Folded {
    pub(crate) fn of(plain: &str) -> Self {
        if !plain
            .bytes()
            .any(|byte| byte.is_ascii_uppercase() || !byte.is_ascii())
        {
            return Self::default();
        }
        let composed: Vec<char> = plain.chars().nfc().collect();
        let mut text = String::with_capacity(plain.len());
        let mut chars = Vec::new();
        let mut lowers = String::new();
        let mut rest = composed.as_slice();
        let mut cursor = plain;
        while !rest.is_empty() {
            let plain_at = plain.len() - cursor.len();
            // Do menor recorte do `plain` cujo NFC abre o resto composto. O
            // char base sozinho vale primeiro — marca que não compõe (`X` +
            // acento) fica com o recorte de um byte, então um casamento no `x`
            // não puxa a marca junto. Se o base não abre, o cluster inteiro
            // (base + marcas seguintes) entra numa passada só: uma run de
            // marcas longa custava O(k²), porque o iterador NFC relê a run a
            // cada largura candidata, e a extração roda na worker do Pdfium.
            let mut width = 0usize;
            let mut covered = 0usize;
            let base = cursor.chars().next().map_or(0, char::len_utf8);
            if base > 0 {
                covered = nfc_prefix_len(&cursor[..base], rest);
                width = if covered > 0 { base } else { 0 };
            }
            if covered == 0 {
                width = cluster_end(cursor);
                covered = nfc_prefix_len(&cursor[..width], rest);
            }
            // Composto que atravessa a fronteira do cluster (jamo consoante e
            // vogal, que têm classe zero): alarga um char por vez, como antes.
            if covered == 0 {
                for raw in cursor[width..].chars() {
                    width += raw.len_utf8();
                    covered = nfc_prefix_len(&cursor[..width], rest);
                    if covered > 0 {
                        break;
                    }
                }
            }
            // NFC bem formado sempre cobre ao menos um char; o corte é só
            // para não laçar para sempre se algum dia não cobrir.
            if width == 0 || covered == 0 {
                break;
            }
            cursor = &cursor[width.min(cursor.len())..];
            let plain_end = plain_at + width;
            // Cluster que não vira os mesmos bytes precisa do mapa: os chars do
            // dobrado que saem dele apontam para o recorte inteiro. Um recorte
            // por cluster, não por char — 20.000 marcas numa run guardam um
            // recorte, e não 160 KB de mapa por página.
            let fold_start = text.len();
            for &ch in &rest[..covered] {
                lowers.clear();
                lowers.extend(ch.to_lowercase());
                text.push_str(&lowers);
            }
            let fold_end = text.len();
            // Recorte só quando o recorte dobrado não é a minúscula no lugar:
            // `A` vira `a` nos mesmos bytes (identidade, nada de mapa), `ç`
            // idem, mas `İ` cresce, `e` + marca compõe e a marca reordenada
            // troca de posição — esses precisam do mapa.
            if !lowers_in_place(&plain[plain_at..plain_end], &text[fold_start..fold_end]) {
                chars.push(Span {
                    fold_start: fold_start as u32,
                    fold_end: fold_end as u32,
                    plain_start: plain_at as u32,
                    plain_end: plain_end as u32,
                });
            }
            rest = &rest[covered..];
        }
        if text == plain {
            return Self::default();
        }
        Self {
            text: Some(text),
            chars,
        }
    }

    /// O dobrado; sem cópia, o próprio `plain`.
    pub(crate) fn text<'a>(&'a self, plain: &'a str) -> &'a str {
        self.text.as_deref().unwrap_or(plain)
    }

    /// Byte do `plain` onde começa o char do dobrado que contém `fold_at`.
    pub(crate) fn start(&self, fold_at: usize) -> usize {
        let filled = self
            .chars
            .partition_point(|span| span.fold_start as usize <= fold_at);
        match filled.checked_sub(1).map(|i| self.chars[i]) {
            Some(span) if (span.fold_end as usize) > fold_at => span.plain_start as usize,
            Some(span) => span.plain_end as usize + (fold_at - span.fold_end as usize),
            None => fold_at,
        }
    }

    /// Byte do `plain` onde termina o char do dobrado que acaba em `fold_at`.
    pub(crate) fn end(&self, plain: &str, fold_at: usize) -> usize {
        if fold_at >= self.text(plain).len() {
            return plain.len();
        }
        let filled = self
            .chars
            .partition_point(|span| (span.fold_start as usize) < fold_at);
        match filled.checked_sub(1).map(|i| self.chars[i]) {
            Some(span) if (span.fold_end as usize) >= fold_at => span.plain_end as usize,
            Some(span) => span.plain_end as usize + (fold_at - span.fold_end as usize),
            None => fold_at,
        }
    }

    #[cfg(test)]
    pub(crate) fn is_identity(&self) -> bool {
        self.text.is_none()
    }

    /// Bytes retidos pelo dobrado (cada recorte conta 16).
    #[cfg(test)]
    pub(crate) fn bytes(&self) -> usize {
        self.text.as_ref().map_or(0, String::len) + self.chars.len() * 16
    }
}

/// Faixa vertical ocupada por um quad.
fn v_span(q: Quad) -> (f32, f32) {
    (
        q.y0.min(q.y1).min(q.y2).min(q.y3),
        q.y0.max(q.y1).max(q.y2).max(q.y3),
    )
}

/// Faixa horizontal ocupada por um quad.
fn h_span(q: Quad) -> (f32, f32) {
    (
        q.x0.min(q.x1).min(q.x2).min(q.x3),
        q.x0.max(q.x1).max(q.x2).max(q.x3),
    )
}

/// Distância de `v` ao intervalo `lo..hi` (0 se dentro).
fn gap(v: f32, lo: f32, hi: f32) -> f32 {
    if v < lo {
        lo - v
    } else if v > hi {
        v - hi
    } else {
        0.0
    }
}

fn next_char_boundary(s: &str, i: usize) -> usize {
    if i >= s.len() {
        return s.len();
    }
    if s.is_char_boundary(i) {
        i
    } else {
        (i + 1..=s.len())
            .find(|n| s.is_char_boundary(*n))
            .unwrap_or(s.len())
    }
}

/// Recorte da página em pixels na escala do render, com a rotação já
/// aplicada — o mesmo espaço do alvo de uma página inteira.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PixelRect {
    pub left: i32,
    pub top: i32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone)]
pub struct PageSurface {
    pub bitmap: Bitmap,
    pub scale: Scale,
    /// Região da página que este bitmap cobre, em px na mesma escala: `None` é
    /// a página inteira. Um recorte que começa em `(0, 0)` continua sendo
    /// recorte — a origem sozinha não diz se o bitmap chega ao fim da página.
    pub region: Option<PixelRect>,
}

/// Link declarado na página, já resolvido para um destino interno.
/// `/URI`, `/Launch`, `/RemoteGoTo` e JavaScript nunca chegam aqui: o leitor
/// não abre nada fora do documento.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageLink {
    /// Área clicável, em espaço PDF (1 unidade = 1 pt, Y para cima).
    pub rect: Quad,
    pub dest: LinkDest,
}

/// Destino de um link interno: a página física (`PageNo`, 0-based) e, quando
/// o `/XYZ`/`/FitH` traz a coordenada, o topo em espaço PDF (Y para cima).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LinkDest {
    pub page: PageNo,
    pub top: Option<f32>,
}

/// O que o motor devolve de uma página numa ida só: mídia, texto e os links
/// declarados (já resolvidos para destinos internos).
#[derive(Debug, Clone)]
pub struct PageData {
    pub media: MediaBox,
    pub text: TextLayer,
    pub links: Vec<PageLink>,
    /// Quanto do texto a página entregou: inteiro, pulado pelo teto de objetos
    /// ou cortado no teto de caracteres (#318).
    pub read: TextRead,
}

/// Link cujo retângulo cobre o ponto, no mesmo espaço PDF do `page_pt` que a
/// camada da folha publica — rotação e zoom da vista ficam fora da conta.
pub fn link_at(links: &[PageLink], pt: [f32; 2]) -> Option<PageLink> {
    links
        .iter()
        .rev()
        .find(|link| link.rect.contains(pt[0], pt[1]))
        .copied()
}

/// Item de sumário (outline) do documento.
/// `page` é 0-based (`PageNo`); `children` forma a árvore recursiva.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutlineItem {
    pub title: String,
    pub page: PageNo,
    pub children: Vec<OutlineItem>,
}

/// Árvore de sumário: raiz com lista de itens de nível superior.
/// `None` significa que o PDF não possui outline.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Outline {
    pub items: Vec<OutlineItem>,
}

pub trait PageEngine: Send + Sync {
    fn open(bytes: Arc<[u8]>) -> Result<Self, EngineError>
    where
        Self: Sized;

    fn page_count(&self) -> u32;

    fn media(&self, page: PageNo) -> Result<MediaBox, EngineError>;

    fn render(&self, page: PageNo, scale: Scale, rotation: u8) -> Result<PageSurface, EngineError>;

    /// Só a região pedida, no espaço da página cheia nesta escala: o resto
    /// não é rasterizado nem ocupa memória. O padrão ignora o recorte, para
    /// motor que ainda não sabe recortar.
    fn render_region(
        &self,
        page: PageNo,
        scale: Scale,
        rotation: u8,
        region: PixelRect,
    ) -> Result<PageSurface, EngineError> {
        let _ = region;
        self.render(page, scale, rotation)
    }

    /// Mesmo render, marcado como segundo plano: entra na fila atrás do que
    /// está na tela. O padrão é o render comum, para motores que não têm fila.
    fn render_background(
        &self,
        page: PageNo,
        scale: Scale,
        rotation: u8,
    ) -> Result<PageSurface, EngineError> {
        self.render(page, scale, rotation)
    }

    fn text_layer(&self, page: PageNo) -> Result<TextLayer, EngineError>;
}

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct EngineError(pub String);

#[cfg(test)]
mod tests {
    use super::*;

    fn two_glyphs() -> TextLayer {
        TextLayer::new(
            PageNo::first(),
            "ab".to_string(),
            vec![
                Glyph::new("a", Quad::from_rect(0.0, 0.0, 10.0, 10.0)),
                Glyph::new("b", Quad::from_rect(20.0, 0.0, 30.0, 10.0)),
            ],
        )
    }

    #[test]
    fn hit_nearest_snaps_to_closest_glyph() {
        let layer = two_glyphs();
        // Dentro: o próprio.
        assert_eq!(layer.hit_nearest([5.0, 5.0]), Some(0));
        // No vão 10..20: o mais próximo (14 está a 4 de `a`, 6 de `b`).
        assert_eq!(layer.hit_nearest([14.0, 5.0]), Some(0));
        assert_eq!(layer.hit_nearest([16.0, 5.0]), Some(1));
        // Longe: ainda o mais próximo (sem teto, como os leitores).
        assert_eq!(layer.hit_nearest([1000.0, -500.0]), Some(1));
        // Vazio: nada.
        let empty = TextLayer::new(PageNo::first(), String::new(), Vec::new());
        assert_eq!(empty.hit_nearest([0.0, 0.0]), None);
    }

    #[test]
    fn hit_nearest_past_a_short_line_stays_on_that_line() {
        // Linha de cima larga (x 20..100, y 0..10) e linha de baixo curta
        // (x 0..10, y -20..-10). O cursor em (40, -15) está na faixa vertical
        // da linha curta, mas à direita do fim dela.
        let layer = TextLayer::new(
            PageNo::first(),
            "AB".to_string(),
            vec![
                Glyph::new("A", Quad::from_rect(20.0, 0.0, 100.0, 10.0)),
                Glyph::new("B", Quad::from_rect(0.0, -20.0, 10.0, -10.0)),
            ],
        );
        // Distância euclidiana escolheria A (5 de dy), mas o arrasto deve
        // continuar na linha de B e grampear no fim dela.
        assert_eq!(layer.hit_nearest([40.0, -15.0]), Some(1));
        // Fora da faixa das duas linhas, o vão ainda decide pela mais próxima.
        assert_eq!(layer.hit_nearest([40.0, -5.0]), Some(0));
    }

    #[test]
    fn hit_nearest_on_a_line_with_uneven_letter_heights_goes_by_x() {
        // Capital alta (x 0..10, y 0..10) e letra baixa (x 20..30, y 0..5) na
        // mesma linha. O ponteiro em (31, 8) está dentro da caixa da capital,
        // mas colado no fim da letra baixa: a linha é a mesma, então o x decide
        // e o arrasto não volta para a capital.
        let layer = TextLayer::new(
            PageNo::first(),
            "Ax".to_string(),
            vec![
                Glyph::new("A", Quad::from_rect(0.0, 0.0, 10.0, 10.0)),
                Glyph::new("x", Quad::from_rect(20.0, 0.0, 30.0, 5.0)),
            ],
        );
        assert_eq!(layer.hit_nearest([31.0, 8.0]), Some(1));
        // Acima da faixa, o vão manda e a letra baixa continua sendo a mais perto.
        assert_eq!(layer.hit_nearest([31.0, 14.0]), Some(1));
    }

    fn folded(plain: &str) -> Folded {
        Folded::of(plain)
    }

    #[test]
    fn folded_text_is_nfc_and_lowercase() {
        assert_eq!(folded("AÇÃO Ação").text("AÇÃO Ação"), "ação ação");
        assert_eq!(folded("e\u{301} x").text("e\u{301} x"), "\u{e9} x");
        assert_eq!(folded("abc").text("abc"), "abc");
        // Página ASCII já minúscula é o próprio dobrado: sem cópia.
        assert!(folded("abc").is_identity());
        assert!(!folded("Abc").is_identity());
    }

    #[test]
    fn folded_maps_every_char_back_to_plain() {
        for plain in [
            "texto simples",
            "AÇÃO ação",
            "e\u{301}x e\u{301}",
            "\u{130}stanbul K\u{212a}",
            "Résumé ÉTÉ ação",
            "a\u{130}",
            "xA\u{301}\u{323}b",
            "",
        ] {
            let folded = Folded::of(plain);
            let text = folded.text(plain);
            let (mut last_start, mut last_end) = (0usize, 0usize);
            for (at, ch) in text.char_indices() {
                let fold_end = at + ch.len_utf8();
                let start = folded.start(at);
                let end = folded.end(plain, fold_end);
                assert!(
                    start <= plain.len() && end <= plain.len(),
                    "{plain:?}: {at} além do plain"
                );
                assert!(
                    plain.is_char_boundary(start) && plain.is_char_boundary(end),
                    "{plain:?}: {at} caiu no meio de um char"
                );
                assert!(
                    start < end,
                    "{plain:?}: o char {ch:?} do dobrado não cobre bytes do plain"
                );
                assert!(start >= last_start, "{plain:?}: {at} andou para trás");
                assert!(end >= last_end, "{plain:?}: {at} encolheu");
                // O recorte do plain, dobrado, contém o char do dobrado.
                let piece: String = plain[start..end]
                    .chars()
                    .nfc()
                    .flat_map(char::to_lowercase)
                    .collect();
                assert!(
                    piece.contains(ch),
                    "{plain:?}: o recorte {piece:?} não cobre {ch:?}"
                );
                last_start = start;
                last_end = end;
            }
            assert_eq!(
                folded.end(plain, text.len()),
                plain.len(),
                "{plain:?}: o fim do dobrado é o fim do plain"
            );
            assert_eq!(folded.start(0), 0, "{plain:?}: o começo é o começo");
        }
    }

    #[test]
    fn folded_keeps_the_plain_range_of_a_composed_accent() {
        let plain = "e\u{301}x";
        let folded = Folded::of(plain);
        // `é` ocupa 2 bytes no dobrado e 3 no plain; o `x` segue no byte 3.
        assert_eq!(folded.text(plain), "\u{e9}x");
        assert_eq!(folded.start(0), 0);
        assert_eq!(folded.end(plain, 2), 3);
        assert_eq!(folded.start(2), 3);
        assert_eq!(folded.end(plain, 3), 4);
    }

    #[test]
    fn folded_gives_the_whole_original_to_a_shared_span() {
        // `İ` vira `i` + marca, e `A` + duas marcas vira `Ạ` + marca: o recorte
        // de cada char do dobrado é o cluster inteiro no plain.
        let plain = "a\u{130}";
        let folded = Folded::of(plain);
        assert_eq!(folded.text(plain), "ai\u{307}");
        assert_eq!(folded.start(1), 1, "começo do `i` expandido");
        assert_eq!(folded.end(plain, 2), 3, "fim do `i` expandido");

        let plain = "xA\u{301}\u{323}b";
        let folded = Folded::of(plain);
        // `x` + `ạ` (1..4 no dobrado) + marca reordenada + `b`: os dois chars
        // do cluster apontam para o recorte inteiro, e o `b` cai no byte 6.
        assert_eq!(folded.text(plain), "x\u{1ea1}\u{301}b");
        assert_eq!(folded.start(1), 1);
        assert_eq!(folded.end(plain, 4), 6);
        assert_eq!(folded.start(4), 1, "a marca é do mesmo recorte");
        assert_eq!(folded.start(6), 6, "o `b` começa no byte 6 do plain");
        assert_eq!(folded.end(plain, 7), 7);
    }

    #[test]
    fn folded_keeps_a_mark_that_does_not_compose_apart() {
        // `X` + acento não compõem: casar um `x` na página cobre o `X`, não a
        // marca, e o `b` continua no byte dele.
        let plain = "X\u{301}b";
        let folded = Folded::of(plain);
        assert_eq!(folded.text(plain), "x\u{301}b");
        assert_eq!(folded.start(0), 0);
        assert_eq!(folded.end(plain, 1), 1, "o `x` vale o `X` sozinho");
        assert_eq!(folded.start(1), 1);
        assert_eq!(folded.end(plain, 3), 3);
        assert_eq!(folded.start(3), 3, "o `b` segue no byte 3");
        assert_eq!(folded.end(plain, 4), 4);
    }

    #[test]
    fn folded_takes_a_long_mark_run_in_one_pass() {
        // Run de marcas adversarial: a ordem canônica faz o iterador NFC ler a
        // run inteira antes de emitir o primeiro char, então testar cada
        // largura candidata custava O(k²) — 2 s numa run de 20.000 marcas,
        // dentro da worker do Pdfium. O cluster entra numa passada só.
        let mut plain = String::from("A");
        for _ in 0..10_000 {
            plain.push('\u{301}');
            plain.push('\u{323}');
        }
        plain.push('b');
        let start = std::time::Instant::now();
        let folded = Folded::of(&plain);
        let elapsed = start.elapsed();
        let text = folded.text(&plain);
        assert!(text.starts_with('\u{1ea1}'), "a run vira `ạ` e as marcas");
        assert!(
            text.ends_with('b'),
            "o `b` depois da run continua no dobrado"
        );
        assert_eq!(
            text.chars().count(),
            plain.chars().count() - 1,
            "a composição junta o `A` com o ponto da run"
        );
        assert_eq!(
            folded.start(text.len() - 1),
            plain.len() - 1,
            "o `b` segue no byte dele"
        );
        assert_eq!(folded.end(&plain, text.len()), plain.len());
        assert!(
            elapsed < std::time::Duration::from_millis(250),
            "20.000 marcas levaram {elapsed:?}"
        );
    }

    #[test]
    fn hit_near_caps_the_reach_around_the_text() {
        let layer = two_glyphs();
        // Dentro e no vão da mesma linha: ancora (o alcance é vertical).
        assert_eq!(layer.hit_near([5.0, 5.0], 12.0), Some(0));
        assert_eq!(layer.hit_near([15.0, 5.0], 12.0), Some(0));
        // Logo acima da linha: ancora, é o press que pega o vão entre linhas.
        assert_eq!(layer.hit_near([5.0, 22.0], 12.0), Some(0));
        // Branco longe do texto: sem âncora, por mais perto que o glifo esteja
        // em x — a folha rolada é quase toda branco abaixo da última linha.
        assert_eq!(layer.hit_near([5.0, -80.0], 12.0), None);
        assert_eq!(layer.hit_near([1000.0, 5.0], 12.0), Some(1));
    }

    #[test]
    fn link_at_hits_the_rect_in_pdf_space() {
        let link = PageLink {
            rect: Quad::from_rect(72.0, 750.0, 260.0, 772.0),
            dest: LinkDest {
                page: PageNo::from_index(1),
                top: Some(700.0),
            },
        };
        let links = [link];
        assert_eq!(link_at(&links, [100.0, 760.0]), Some(link));
        // Borda conta; vão de um ponto fora não.
        assert_eq!(link_at(&links, [72.0, 750.0]), Some(link));
        assert_eq!(link_at(&links, [100.0, 749.0]), None);
        assert_eq!(link_at(&links, [261.0, 760.0]), None);
        assert_eq!(link_at(&[], [100.0, 760.0]), None);
    }
}
