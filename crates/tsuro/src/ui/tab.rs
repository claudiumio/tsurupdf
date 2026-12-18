//! Aba do kit (spec §5 Abas): pílula de 26 de altura, raio `Radius::Tab` (9),
//! sem moldura. A ativa leva `surface` e texto `ink`; a inativa é transparente
//! e o texto cai para `muted`.
//!
//! A mesma pílula aparece em dois lugares: sozinha na barra (a aba do
//! documento aberto, com o nome e o ×, para o PDF se ler como aba antes de a
//! faixa existir) e repetida na faixa de abas. O padding de 1 é o do kit — o
//! hover do botão de fechar não encosta na borda; o inset da esquerda muda
//! entre os dois (9 na barra, onde o nome nasce do canto arredondado, e 1 na
//! faixa), então ele entra pelo chamador.

use iced::widget::container;
use iced::{Background, Border, Color, Element, Length, Padding, Theme};

use crate::kiri::{self, Radius, Tokens};

/// Estado da pílula: a aba ativa e as demais.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Surface {
    Active,
    Rest,
}

/// Medidas da pílula. A altura é a de `chrome_rows` — a faixa de abas e a
/// pílula da barra medem a mesma coisa, senão o chrome dança entre os dois.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spec {
    pub height: f32,
    pub pad: f32,
}

pub fn spec() -> Spec {
    Spec {
        height: kiri::TAB_PILL_HEIGHT,
        pad: 1.0,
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

/// Pílula em construção. Sem `active` ela nasce inativa; sem `inset_left` o
/// padding é o do kit (1 nos quatro lados).
pub struct Tab<'a, M> {
    tokens: Tokens,
    content: Element<'a, M>,
    surface: Surface,
    pad: Padding,
}

pub fn tab<'a, M>(tokens: Tokens, content: impl Into<Element<'a, M>>) -> Tab<'a, M> {
    Tab {
        tokens,
        content: content.into(),
        surface: Surface::Rest,
        pad: Padding::from(spec().pad),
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

    /// Inset da esquerda do conteúdo, com o resto do padding do kit. A barra
    /// pede 9 (o nome nasce a 1 + 8 do canto, como na faixa); a faixa fica no 1.
    pub fn inset_left(mut self, inset: f32) -> Self {
        self.pad.left = inset;
        self
    }

    pub fn view(self) -> Element<'a, M> {
        container(self.content)
            .padding(self.pad)
            .height(Length::Fixed(spec().height))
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
        let spec = spec();
        assert_eq!(spec.height, 26.0, "spec §5: aba de 26 de altura");
        assert_eq!(spec.pad, 1.0, "o hover do × não encosta na borda");
        assert_eq!(radius(Radius::Tab), 9.0, "spec §5: raio da aba");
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

    #[test]
    fn inset_left_moves_only_the_left_edge() {
        let t = Tokens::for_theme(KiriTheme::Light, Lang::Pt);
        let pill = tab::<()>(t, iced::widget::Space::new()).inset_left(9.0);
        assert_eq!(
            pill.pad,
            Padding {
                top: 1.0,
                right: 1.0,
                bottom: 1.0,
                left: 9.0
            }
        );
        assert_eq!(pill.active(true).surface, Surface::Active);
    }
}
