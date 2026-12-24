//! Faixa de abas (spec §5 Abas): a tira que hospeda as pílulas de `ui::tab`
//! dentro da barra. A altura é a da pílula (26), sem respiro vertical próprio
//! — a barra já põe a faixa entre suas margens —, fundo `chrome`, gap de 4
//! entre pílulas e 8 de respiro nas pontas.
//!
//! O grupo centra na janela, como a pílula da barra e a faixa de comandos,
//! enquanto as abas cabem. Quando não cabem — acima de 13 numa janela de 1440
//! as seguintes ficavam inalcançáveis —, a faixa rola no eixo horizontal, e o
//! app move a rolagem para a aba ativa ([`reveal`]): a pílula ativa fora da
//! vista tirava o documento aberto do caminho de leitura. Não há `preview`: a
//! faixa em si não tem estado — quem escolhe superfície (e peso do rótulo) é a
//! pílula, em `ui::tab`; quem guarda a rolagem é o app.

use iced::widget::scrollable::{Direction, Scrollbar, Viewport};
use iced::widget::{container, row, scrollable, stack, Id, Row, Space};
use iced::{Alignment, Background, Color, Element, Length, Padding, Theme};

use crate::ui::tab::{self, Placement};

use crate::kiri::{Metrics, Tokens};

/// Medidas da faixa. `height` é a altura da pílula, `gap` o vão entre duas
/// pílulas e `side_pad` o respiro nas duas pontas da tira.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spec {
    pub height: f32,
    pub gap: f32,
    pub side_pad: f32,
}

pub fn spec(_metrics: Metrics) -> Spec {
    Spec {
        height: tab::spec(Placement::Strip).height,
        gap: 4.0,
        side_pad: 8.0,
    }
}

/// Id do `scrollable` da faixa: a troca de aba rola até a ativa por ele.
pub fn scroll_id() -> Id {
    Id::new("tsuro-tab-strip")
}

/// Largura do conteúdo de `widths` com o `gap` entre vizinhas; zero sem pílula.
pub fn content_width(widths: &[f32]) -> f32 {
    let Some((_, rest)) = widths.split_last() else {
        return 0.0;
    };
    let gap = spec(Metrics::current()).gap;
    widths.iter().sum::<f32>() + gap * rest.len() as f32
}

/// Largura do véu de cada ponta: o pedaço de faixa que ele cobre, e o respiro
/// que [`reveal`] deixa para a pílula ativa nunca cair embaixo dele.
pub const VEIL: f32 = 16.0;

/// Maior rolagem possível: com o véu no fim, o conteúdo termina `VEIL` antes da
/// borda direita, e é ali que o véu cobre faixa vazia em vez de pílula. O respiro
/// só existe na faixa que transborda — é a mesma condição do `tail` em
/// [`Strip::view`] —, então conteúdo que cabe não pede rolagem nenhuma.
fn max_offset(lead: f32, total: f32, view: f32) -> f32 {
    let tail = if total > view { VEIL } else { 0.0 };
    (lead + total + tail - view).max(0.0)
}

/// Pontas com aba fora da vista: a esquerda quando já se rolou para dentro, a
/// direita enquanto o fim do conteúdo não chegou. É o que o véu das pontas usa —
/// sem ele a faixa cortada fica idêntica a uma que cabe.
pub fn edges(offset: f32, lead: f32, total: f32, view: f32) -> (bool, bool) {
    if total <= view {
        return (false, false);
    }
    let max = max_offset(lead, total, view);
    (offset > 0.5, offset < max - 0.5)
}

