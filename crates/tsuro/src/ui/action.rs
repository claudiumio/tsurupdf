//! Ação com rótulo — o botão de texto dos overlays, dos diálogos e do HUD.
//!
//! Só a geometria e a pintura moram aqui; o conteúdo (um `text`, ou o par
//! "Enviando" + pontos) vem do chamador. Hoje os dois papéis desenham com as
//! medidas que o app já usa — 32 de altura, padding 8/12, primário pílula e
//! fantasma reto — porque a spec §9 dos diálogos pede "botões 28 pílula" e a
//! troca do fantasma para pílula é decisão de design, não de migração.

use iced::widget::button;
use iced::{Background, Border, Color, Element, Length, Padding, Shadow};

use crate::kiri::{self, Tokens};
use crate::ui::{lift, Role, State};

/// Medidas de uma ação com rótulo. `radius` distingue os dois papéis porque os
/// dois desenhos de hoje diferem: o primário é pílula, o fantasma é reto.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spec {
    pub height: f32,
    pub pad_x: f32,
    pub pad_y: f32,
    pub radius: f32,
}

pub fn spec(role: Role) -> Spec {
    Spec {
        height: 32.0,
        pad_x: 12.0,
        pad_y: 8.0,
        radius: match role {
            Role::Primary => kiri::radius(kiri::Radius::Pill),
            _ => kiri::radius(kiri::Radius::Button),
        },
    }
}

/// Ação de rótulo: papel, conteúdo, estado de trabalho e a mensagem.
pub struct Action<'a, M> {
    tokens: Tokens,
    role: Role,
    content: Element<'a, M>,
    busy: bool,
    on_press: Option<M>,
}

/// Ação principal: acento cheio, texto da superfície.
pub fn primary<'a, M: 'a>(
    tokens: Tokens,
    content: impl Into<Element<'a, M>>,
) -> Action<'a, M> {
    Action {
        tokens,
        role: Role::Primary,
        content: content.into(),
        busy: false,
        on_press: None,
    }
}

/// Ação secundária: sem fundo no repouso, `muted` que sobe para `ink` no hover.
pub fn ghost<'a, M: 'a>(tokens: Tokens, content: impl Into<Element<'a, M>>) -> Action<'a, M> {
    Action {
        tokens,
        role: Role::Ghost,
        content: content.into(),
        busy: false,
        on_press: None,
    }
}

impl<'a, M: Clone + 'a> Action<'a, M> {
    /// Trabalho em curso: o botão está desligado, mas o acento fica porque é
    /// status e não indisponibilidade — um CTA que só espera não pode parecer
    /// desligado.
    pub fn busy(mut self, busy: bool) -> Self {
        self.busy = busy;
        self
    }

    pub fn on_press(mut self, message: M) -> Self {
        self.on_press = Some(message);
        self
    }

    pub fn on_press_maybe(mut self, message: Option<M>) -> Self {
        self.on_press = message;
        self
    }

    pub fn view(self) -> Element<'a, M> {
        self.build(None)
    }

    /// Força um estado (catálogo e regressão visual) com a mesma geometria e a
    /// mesma tabela de pintura do `view()`.
    pub fn preview(self, state: State) -> Element<'a, M> {
        self.build(Some(state))
    }

    fn build(self, forced: Option<State>) -> Element<'a, M> {
        let Self {
            tokens,
            role,
            content,
            busy,
            on_press,
        } = self;
        let spec = spec(role);
        let disabled = match forced {
            Some(state) => state == State::Disabled,
            None => on_press.is_none(),
        };
        let style = move |_theme: &iced::Theme, status: button::Status| {
            let status = match forced {
                Some(state) => state.status(),
                None => status,
            };
            paint(tokens, role, busy, status)
        };
        let handler = if disabled { None } else { on_press };
        button(content)
            .height(Length::Fixed(spec.height))
            .padding(Padding::from([spec.pad_y, spec.pad_x]))
            .style(style)
            .on_press_maybe(handler)
            .into()
    }
}

