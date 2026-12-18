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
use crate::ui::{lift, mix, Size, State};

/// Medidas de uma ação com rótulo. `radius` distingue os dois papéis porque os
/// dois desenhos de hoje diferem: o primário é pílula, o fantasma é reto.
///
/// Os três tamanhos são as três medidas que o app já usava inline (24 com
/// 4/10, 28 com 6/14, 32 com 8/12) — a migração nomeia o que existia em vez de
/// escolher um deles. O padrão é o 32 do HUD e dos diálogos; a spec §9 pede
/// "botões 28 pílula" para diálogo, e unificar os três numa medida só é decisão
/// de design, não de migração.
/// Os dois papéis que esta ação desenha — o vocabulário do `spec`. O `Role` do
/// stack é maior que isso e não entra na pintura: um `match` sobre ele obrigaria
/// a inventar pintura para papéis que nenhum construtor cria, e um `_` faria o
/// papel novo herdar a pintura do fantasma sem ninguém decidir.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Primary,
    Ghost,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spec {
    pub height: f32,
    pub pad_x: f32,
    pub pad_y: f32,
    pub radius: f32,
}

pub fn spec(kind: Kind, size: Size) -> Spec {
    let (height, pad_y, pad_x) = match size {
        Size::Mini => (24.0, 4.0, 10.0),
        Size::Regular => (28.0, 6.0, 14.0),
        Size::Large => (32.0, 8.0, 12.0),
    };
    Spec {
        height,
        pad_x,
        pad_y,
        radius: match kind {
            Kind::Primary => kiri::radius(kiri::Radius::Pill),
            Kind::Ghost => kiri::radius(kiri::Radius::Button),
        },
    }
}

/// Ação de rótulo: papel, conteúdo, estado de trabalho e a mensagem.
pub struct Action<'a, M> {
    tokens: Tokens,
    kind: Kind,
    content: Element<'a, M>,
    size: Size,
    width: Option<Length>,
    wrap: bool,
    focus: bool,
    busy: bool,
    on_press: Option<M>,
}

/// Ação principal: acento cheio, texto da superfície.
pub fn primary<'a, M: 'a>(tokens: Tokens, content: impl Into<Element<'a, M>>) -> Action<'a, M> {
    Action {
        tokens,
        kind: Kind::Primary,
        content: content.into(),
        size: Size::Large,
        width: None,
        wrap: false,
        focus: false,
        busy: false,
        on_press: None,
    }
}

/// Ação secundária: sem fundo no repouso, `muted` que sobe para `ink` no hover.
pub fn ghost<'a, M: 'a>(tokens: Tokens, content: impl Into<Element<'a, M>>) -> Action<'a, M> {
    Action {
        tokens,
        kind: Kind::Ghost,
        content: content.into(),
        size: Size::Large,
        width: None,
        wrap: false,
        focus: false,
        busy: false,
        on_press: None,
    }
}

impl<'a, M: Clone + 'a> Action<'a, M> {
    pub fn size(mut self, size: Size) -> Self {
        self.size = size;
        self
    }

    /// Largura explícita para a ação que ocupa a linha (a lista de posições do
    /// HUD é uma coluna de botões de largura cheia).
    pub fn width(mut self, width: Length) -> Self {
        self.width = Some(width);
        self
    }

    /// Rótulo que pode quebrar: a altura deixa de ser a da spec e passa a ser a
    /// do conteúdo mais o padding. A spec mede uma linha; com largura cheia e
    /// caminho longo, o `Fixed` cortaria a segunda linha — e com ela o número
    /// da página.
    pub fn wrap(mut self, wrap: bool) -> Self {
        self.wrap = wrap;
        self
    }

    /// Anel de foco do kit (spec §5). O iced não dá foco a botão: quem rastreia
    /// teclado passa o estado aqui, como o `ui::button` faz.
    pub fn focus(mut self, focus: bool) -> Self {
        self.focus = focus;
        self
    }

    /// Trabalho em curso: o botão está desligado, mas o acento fica porque é
    /// status e não indisponibilidade — um CTA que só espera não pode parecer
    /// desligado.
    pub fn busy(mut self, busy: bool) -> Self {
        self.busy = busy;
        self
    }

    pub fn on_press(mut self, message: M) -> Self {
        self.on_press = clickable(self.busy, Some(message));
        self
    }

    pub fn on_press_maybe(mut self, message: Option<M>) -> Self {
        self.on_press = clickable(self.busy, message);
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
            kind,
            content,
            size,
            width,
            wrap,
            focus,
            busy,
            on_press,
        } = self;
        let spec = spec(kind, size);
        let focus = focus || matches!(forced, Some(State::Focus));
        let disabled = match forced {
            Some(state) => state == State::Disabled,
            None => on_press.is_none(),
        };
        let style = move |_theme: &iced::Theme, status: button::Status| {
            let status = match forced {
                Some(state) => state.status(),
                None => status,
            };
            paint(tokens, kind, size, focus, busy, status)
        };
        let handler = clickable(busy, if disabled { None } else { on_press });
        let height = if wrap {
            Length::Shrink
        } else {
            Length::Fixed(spec.height)
        };
        let widget = button(content).height(height);
        let widget = match width {
            Some(width) => widget.width(width),
            None => widget,
        };
        widget
            .padding(Padding::from([spec.pad_y, spec.pad_x]))
            .style(style)
            .on_press_maybe(handler)
            .into()
    }
}

