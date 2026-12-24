//! Aba do kit (spec §5 Abas): pílula de 26 de altura, raio `Radius::Tab` (9),
//! sem moldura. A ativa leva `surface` e texto `ink`; a inativa é transparente
//! e o texto cai para `muted`.
//!
//! A mesma pílula aparece em dois lugares: sozinha na barra (a aba do
//! documento aberto, com o nome e o ×, para o PDF se ler como aba antes de a
//! faixa existir) e repetida na faixa de abas. O que muda é só o inset da
//! esquerda — 9 na barra, onde o nome nasce do canto arredondado, e 1 na
//! faixa —, então ele é papel ([`Placement`]) e não número do chamador.

use iced::widget::{button, container, text};
use iced::{Background, Border, Color, Element, Length, Padding, Theme};

use crate::kiri::{self, Radius, Tokens};

/// Estado da pílula: a aba ativa e as demais. O estado carrega dois papéis: a superfície e o peso do rótulo; os dois sites (a faixa e a pílula da
/// barra) leem o peso daqui, não de um `true` de ênfase solto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Surface {
    Active,
    Rest,
}

/// Onde a pílula mora. O inset da barra é `1 + 8`: os 8 são o padding do
/// botão do nome na faixa (`Padding::from([4, 8])` em `view.rs`), então os dois
/// sítios alinham o nome pelo mesmo ponto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    Bar,
    Strip,
}

/// Estilo do rótulo no papel: a ativa leva peso 600 (spec §5), a inativa fica
/// na Regular. É o mesmo peso que `fit_label` mede e que o orçamento da barra
/// usa, então o desenho e a conta não podem divergir.
pub fn label_style(surface: Surface) -> kiri::TextStyle {
    kiri::text_style(kiri::TextKind::Body, surface == Surface::Active)
}

/// O peso do rótulo como a fonte o desenha — o mesmo que a medida usa.
fn fit_weight(surface: Surface) -> crate::fit::Weight {
    match label_style(surface).weight {
        600 => crate::fit::Weight::SemiBold,
        500 => crate::fit::Weight::Medium,
        _ => crate::fit::Weight::Regular,
    }
}

/// Nome do documento com elipse no meio, cortado no peso em que ele vai ser
/// desenhado: na ativa, a fonte é mais larga e o mesmo orçamento devolve menos
/// glifos.
pub fn fit_label(name: &str, surface: Surface) -> String {
    fit_label_to(name, surface, kiri::TAB_NAME_MAX)
}

/// Mesmo corte, com teto menor quando a barra apertada precisa abrir espaço
/// para a busca sem cobrir o campo.
pub(crate) fn fit_label_to(name: &str, surface: Surface, max: f32) -> String {
    let style = label_style(surface);
    crate::fit::fit_at(name, max.max(0.0), style.size, fit_weight(surface))
}

/// Largura de um rótulo já cortado, no peso do papel. É o número que o
/// orçamento da barra soma — medir na Regular fazia a pílula crescer sem a
/// conta saber, porque a ativa é 600.
pub fn label_width(text: &str, surface: Surface) -> f32 {
    let style = label_style(surface);
    crate::fit::width_px_at(text, style.size, fit_weight(surface))
}

/// Padding do nome dentro da pílula. Mora aqui porque é o mesmo nos dois
/// sítios: sem ele a pílula do catálogo saía 16 px mais estreita que a real.
pub const LABEL_PAD: Padding = Padding {
    top: 4.0,
    right: 8.0,
    bottom: 4.0,
    left: 8.0,
};

/// Nome da aba como botão. Fonte, corte e padding do rótulo saem todos daqui,
/// então o app e a bancada do catálogo desenham a mesma pílula em vez de duas
/// parecidas.
pub fn label_button<'a, M: 'a>(
    tokens: Tokens,
    name: &str,
    surface: Surface,
    on_press: M,
) -> button::Button<'a, M> {
    let style = label_style(surface);
    let active = surface == Surface::Active;
    button(
        text(fit_label(name, surface))
            .size(style.size)
            .line_height(style.line_height)
            .font(style.font())
            .color(if active { tokens.ink } else { tokens.muted }),
    )
    .padding(LABEL_PAD)
    .style(kiri::ibtn_style(tokens, false))
    .on_press(on_press)
}