/// Tabela de pintura. Só esta função decide superfície, texto e anel.
pub(crate) fn paint(
    tokens: Tokens,
    role: Role,
    busy: bool,
    status: button::Status,
) -> button::Style {
    use button::Status;
    let hot = matches!(status, Status::Hovered | Status::Pressed);
    let disabled = matches!(status, Status::Disabled);
    let (background, text_color) = match role {
        Role::Primary => {
            if disabled && !busy {
                (tokens.track, tokens.faint)
            } else if hot {
                (lift(tokens.accent, 0.08), tokens.bg)
            } else {
                (tokens.accent, tokens.bg)
            }
        }
        Role::Danger => {
            if disabled {
                (tokens.track, tokens.faint)
            } else if hot {
                (lift(tokens.danger, 0.08), tokens.page)
            } else {
                (tokens.danger, tokens.page)
            }
        }
        _ => {
            let background = if disabled {
                Color::TRANSPARENT
            } else if hot {
                tokens.hover
            } else {
                Color::TRANSPARENT
            };
            let text_color = if disabled {
                tokens.faint
            } else if hot {
                tokens.ink
            } else {
                tokens.muted
            };
            (background, text_color)
        }
    };
    let spec = spec(role);
    button::Style {
        snap: true,
        background: Some(Background::Color(background)),
        text_color,
        border: Border {
            radius: spec.radius.into(),
            ..Border::default()
        },
        shadow: Shadow::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Lang;
    use crate::kiri::Theme;

    fn tokens(theme: Theme) -> Tokens {
        Tokens::for_theme(theme, Lang::Pt)
    }

    #[test]
    fn spec_keeps_the_measures_the_app_draws_today() {
        let primary = spec(Role::Primary);
        assert_eq!(primary.height, 32.0, "rótulo 13 + 8 de padding em cima e embaixo");
        assert_eq!(primary.pad_x, 12.0);
        assert_eq!(primary.pad_y, 8.0);
        assert_eq!(primary.radius, 99.0, "o primário já é pílula");
        let ghost = spec(Role::Ghost);
        assert_eq!(ghost.height, primary.height, "os dois sentam na mesma linha");
        assert_eq!(ghost.radius, 6.0, "o fantasma de hoje é reto");
    }

    #[test]
    fn primary_fills_with_the_accent_and_keeps_it_while_busy() {
        let t = tokens(Theme::Dark);
        let rest = paint(t, Role::Primary, false, button::Status::Active);
        assert_eq!(rest.background, Some(Background::Color(t.accent)));
        assert_eq!(rest.text_color, t.bg);
        let hot = paint(t, Role::Primary, false, button::Status::Hovered);
        assert_eq!(hot.background, Some(Background::Color(t.accent)));
        let off = paint(t, Role::Primary, false, button::Status::Disabled);
        assert_eq!(off.background, Some(Background::Color(t.track)));
        assert_eq!(off.text_color, t.faint, "desligado não disputa o acento");
        let busy = paint(t, Role::Primary, true, button::Status::Disabled);
        assert_eq!(
            busy.background,
            Some(Background::Color(t.accent)),
            "em envio o acento é status, não indisponibilidade"
        );
    }

    #[test]
    fn ghost_rises_from_transparent_to_hover() {
        let t = tokens(Theme::Dark);
        let rest = paint(t, Role::Ghost, false, button::Status::Active);
        assert_eq!(rest.background, Some(Background::Color(Color::TRANSPARENT)));
        assert_eq!(rest.text_color, t.muted);
        let hot = paint(t, Role::Ghost, false, button::Status::Hovered);
        assert_eq!(hot.background, Some(Background::Color(t.hover)));
        assert_eq!(hot.text_color, t.ink);
        let off = paint(t, Role::Ghost, false, button::Status::Disabled);
        assert_eq!(off.text_color, t.faint);
    }

    #[test]
    fn danger_is_the_red_of_the_kit() {
        let t = tokens(Theme::Light);
        let rest = paint(t, Role::Danger, false, button::Status::Active);
        assert_eq!(rest.background, Some(Background::Color(t.danger)));
        assert_eq!(rest.text_color, t.page);
    }
}