/// Deslocamento que deixa a pílula `active` inteira numa vista de `view` px,
/// partindo de `offset`: só anda quando ela está fora, e o mínimo para caber.
/// A pílula mais larga que a vista encosta na borda esquerda, que é o que há
/// para mostrar. Sem largura de janela (primeiro quadro) o resultado é zero.
pub fn reveal(offset: f32, widths: &[f32], view: f32, active: usize) -> f32 {
    if widths.is_empty() || view <= 0.0 || !view.is_finite() {
        return 0.0;
    }
    let total = content_width(widths);
    // Com sobra a faixa centra; rolar além da sobra mostraria faixa vazia.
    let lead = ((view - total) / 2.0).max(0.0);
    let max = max_offset(lead, total, view);
    let offset = offset.clamp(0.0, max);
    let index = active.min(widths.len() - 1);
    let gap = spec(Metrics::current()).gap;
    let left = lead + widths[..index].iter().sum::<f32>() + gap * index as f32;
    let right = left + widths[index];
    // Pílula mais larga que a vista encosta na borda esquerda: sem isto, o
    // primeiro ramo puxa para `left - VEIL` e o seguinte devolve `max`,
    // alternando a cada gesto de busca que muda a largura do campo.
    if widths[index] > view {
        return left.clamp(0.0, max);
    }
    // A folga do véu entra na conta: encostar a ativa na borda a poria embaixo
    // do véu — e é o clique na ativa que o conserto tem de atender.
    let target = if left < offset + VEIL {
        left - VEIL
    } else if right > offset + view - VEIL {
        right + VEIL - view
    } else {
        offset
    };
    target.clamp(0.0, max)
}

/// Estilo da tira: fundo `chrome`, sem moldura — a faixa separa a barra das
/// abas pelo próprio fundo, e o fio fica com quem vem abaixo dela.
pub fn style(tokens: Tokens) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(tokens.chrome)),
        ..container::Style::default()
    }
}

/// Faixa em construção. Cada pílula chega pronta de `ui::tab`, com a largura em
/// que ela é desenhada; a faixa só espaça, centraliza, rola e pinta o fundo.
pub struct Strip<'a, M> {
    tokens: Tokens,
    pills: Vec<Element<'a, M>>,
    widths: Vec<f32>,
    on_scroll: Option<Box<dyn Fn(f32) -> M + 'a>>,
}

pub fn strip<'a, M>(tokens: Tokens) -> Strip<'a, M> {
    Strip {
        tokens,
        pills: Vec::new(),
        widths: Vec::new(),
        on_scroll: None,
    }
}

impl<'a, M: 'a> Strip<'a, M> {
    pub fn push(mut self, pill: impl Into<Element<'a, M>>, width: f32) -> Self {
        self.pills.push(pill.into());
        self.widths.push(width);
        self
    }

    /// A faixa rola de fato: o deslocamento horizontal volta pelo app, que o
    /// guarda para o próximo "trazer a ativa" andar só o que falta.
    pub fn on_scroll(mut self, f: impl Fn(f32) -> M + 'a) -> Self {
        self.on_scroll = Some(Box::new(f));
        self
    }

    /// Faixa para `available` px de largura interna (a janela já sem as margens
    /// da raiz e o respiro das pontas), na rolagem `offset`. Cabendo tudo, centra
    /// como sempre; não cabendo, rola — roda do mouse com Shift e gesto de duas
    /// dedos andam, e o véu das pontas diz que há aba fora.
    pub fn view(self, available: f32, offset: f32) -> Element<'a, M> {
        let spec = spec(Metrics::current());
        let total = content_width(&self.widths);
        let lead = ((available - total) / 2.0).max(0.0);
        let mut line: Row<'a, M> = Row::new().spacing(spec.gap).align_y(Alignment::Center);
        for pill in self.pills {
            line = line.push(pill);
        }
        // A sobra vai como `Space` antes da linha (e não como dois `Fill`), para
        // caber no `scrollable` sem contar `gap` na conta da centralização. Com a
        // faixa transbordando, o fim ganha o respiro do véu: sem ele o próprio
        // `scrollable` corta a rolagem em `conteúdo - vista` e o `reveal` não
        // consegue deixar a ativa longe da borda.
        let tail = if total > available { VEIL } else { 0.0 };
        let mut scroller = scrollable(
            row![
                Space::new().width(Length::Fixed(lead)),
                line,
                Space::new().width(Length::Fixed(tail))
            ]
            .align_y(Alignment::Center),
        )
        .id(scroll_id())
        .direction(Direction::Horizontal(Scrollbar::hidden()))
        .width(Length::Fill)
        .height(Length::Fixed(spec.height));
        if let Some(on_scroll) = self.on_scroll {
            scroller = scroller
                .on_scroll(move |viewport: Viewport| on_scroll(viewport.absolute_offset().x));
        }
        let (left, right) = edges(offset, lead, total, available);
        let band: Element<'a, M> = if left || right {
            let scroller: Element<'a, M> = scroller.into();
            stack![scroller, veil(self.tokens, left, right)].into()
        } else {
            scroller.into()
        };
        container(band)
            .width(Length::Fill)
            .height(Length::Fixed(spec.height))
            .padding(Padding::from([0.0, spec.side_pad]))
            .align_y(Alignment::Center)
            .style(style(self.tokens))
            .into()
    }
}