/// Medidas da pílula. A altura é a de `chrome_rows` — a faixa de abas e a
/// pílula da barra medem a mesma coisa, senão o chrome dança entre os dois.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spec {
    pub height: f32,
    pub pad: Padding,
}

pub fn spec(placement: Placement) -> Spec {
    Spec {
        height: kiri::TAB_PILL_HEIGHT,
        pad: Padding {
            top: 1.0,
            right: 1.0,
            bottom: 1.0,
            left: match placement {
                Placement::Bar => 9.0,
                Placement::Strip => 1.0,
            },
        },
    }
}

/// Estilo da pílula: a ativa pinta `surface`, a inativa é transparente; a
/// moldura é sempre zero (a spec não pede fio na aba).
pub fn style(tokens: Tokens, surface: Surface) -> impl Fn(&Theme) -> container::Style {
    move |_| {
        let active = surface == Surface::Active;
        container::Style {
            background: Some(Background::Color(if active {
                tokens.surface
            } else {
                Color::TRANSPARENT
            })),
            border: Border {
                radius: kiri::radius(Radius::Tab).into(),
                ..Border::default()
            },
            text_color: Some(if active { tokens.ink } else { tokens.muted }),
            ..container::Style::default()
        }
    }
}

/// Pílula em construção. Sem `active` ela nasce inativa e, sem `placement`, é
/// a da faixa.
pub struct Tab<'a, M> {
    tokens: Tokens,
    content: Element<'a, M>,
    surface: Surface,
    placement: Placement,
}

pub fn tab<'a, M>(tokens: Tokens, content: impl Into<Element<'a, M>>) -> Tab<'a, M> {
    Tab {
        tokens,
        content: content.into(),
        surface: Surface::Rest,
        placement: Placement::Strip,
    }
}

