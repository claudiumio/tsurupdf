//! Aba do kit (spec §5 Abas): pílula de 26 de altura, raio `Radius::Tab` (9),
//! sem moldura. A ativa leva `surface` e texto `ink`; a inativa é transparente
//! e o texto cai para `muted`.
//!
//! A mesma pílula aparece em dois lugares: sozinha na barra (a aba do
//! documento aberto, com o nome e o ×, para o PDF se ler como aba antes de a
//! faixa existir) e repetida na faixa de abas. O que muda é só o inset da
//! esquerda — 9 na barra, onde o nome nasce do canto arredondado, e 1 na
//! faixa —, então ele é papel ([`Placement`]) e não número do chamador.

use iced::widget::container;
use iced::{Background, Border, Color, Element, Length, Padding, Theme};

use crate::kiri::{self, Radius, Tokens};

/// Estado da pílula: a aba ativa e as demais.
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