/// O trabalho em curso fecha o clique: o acento continua para o botão não
/// parecer desligado, mas o ponteiro não dispara a ação de novo.
fn clickable<M>(busy: bool, on_press: Option<M>) -> Option<M> {
    if busy {
        None
    } else {
        on_press
    }
}

/// Tabela de pintura. Só esta função decide superfície, texto e anel.
fn paint(
    tokens: Tokens,
    kind: Kind,
    size: Size,
    focus: bool,
    busy: bool,
    status: button::Status,
) -> button::Style {
    use button::Status;
    let hot = matches!(status, Status::Hovered | Status::Pressed);
    let disabled = matches!(status, Status::Disabled);
    let (background, text_color) = match kind {
        Kind::Primary => {
            if disabled && !busy {
                // `faint` puro sobre `track` passa do teto da banda: 1,98:1 no
                // escuro contra os 1,9 que o doc fixa, e um rótulo claro demais
                // lê como habilitado. 8% na direção da própria superfície põe
                // os dois temas dentro (1,86 escuro / 1,57 claro).
                (tokens.track, mix(tokens.faint, tokens.track, 0.08))
            } else if hot {
                (lift(tokens.accent, 0.08), tokens.bg)
            } else {
                (tokens.accent, tokens.bg)
            }
        }
        Kind::Ghost => {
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
    let spec = spec(kind, size);
    // No preenchido o anel é o `ink`: um anel de acento sobre acento não
    // apareceria.
    let (ring, ring_width) = if focus && !disabled {
        let color = if matches!(kind, Kind::Primary) {
            tokens.ink
        } else {
            tokens.accent
        };
        (color, 2.0)
    } else {
        (Color::TRANSPARENT, 0.0)
    };
    button::Style {
        snap: true,
        background: Some(Background::Color(background)),
        text_color,
        border: Border {
            color: ring,
            width: ring_width,
            radius: spec.radius.into(),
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
    fn spec_keeps_the_three_measures_the_app_draws_today() {
        let large = spec(Kind::Primary, Size::Large);
        assert_eq!((large.height, large.pad_y, large.pad_x), (32.0, 8.0, 12.0));
        assert_eq!(large.radius, 99.0, "o primário já é pílula");
        let regular = spec(Kind::Ghost, Size::Regular);
        assert_eq!(
            (regular.height, regular.pad_y, regular.pad_x),
            (28.0, 6.0, 14.0)
        );
        let mini = spec(Kind::Ghost, Size::Mini);
        assert_eq!((mini.height, mini.pad_y, mini.pad_x), (24.0, 4.0, 10.0));
        assert_eq!(mini.radius, 6.0, "o fantasma de hoje é reto");
        assert!(
            mini.height < regular.height && regular.height < large.height,
            "os três tamanhos crescem"
        );
    }

    /// A banda do doc é 1,4:1–1,9:1 contra a superfície do próprio controle:
    /// abaixo o glifo some, acima ele lê como habilitado. Os dois temas em
    /// teste porque o `faint` do escuro e o do claro erram por lados opostos —
    /// o escuro encosta no teto, o claro no piso.
    #[test]
    fn disabled_ink_holds_the_band_in_both_themes() {
        for theme in [Theme::Dark, Theme::Light] {
            let t = tokens(theme);
            let off = paint(
                t,
                Kind::Primary,
                Size::Large,
                false,
                false,
                button::Status::Disabled,
            );
            assert_eq!(off.background, Some(Background::Color(t.track)));
            let band = contrast(off.text_color, t.track);
            assert!(
                (1.4..=1.9).contains(&band),
                "{theme:?}: {band:.2}:1 fora da banda 1,4–1,9"
            );
        }
    }

    fn luma(color: Color) -> f32 {
        let channel = |v: f32| {
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(color.r) + 0.7152 * channel(color.g) + 0.0722 * channel(color.b)
    }

    fn contrast(a: Color, b: Color) -> f32 {
        let (x, y) = (luma(a), luma(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    #[test]
    fn primary_fills_with_the_accent_and_keeps_it_while_busy() {
        let t = tokens(Theme::Dark);
        let rest = paint(
            t,
            Kind::Primary,
            Size::Large,
            false,
            false,
            button::Status::Active,
        );
        assert_eq!(rest.background, Some(Background::Color(t.accent)));
        assert_eq!(rest.text_color, t.bg);
        let hot = paint(
            t,
            Kind::Primary,
            Size::Large,
            false,
            false,
            button::Status::Hovered,
        );
        assert_eq!(
            hot.background,
            Some(Background::Color(lift(t.accent, 0.08)))
        );
        assert!(
            matches!(hot.background, Some(Background::Color(c)) if c.r > t.accent.r),
            "o hover clareia o acento"
        );
        let off = paint(
            t,
            Kind::Primary,
            Size::Large,
            false,
            false,
            button::Status::Disabled,
        );
        assert_eq!(off.background, Some(Background::Color(t.track)));
        assert_ne!(off.text_color, t.accent, "desligado não disputa o acento");
        let busy = paint(
            t,
            Kind::Primary,
            Size::Large,
            false,
            true,
            button::Status::Disabled,
        );
        assert_eq!(
            busy.background,
            Some(Background::Color(t.accent)),
            "em envio o acento é status, não indisponibilidade"
        );
    }

    /// O foco é o anel de 2 px do kit, e no preenchido ele é `ink` — acento
    /// sobre acento não aparece.
    #[test]
    fn focus_rings_the_action() {
        for theme in [Theme::Dark, Theme::Light] {
            let t = tokens(theme);
            let ghost = paint(
                t,
                Kind::Ghost,
                Size::Large,
                true,
                false,
                button::Status::Active,
            );
            assert_eq!(ghost.border.color, t.accent, "{theme:?}");
            assert_eq!(ghost.border.width, 2.0);
            let primary = paint(
                t,
                Kind::Primary,
                Size::Large,
                true,
                false,
                button::Status::Active,
            );
            assert_eq!(primary.border.color, t.ink, "{theme:?}");
            let off = paint(
                t,
                Kind::Ghost,
                Size::Large,
                true,
                false,
                button::Status::Disabled,
            );
            assert_eq!(
                off.border.width, 0.0,
                "{theme:?}: desabilitado não tem anel"
            );
        }
    }

    #[test]
    fn ghost_rises_from_transparent_to_hover() {
        let t = tokens(Theme::Dark);
        let rest = paint(
            t,
            Kind::Ghost,
            Size::Large,
            false,
            false,
            button::Status::Active,
        );
        assert_eq!(rest.background, Some(Background::Color(Color::TRANSPARENT)));
        assert_eq!(rest.text_color, t.muted);
        let hot = paint(
            t,
            Kind::Ghost,
            Size::Large,
            false,
            false,
            button::Status::Hovered,
        );
        assert_eq!(hot.background, Some(Background::Color(t.hover)));
        assert_eq!(hot.text_color, t.ink);
        let off = paint(
            t,
            Kind::Ghost,
            Size::Large,
            false,
            false,
            button::Status::Disabled,
        );
        assert_eq!(
            off.text_color, t.faint,
            "o fantasma desenha sobre o que houver atrás"
        );
    }

    /// Envio em curso não aceita um segundo clique: o `busy` fecha o clique,
    /// senão salvar cópia e imprimir disparariam duas vezes.
    #[test]
    fn busy_closes_the_click_even_with_a_message() {
        assert_eq!(clickable(true, Some(1)), None);
        assert_eq!(clickable(false, Some(1)), Some(1));
        assert_eq!(clickable(false, None::<u8>), None);
    }
}