/// Véu das pontas: degraus de `chrome` que apagam a pílula cortada, no mesmo
/// idioma do `rail_fade` das miniaturas. Não ocupa layout — cobre o `scrollable`.
fn veil<'a, M: 'a>(tokens: Tokens, left: bool, right: bool) -> Element<'a, M> {
    let step_w = VEIL / 4.0;
    let steps: [(f32, f32); 4] = [
        (step_w, 0.95),
        (step_w, 0.72),
        (step_w, 0.42),
        (step_w, 0.16),
    ];
    let step = move |(w, a): (f32, f32)| -> Element<'a, M> {
        container(Space::new().width(Length::Fixed(w)).height(Length::Fill))
            .width(Length::Fixed(w))
            .height(Length::Fill)
            .style(move |_| container::Style {
                background: Some(Background::Color(Color { a, ..tokens.chrome })),
                ..container::Style::default()
            })
            .into()
    };
    let mut row: Row<'a, M> = Row::new().spacing(0).height(Length::Fill);
    if left {
        for st in steps {
            row = row.push(step(st));
        }
    }
    row = row.push(Space::new().width(Length::Fill).height(Length::Fill));
    if right {
        for st in steps.into_iter().rev() {
            row = row.push(step(st));
        }
    }
    row.into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Lang;
    use crate::kiri::{Platform, Theme as KiriTheme};

    /// A faixa agora mora na barra: no macOS a área útil da toolbar é 28 px
    /// (46 - 8 - 10), então o respiro vertical de uma fileira própria (34 px)
    /// não cabe. A altura é a da pílula (26) e cabe nas três plataformas.
    #[test]
    fn the_strip_is_the_pill_height_and_fits_the_toolbar() {
        for platform in [Platform::MacOs, Platform::Windows, Platform::Linux] {
            let metrics = Metrics::for_platform(platform);
            let spec = spec(metrics);
            let inner = metrics.bar_height()
                - if metrics.unified_title() {
                    metrics.bar_air_top() + metrics.bar_air_bottom()
                } else {
                    0.0
                };
            assert_eq!(
                spec.height,
                tab::spec(Placement::Strip).height,
                "{platform:?}"
            );
            assert!(
                spec.height <= inner,
                "{platform:?}: pílula de {} não cabe em {inner}",
                spec.height
            );
            assert_eq!(spec.side_pad, 8.0, "{platform:?}");
        }
    }

    #[test]
    fn the_strip_paints_the_chrome_and_keeps_the_pill_gap() {
        for theme in [KiriTheme::Light, KiriTheme::Dark] {
            let t = Tokens::for_theme(theme, Lang::Pt);
            let style = style(t)(&Theme::Light);
            assert!(
                matches!(style.background, Some(Background::Color(c)) if c == t.chrome),
                "{theme:?}: a tira é o chrome"
            );
            assert_eq!(style.border.width, 0.0, "{theme:?}");
            assert_eq!(
                spec(Metrics::for_platform(Platform::MacOs)).gap,
                4.0,
                "{theme:?}"
            );
        }
    }

    /// Largura de uma pílula `doc-NN.pdf` e largura interna da janela de
    /// 1440x900 — os números que o U2 mediu por clique na faixa.
    const PILL: f32 = 110.0;
    const GAP: f32 = 4.0;
    const VIEW: f32 = 1416.0;

    /// Onde começa e onde acaba a pílula `index` com a faixa em `offset`.
    fn span(widths: &[f32], offset: f32, index: usize) -> (f32, f32) {
        let total = widths.iter().sum::<f32>() + GAP * (widths.len() - 1) as f32;
        let lead = ((VIEW - total) / 2.0).max(0.0);
        let left = lead + widths[..index].iter().sum::<f32>() + GAP * index as f32 - offset;
        (left, left + widths[index])
    }

    #[test]
    fn the_content_is_the_pills_plus_the_gaps() {
        assert_eq!(content_width(&[]), 0.0);
        assert_eq!(content_width(&[PILL]), PILL);
        assert_eq!(content_width(&[PILL; 3]), 3.0 * PILL + 2.0 * GAP);
        // 13 abas de 110 já passam dos 1416 de vista: é onde o defeito começa.
        assert!(content_width(&[PILL; 13]) > VIEW);
        assert!(content_width(&[PILL; 12]) < VIEW);
    }

    /// O defeito T1: a aba ativa fora da vista. De 14 a 80 abas, escolhendo
    /// qualquer aba, ela fica inteira entre as bordas da faixa e — o caso do
    /// review — fora do véu da ponta para onde o `reveal` a empurrou. O véu
    /// cobre o `×` e as primeiras letras quando a ativa encosta na borda.
    #[test]
    fn every_active_pill_ends_up_inside_the_view_and_clear_of_the_veil() {
        for n in [14usize, 15, 20, 40, 80] {
            let widths = vec![PILL; n];
            let total = content_width(&widths);
            for active in 0..n {
                let offset = reveal(0.0, &widths, VIEW, active);
                let (left, right) = span(&widths, offset, active);
                assert!(
                    left >= -0.01 && right <= VIEW + 0.01,
                    "n={n} ativa={active} offset={offset}: {left}..{right} fora de 0..{VIEW}"
                );
                let (left_veil, right_veil) = edges(offset, 0.0, total, VIEW);
                if left_veil {
                    assert!(
                        left >= VEIL - 0.01,
                        "n={n} ativa={active}: {left} debaixo do véu esquerdo"
                    );
                }
                if right_veil {
                    assert!(
                        right <= VIEW - VEIL + 0.01,
                        "n={n} ativa={active}: {right} debaixo do véu direito"
                    );
                }
            }
        }
    }

    /// A última aba de 80 põe a faixa no fim do conteúdo — e o conteúdo acaba
    /// na largura do véu antes da borda, que é faixa vazia coberta por ele.
    #[test]
    fn the_last_tab_ends_the_scroll_at_the_content_edge() {
        let widths = vec![PILL; 80];
        let total = content_width(&widths);
        let offset = reveal(0.0, &widths, VIEW, 79);
        assert!((offset - (total - (VIEW - VEIL))).abs() < 0.01, "{offset}");
        let (_, right) = span(&widths, offset, 79);
        assert!((right - (VIEW - VEIL)).abs() < 0.01, "{right}");
    }

    /// O véu marca só a ponta que esconde pílula: nenhuma com tudo à vista,
    /// a direita no começo do conteúdo, a esquerda no fim, as duas no meio.
    #[test]
    fn the_veil_marks_only_the_ends_that_hide_a_pill() {
        let widths = vec![PILL; 40];
        let total = content_width(&widths);
        assert_eq!(edges(0.0, 0.0, total, VIEW), (false, true));
        assert_eq!(
            edges(reveal(0.0, &widths, VIEW, 39), 0.0, total, VIEW),
            (true, false)
        );
        assert_eq!(edges(500.0, 0.0, total, VIEW), (true, true));
        let fitting = content_width(&[PILL; 10]);
        assert_eq!(
            edges(0.0, (VIEW - fitting) / 2.0, fitting, VIEW),
            (false, false)
        );
    }

    /// Na banda em que o conteúdo cabe por pouco (menos de dois véus de folga) o
    /// véu não entra na conta: o respiro do fim é do conteúdo que transborda, e
    /// sem isso o `reveal` pediria uma rolagem que o `scrollable` não dá.
    #[test]
    fn a_strip_that_just_fits_never_asks_for_an_unreachable_scroll() {
        let w = (VIEW - 10.0 - 11.0 * GAP) / 12.0;
        let widths = vec![w; 12];
        let total = content_width(&widths);
        assert!(total < VIEW && VIEW - total < 2.0 * VEIL, "{total}");
        assert_eq!(max_offset(0.0, total, VIEW), 0.0);
        assert_eq!(reveal(0.0, &widths, VIEW, 11), 0.0);
        assert_eq!(reveal(0.0, &widths, VIEW, 0), 0.0);
    }

    /// Cabendo tudo a faixa não rola: o offset volta a zero mesmo pedindo a
    /// última aba, e qualquer rolagem anterior é descartada.
    #[test]
    fn a_fitting_strip_never_scrolls() {
        let widths = vec![PILL; 10];
        assert_eq!(reveal(0.0, &widths, VIEW, 9), 0.0);
        assert_eq!(reveal(240.0, &widths, VIEW, 0), 0.0);
        // Sem janela medida (primeiro quadro) também não há rolagem.
        assert_eq!(reveal(120.0, &widths, 0.0, 9), 0.0);
    }

    /// Pílula de título longo maior que a vista disponível (700 px com busca
    /// cheia): o `reveal` encosta na borda esquerda e fica ali, sem alternar
    /// entre as duas pontas a cada Enter ou clique nos chevrons.
    #[test]
    fn a_pill_wider_than_the_view_stays_at_the_left_edge() {
        let widths = vec![PILL, PILL, 300.0, PILL, PILL];
        let view = 150.0;
        let left = widths[..2].iter().sum::<f32>() + 2.0 * GAP;
        let max = max_offset(0.0, content_width(&widths), view);
        let from_start = reveal(0.0, &widths, view, 2);
        assert_eq!(from_start, left);
        assert_eq!(reveal(max, &widths, view, 2), left, "vindo do fim");
        assert_eq!(
            reveal(from_start, &widths, view, 2),
            from_start,
            "o segundo gesto não pode voltar para a direita"
        );
    }

    /// A aba ativa já visível e fora do véu não move a faixa: a rolagem do
    /// usuário fica onde ele deixou, e só a aba que sai da área limpa puxa.
    #[test]
    fn reveal_moves_the_least_needed() {
        let widths = vec![PILL; 80];
        // 500..1916 mostra as abas 4..16; a 5 está dentro e longe do véu.
        assert_eq!(reveal(500.0, &widths, VIEW, 5), 500.0);
        // A 3 ficou à esquerda: para antes dela, com a folga do véu.
        let left = 3.0 * (PILL + GAP);
        assert!((reveal(500.0, &widths, VIEW, 3) - (left - VEIL)).abs() < 0.01);
        // A 20 ficou à direita: para depois dela, com a folga do véu.
        let right = 20.0 * (PILL + GAP) + PILL;
        assert!((reveal(500.0, &widths, VIEW, 20) - (right + VEIL - VIEW)).abs() < 0.01);
    }
}