impl<'a, M: 'a> Tab<'a, M> {
    pub fn active(mut self, active: bool) -> Self {
        self.surface = if active {
            Surface::Active
        } else {
            Surface::Rest
        };
        self
    }

    pub fn placement(mut self, placement: Placement) -> Self {
        self.placement = placement;
        self
    }

    /// Superfície forçada, para o catálogo e a regressão visual. A aba não tem
    /// pintura de ponteiro: o estado dela é a superfície, não o `State` do
    /// botão, então o preview recebe o mesmo tipo que o `style`.
    pub fn preview(self, surface: Surface) -> Self {
        self.active(surface == Surface::Active)
    }

    pub fn view(self) -> Element<'a, M> {
        let spec = spec(self.placement);
        container(self.content)
            .padding(spec.pad)
            .height(Length::Fixed(spec.height))
            .style(style(self.tokens, self.surface))
            .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Lang;
    use crate::kiri::{radius, Theme as KiriTheme};

    #[test]
    fn the_pill_is_the_tab_of_the_spec() {
        for placement in [Placement::Bar, Placement::Strip] {
            assert_eq!(
                spec(placement).height,
                26.0,
                "spec §5: aba de 26 de altura ({placement:?})"
            );
        }
        assert_eq!(radius(Radius::Tab), 9.0, "spec §5: raio da aba");
    }

    /// O inset é a única diferença entre os dois lugares: 1 nos quatro lados na
    /// faixa, 9 à esquerda na barra (o 1 do kit mais os 8 do botão do nome).
    #[test]
    fn placement_sets_only_the_left_inset() {
        assert_eq!(spec(Placement::Strip).pad, Padding::from(1.0));
        assert_eq!(
            spec(Placement::Bar).pad,
            Padding {
                top: 1.0,
                right: 1.0,
                bottom: 1.0,
                left: 9.0
            }
        );
    }

    #[test]
    fn active_fills_and_rest_stays_flat() {
        for theme in [KiriTheme::Light, KiriTheme::Dark] {
            let t = Tokens::for_theme(theme, Lang::Pt);
            let rest = style(t, Surface::Rest)(&Theme::Light);
            assert!(matches!(rest.background, Some(Background::Color(c)) if c.a == 0.0));
            assert_eq!(rest.border.width, 0.0, "{theme:?}");
            assert_eq!(rest.border.radius, radius(Radius::Tab).into(), "{theme:?}");
            assert_eq!(rest.text_color, Some(t.muted), "{theme:?}");
            let active = style(t, Surface::Active)(&Theme::Light);
            assert!(
                matches!(active.background, Some(Background::Color(c)) if c == t.surface),
                "{theme:?}"
            );
            assert_eq!(active.border.width, 0.0, "{theme:?}");
            assert_eq!(
                active.border.radius,
                radius(Radius::Tab).into(),
                "{theme:?}"
            );
            assert_eq!(active.text_color, Some(t.ink), "{theme:?}");
        }
    }

    /// O peso é papel do estado: a ativa é 600, a inativa Regular (spec §5). É
    /// a divergência que o `ui::tab` resolve — a faixa já desenhava 600 e a
    /// pílula da barra desenhava 400 para a mesma aba.
    #[test]
    fn the_active_label_is_semibold_and_the_rest_is_regular() {
        for theme in [KiriTheme::Light, KiriTheme::Dark] {
            let t = Tokens::for_theme(theme, Lang::Pt);
            let active = style(t, Surface::Active)(&Theme::Light).text_color;
            let rest = style(t, Surface::Rest)(&Theme::Light).text_color;
            assert_eq!(active, Some(t.ink), "{theme:?}");
            assert_eq!(rest, Some(t.muted), "{theme:?}");
        }
        assert_eq!(label_style(Surface::Active).weight, 600, "spec §5");
        assert_eq!(label_style(Surface::Rest).weight, 400);
        assert_eq!(label_style(Surface::Active).size, 13.0);
    }

    /// O corte mede o peso em que o nome é desenhado: a 600 a fonte é mais
    /// larga, então o mesmo orçamento devolve um nome mais curto. Cortar na
    /// Regular deixa a elipse curta e o texto desenhado passa do orçamento.
    #[test]
    fn the_fit_measures_the_weight_it_draws() {
        let long = "Contrato_de_Locacao_Comercial_v12_final_assinado.pdf";
        let rest = fit_label(long, Surface::Rest);
        let active = fit_label(long, Surface::Active);
        assert!(
            rest.contains('…') && active.contains('…'),
            "{rest} / {active}"
        );
        assert!(
            active.chars().count() <= rest.chars().count(),
            "a ativa devolveu mais glifos: {} vs {}",
            active.chars().count(),
            rest.chars().count()
        );
        assert!(
            label_width(&active, Surface::Active) <= kiri::TAB_NAME_MAX + 0.5,
            "a ativa passa do orçamento: {}",
            label_width(&active, Surface::Active)
        );
        // Estrito: mutar `label_width` de volta para a Regular deixa os dois
        // lados iguais e este `>` cai — é o que prende o orçamento ao peso.
        assert!(
            label_width(&active, Surface::Active) > label_width(&active, Surface::Rest) + 1.0,
            "o mesmo nome é mais largo em 600: {} vs {}",
            label_width(&active, Surface::Active),
            label_width(&active, Surface::Rest)
        );
    }

    /// `preview` é o caminho do catálogo: ele força a superfície e o papel sem
    /// o chamador repetir literais de layout.
    #[test]
    fn preview_forces_the_surface_and_keeps_the_placement() {
        let t = Tokens::for_theme(KiriTheme::Light, Lang::Pt);
        let pill = || tab::<()>(t, iced::widget::Space::new()).placement(Placement::Bar);
        assert_eq!(pill().preview(Surface::Active).surface, Surface::Active);
        assert_eq!(pill().preview(Surface::Rest).surface, Surface::Rest);
        assert_eq!(pill().preview(Surface::Active).placement, Placement::Bar);
        assert_eq!(
            tab::<()>(t, iced::widget::Space::new()).placement,
            Placement::Strip
        );
    }
}
