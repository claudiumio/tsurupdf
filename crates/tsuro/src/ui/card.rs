//! Superfície elevada — o cartão que flutua sobre o chrome ou sobre a página.
//!
//! A receita é uma só (spec §4/§5): fundo `elevated`, o fio do preset e a
//! sombra; o que muda entre menu, folha e popover é o raio e a altura da
//! sombra. Antes isso eram três funções do `kiri` chamadas de oito sítios.

use iced::widget::container;
use iced::{Background, Border, Color, Shadow, Theme};

use crate::kiri::{self, Elevation, Radius, Tokens};

/// As três superfícies elevadas do app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Surface {
    /// Menu ⋯ e menus de contexto: raio 12, sombra de 4/24.
    Menu,
    /// Folha de diálogo — impressão, recuperação, posições, aviso de fechar,
    /// aviso de salvar e Sobre: raio 26 e a sombra mais larga do popover.
    /// Configurações não é uma delas: a folha dela tem estilo próprio.
    Sheet,
    /// Popover da paleta: raio 20, um por vez.
    Popover,
}

/// Medidas do cartão. O fio vem do preset de elevação: o iced não tem
/// `shadow spread`, então o anel do kit é uma borda.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Spec {
    pub radius: f32,
    pub ring: Option<(f32, Color)>,
    pub shadows: [Option<Shadow>; 2],
}

pub(crate) fn spec(surface: Surface) -> Spec {
    let (role, preset) = match surface {
        Surface::Menu => (Radius::Menu, Elevation::Menu),
        Surface::Sheet => (Radius::Sheet, Elevation::Popover),
        Surface::Popover => (Radius::Popover, Elevation::Popover),
    };
    let elevation = kiri::elevation(preset);
    Spec {
        radius: kiri::radius(role),
        ring: elevation.ring,
        shadows: elevation.shadows,
    }
}

/// Estilo do cartão: fundo `elevated`, fio `line_elevated` e a primeira
/// camada de sombra. `text_color` é `ink` porque o padrão do iced falha no
/// tema claro.
pub fn style(tokens: Tokens, surface: Surface) -> impl Fn(&Theme) -> container::Style {
    let spec = spec(surface);
    move |_| container::Style {
        background: Some(Background::Color(tokens.elevated)),
        border: Border {
            color: tokens.line_elevated,
            width: spec.ring.map_or(0.0, |(width, _)| width.max(1.0)),
            radius: spec.radius.into(),
        },
        shadow: spec.shadows[0].unwrap_or_default(),
        text_color: Some(tokens.ink),
        ..container::Style::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Lang;
    use crate::kiri::Theme as KiriTheme;

    fn tokens(theme: KiriTheme) -> Tokens {
        Tokens::for_theme(theme, Lang::Pt)
    }

    #[test]
    fn each_surface_takes_its_own_radius() {
        assert_eq!(spec(Surface::Menu).radius, kiri::radius(Radius::Menu));
        assert_eq!(spec(Surface::Sheet).radius, kiri::radius(Radius::Sheet));
        assert_eq!(spec(Surface::Popover).radius, kiri::radius(Radius::Popover));
        assert!(
            spec(Surface::Menu).radius < spec(Surface::Popover).radius
                && spec(Surface::Popover).radius < spec(Surface::Sheet).radius,
            "menu < popover < folha"
        );
    }

    /// A folha usa a sombra do popover, não a do menu: é o que dá a altura de
    /// diálogo. Se alguém trocar o preset, este teste cai.
    #[test]
    fn the_sheet_carries_the_dialog_shadow() {
        let menu = kiri::elevation(Elevation::Menu).shadows[0];
        let dialog = kiri::elevation(Elevation::Popover).shadows[0];
        assert_eq!(spec(Surface::Menu).shadows[0], menu);
        assert_eq!(spec(Surface::Sheet).shadows[0], dialog);
        assert_ne!(menu, dialog);
    }

    #[test]
    fn the_card_reads_the_tokens_and_keeps_a_one_pixel_fio() {
        for theme in [KiriTheme::Light, KiriTheme::Dark] {
            let t = tokens(theme);
            let card = style(t, Surface::Sheet)(&Theme::Light);
            assert_eq!(card.background, Some(Background::Color(t.elevated)));
            assert_eq!(card.border.color, t.line_elevated);
            assert_eq!(card.border.width, 1.0, "o anel de 0,5 do kit vira 1 px");
            assert_eq!(card.text_color, Some(t.ink));
        }
    }
}
