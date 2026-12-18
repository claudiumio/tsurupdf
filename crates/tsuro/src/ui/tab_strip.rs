//! Faixa de abas (spec §5 Abas): a tira que hospeda as pílulas de `ui::tab`
//! quando há dois ou mais documentos abertos. Altura de `Metrics::
//! tab_strip_height` (a pílula de 26 mais `TAB_STRIP_AIR` em cima e embaixo),
//! fundo `chrome`, gap de 4 entre pílulas e 8 de respiro nas pontas.
//!
//! O grupo centra na janela, como a pílula da barra e a faixa de comandos: as
//! duas sobras `Fill` dos lados recuam quando as abas não cabem e a faixa volta
//! a começar na borda. Não há `preview`: a faixa em si não tem estado — quem
//! escolhe superfície (e peso do rótulo) é a pílula, em `ui::tab`.

use iced::widget::{container, row, Row, Space};
use iced::{Alignment, Background, Element, Length, Padding, Theme};

use crate::kiri::{self, Metrics, Tokens};

/// Medidas da faixa. `air` é o respiro em cima e embaixo da pílula, `gap` o vão
/// entre duas pílulas e `side_pad` o respiro nas duas pontas da tira.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spec {
    pub height: f32,
    pub air: f32,
    pub gap: f32,
    pub side_pad: f32,
}

pub fn spec(metrics: Metrics) -> Spec {
    Spec {
        height: metrics.tab_strip_height(),
        air: kiri::TAB_STRIP_AIR,
        gap: 4.0,
        side_pad: 8.0,
    }
}

/// Estilo da tira: fundo `chrome`, sem moldura — a faixa separa a barra das
/// abas pelo próprio fundo, e o fio fica com quem vem abaixo dela.
pub fn style(tokens: Tokens) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(tokens.chrome)),
        ..container::Style::default()
    }
}

/// Faixa em construção. Cada pílula chega pronta de `ui::tab`; a faixa só
/// espaça, centraliza e pinta o fundo.
pub struct Strip<'a, M> {
    tokens: Tokens,
    pills: Vec<Element<'a, M>>,
}

pub fn strip<'a, M>(tokens: Tokens) -> Strip<'a, M> {
    Strip {
        tokens,
        pills: Vec::new(),
    }
}

impl<'a, M: 'a> Strip<'a, M> {
    pub fn push(mut self, pill: impl Into<Element<'a, M>>) -> Self {
        self.pills.push(pill.into());
        self
    }

    pub fn view(self) -> Element<'a, M> {
        let spec = spec(Metrics::current());
        let mut line: Row<'a, M> = Row::new().spacing(spec.gap).align_y(Alignment::Center);
        for pill in self.pills {
            line = line.push(pill);
        }
        container(
            row![
                Space::new().width(Length::Fill),
                line,
                Space::new().width(Length::Fill)
            ]
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .height(Length::Fixed(spec.height))
        .padding(Padding::from([spec.air, spec.side_pad]))
        .align_y(Alignment::Center)
        .style(style(self.tokens))
        .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Lang;
    use crate::kiri::{Platform, Theme as KiriTheme};

    /// A faixa tem a altura da pílula mais o respiro dos dois lados em todas as
    /// plataformas, e o respiro não é literal do chamador.
    #[test]
    fn the_strip_is_the_pill_plus_its_air() {
        for platform in [Platform::MacOs, Platform::Windows, Platform::Linux] {
            let metrics = Metrics::for_platform(platform);
            let spec = spec(metrics);
            assert_eq!(spec.height, metrics.tab_strip_height(), "{platform:?}");
            assert_eq!(spec.air, kiri::TAB_STRIP_AIR, "{platform:?}");
            // O piso do kit é a pílula mais o respiro; onde o controle da
            // plataforma é mais alto, a tira cresce com ele (Linux, 34 + 2).
            assert_eq!(
                spec.height,
                (metrics.control + 2.0).max(kiri::TAB_PILL_HEIGHT + 2.0 * kiri::TAB_STRIP_AIR),
                "{platform:?}"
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
}
