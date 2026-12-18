//! Pager do leitor (spec §5 Barra): campo de página, `/N`, rótulo opcional do
//! PDF e o par ‹ › no mesmo trilho.
//!
//! O par `X /N` lê como uma unidade tipográfica: o campo é dimensionado pelos
//! dígitos do documento e o total é texto puro colado nele, sem caixa própria.
//! O respiro interno é o padding do trilho do segmento, constante em qualquer
//! documento; a separação até as setas é quatro vezes isso, e a pílula abraça o
//! segmento com meio ícone mais o trilho.
//!
//! Alinhamento vertical: o campo e o `/N` recebem a mesma altura de caixa e o
//! mesmo padding vertical, e os dois centralizam o texto dentro dela. Alinhar
//! por linha de base não existe no iced; igualar a caixa é o que faz o
//! alinhamento sobreviver a mudança de entrelinha, de padding e de altura de
//! controle.

use iced::font::Weight;
use iced::widget::{container, text, text_input, Id, Row, Space};
use iced::{Alignment, Element, Length, Padding, Theme};

use crate::kiri::{self, Metrics, TextKind, TextStyle, Tokens};
use crate::ui::segmented::{self as seg_spec, segmented, Item, Variant};
use crate::ui::tooltip::{self, Position};
use crate::ui::Size;

/// Largura do dígito mais largo da Inter na escala do corpo (13 px):
/// 1323/2048 em ≈ 8,4 px. A Inter é proporcional, então a reserva usa o maior
/// dígito para o par não pular quando o número muda.
pub const DIGIT_W: f32 = 8.4;

/// Teto de caracteres do rótulo no campo: `xii`, `A-12` e `capa` cabem; um
/// prefixo de 200 chars não muda a faixa.
pub const LABEL_CHARS: usize = 4;

/// Folga do campo além do dígito mais largo, em px. Sem ela, em documento de
/// um dígito o caret termina colado na borda direita do campo.
pub const CARET_CLEARANCE: f32 = 1.0;

/// Medidas do pager. `height` é a do trilho do segmento que a pílula abraça,
/// para superfície e conteúdo terem a mesma altura em qualquer plataforma.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spec {
    pub height: f32,
    pub field_h_pad: f32,
    pub outer_gap: f32,
    pub pill_h_pad: f32,
    pub text: TextStyle,
}

pub fn spec(metrics: Metrics) -> Spec {
    let track = seg_spec::spec(Variant::Pill, Size::Regular, metrics);
    Spec {
        height: track.item + 2.0 * track.track_padding,
        field_h_pad: track.track_padding,
        outer_gap: 4.0 * track.track_padding,
        pill_h_pad: track.icon / 2.0 + track.track_padding,
        text: kiri::text_style(TextKind::Body, false),
    }
}

/// Largura do campo: os dígitos do total e, com rótulos no PDF, o maior rótulo
/// (até `LABEL_CHARS`) — o campo também recebe texto digitado nesse caso.
pub fn field_width(total: u32, label_chars: usize, spec: &Spec) -> f32 {
    let digits = total.to_string().len();
    let chars = label_chars.min(LABEL_CHARS).max(digits) as f32;
    DIGIT_W * chars + CARET_CLEARANCE + 2.0 * spec.field_h_pad
}

/// Respiro vertical que sobra da caixa do texto dentro da linha: o campo e o
/// `/N` recebem este mesmo valor, então os dois centralizam na mesma caixa.
fn v_pad(spec: &Spec) -> f32 {
    ((spec.height - spec.text.line_height.0) / 2.0).max(0.0)
}

/// Estilo da pílula: a mesma superfície, raio e tinta da pílula central da
/// barra — é o `kiri::pill_style`, que a de voltar já usa.
pub fn style(tokens: Tokens) -> impl Fn(&Theme) -> container::Style {
    kiri::pill_style(tokens)
}

/// Pager em construção. Sem `prev`/`next` a seta correspondente nasce
/// desabilitada — é assim que o catálogo mostra a borda do documento.
pub struct Pager<'a, M> {
    tokens: Tokens,
    value: &'a str,
    placeholder: &'a str,
    total: u32,
    id: Option<Id>,
    on_input: Option<Box<dyn Fn(String) -> M + 'a>>,
    on_submit: Option<M>,
    label: Option<&'a str>,
    label_chars: usize,
    field_tip: Option<String>,
    prev: Option<M>,
    next: Option<M>,
    prev_tip: Option<String>,
    next_tip: Option<String>,
}

pub fn pager<'a, M>(
    tokens: Tokens,
    value: &'a str,
    placeholder: &'a str,
    total: u32,
) -> Pager<'a, M> {
    Pager {
        tokens,
        value,
        placeholder,
        total: total.max(1),
        id: None,
        on_input: None,
        on_submit: None,
        label: None,
        label_chars: 0,
        field_tip: None,
        prev: None,
        next: None,
        prev_tip: None,
        next_tip: None,
    }
}

impl<'a, M: Clone + 'static> Pager<'a, M> {
    pub fn id(mut self, id: Id) -> Self {
        self.id = Some(id);
        self
    }

    pub fn on_input(mut self, on_input: impl Fn(String) -> M + 'a) -> Self {
        self.on_input = Some(Box::new(on_input));
        self
    }

    pub fn on_submit(mut self, message: M) -> Self {
        self.on_submit = Some(message);
        self
    }

    /// Rótulo do PDF ao lado da posição física: os dois visíveis, o campo
    /// continua sendo a posição em base 1 (F-NAV-02).
    pub fn label(mut self, label: Option<&'a str>) -> Self {
        self.label = label;
        self
    }

    /// Maior rótulo do documento, para o campo caber o texto digitado.
    pub fn label_chars(mut self, chars: usize) -> Self {
        self.label_chars = chars;
        self
    }

    pub fn field_tip(mut self, tip: impl Into<String>) -> Self {
        self.field_tip = Some(tip.into());
        self
    }

    pub fn prev(mut self, message: Option<M>, tip: impl Into<String>) -> Self {
        self.prev = message;
        self.prev_tip = Some(tip.into());
        self
    }

    pub fn next(mut self, message: Option<M>, tip: impl Into<String>) -> Self {
        self.next = message;
        self.next_tip = Some(tip.into());
        self
    }

    pub fn view(self) -> Element<'a, M> {
        let Self {
            tokens,
            value,
            placeholder,
            total,
            id,
            on_input,
            on_submit,
            label,
            label_chars,
            field_tip,
            prev,
            next,
            prev_tip,
            next_tip,
        } = self;
        let spec = spec(Metrics::current());
        let width = field_width(total, label_chars, &spec);
        let v_pad = v_pad(&spec);
        let line_h = Length::Fixed(spec.height);

        let mut input = text_input(placeholder, value)
            .padding(Padding {
                top: v_pad,
                right: spec.field_h_pad,
                bottom: v_pad,
                left: spec.field_h_pad,
            })
            .font(crate::font::inter(Weight::Normal))
            .size(spec.text.size)
            .line_height(spec.text.line_height)
            .align_x(Alignment::Center)
            .width(Length::Fixed(width))
            .style(kiri::bar_input_style(tokens));
        if let Some(id) = id {
            input = input.id(id);
        }
        if let Some(on_input) = on_input {
            input = input.on_input(on_input);
        }
        if let Some(on_submit) = on_submit {
            input = input.on_submit(on_submit);
        }
        let input: Element<'a, M> = match field_tip {
            Some(tip) => {
                let field: Element<'a, M> = input.into();
                tooltip::tip(tokens, field, tip, Position::Bottom)
            }
            None => input.into(),
        };

        let mut line: Row<'a, M> = Row::new().push(input).push(
            text(format!("/{total}"))
                .size(spec.text.size)
                .line_height(spec.text.line_height)
                .font(crate::font::inter(Weight::Normal))
                .color(tokens.muted)
                .height(line_h)
                .align_y(Alignment::Center),
        );
        if let Some(label) = label {
            line = line.push(
                text(label.to_string())
                    .size(spec.text.size)
                    .line_height(spec.text.line_height)
                    .font(crate::font::inter(Weight::Normal))
                    .color(tokens.muted)
                    .height(line_h)
                    .align_y(Alignment::Center),
            );
        }

        let mut left = Item::icon("chevron-left")
            .tone(crate::ui::button::Tone::Accent)
            .on_press_maybe(prev);
        if let Some(tip) = prev_tip {
            left = left.tooltip(tip);
        }
        let mut right = Item::icon("chevron-right")
            .tone(crate::ui::button::Tone::Accent)
            .on_press_maybe(next);
        if let Some(tip) = next_tip {
            right = right.tooltip(tip);
        }
        let arrows = segmented(tokens, Variant::Pill, vec![left, right]).view();

        container(
            line.push(Space::new().width(Length::Fixed(spec.outer_gap)))
                .push(arrows),
        )
        .height(Length::Fixed(spec.height))
        .padding(Padding::from([0.0, spec.pill_h_pad]))
        .style(style(tokens))
        .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kiri::Platform;

    fn mac() -> Metrics {
        Metrics::for_platform(Platform::MacOs)
    }

    /// A pílula abraça o trilho do segmento em todas as plataformas: a altura
    /// do Windows (32 de item) e a do Linux (34) não podem cair no 28 fixo do
    /// macOS, que furava a superfície em 8 px.
    #[test]
    fn the_pill_hugs_the_segment_track() {
        for platform in [Platform::MacOs, Platform::Windows, Platform::Linux] {
            let metrics = Metrics::for_platform(platform);
            let spec = spec(metrics);
            let track = seg_spec::spec(Variant::Pill, Size::Regular, metrics);
            assert_eq!(
                spec.height,
                track.item + 2.0 * track.track_padding,
                "{platform:?}"
            );
            assert_eq!(spec.field_h_pad, track.track_padding, "{platform:?}");
            assert_eq!(spec.outer_gap, 4.0 * track.track_padding, "{platform:?}");
            assert_eq!(
                spec.pill_h_pad,
                track.icon / 2.0 + track.track_padding,
                "{platform:?}"
            );
        }
    }

    /// O campo reserva só os dígitos do documento e, com rótulos, o maior
    /// rótulo até o teto — sem mínimo de dois dígitos, que fazia o número
    /// flutuar na caixa.
    #[test]
    fn the_field_widens_only_for_labeled_documents() {
        let spec = spec(mac());
        let plain = field_width(16, 0, &spec);
        assert_eq!(
            field_width(16, 16, &spec),
            field_width(16, LABEL_CHARS, &spec)
        );
        assert!(
            (field_width(16, 200, &spec) - field_width(16, LABEL_CHARS, &spec)).abs() < 0.01,
            "um prefixo de 200 chars não muda a faixa"
        );
        assert!((field_width(16, 3, &spec) - (plain + DIGIT_W)).abs() < 0.01);
        assert_eq!(
            field_width(900, 1, &spec),
            DIGIT_W * 3.0 + CARET_CLEARANCE + 2.0 * spec.field_h_pad
        );
    }

    /// O par `X /N` lê como uma unidade em qualquer documento e plataforma: o
    /// campo reserva os dígitos do total mais a folga do caret e o respiro do
    /// trilho, e a pílula abraça o segmento que ele acompanha. Sem mínimo de
    /// dois dígitos (que fazia o número flutuar) e com a separação até as setas
    /// quatro vezes o respiro interno.
    #[test]
    fn the_pair_reads_as_one_typographic_unit() {
        let track = |metrics| seg_spec::spec(Variant::Pill, Size::Regular, metrics);
        for platform in [Platform::MacOs, Platform::Windows, Platform::Linux] {
            let metrics = Metrics::for_platform(platform);
            let segment = track(metrics);
            let spec = spec(metrics);
            for pages in [1u32, 2, 9, 10, 99, 120, 900, 10_000] {
                let digits = pages.to_string().len() as f32;
                let field = field_width(pages, 0, &spec);
                let where_ = "{platform:?} {pages}p";
                assert!(
                    (field - (DIGIT_W * digits + CARET_CLEARANCE + 2.0 * segment.track_padding))
                        .abs()
                        < 0.01,
                    "{where_}: campo {field}"
                );
                assert!(
                    field >= DIGIT_W * digits + CARET_CLEARANCE,
                    "{where_}: caret sem folga em {field}"
                );
                assert_eq!(spec.field_h_pad, segment.track_padding, "{where_}");
                assert_eq!(spec.outer_gap, 4.0 * segment.track_padding, "{where_}");
                assert!(spec.outer_gap > spec.field_h_pad, "{where_}");
                assert!(
                    (spec.pill_h_pad - (segment.icon / 2.0 + segment.track_padding)).abs() < 0.01,
                    "{where_}: pílula {}",
                    spec.pill_h_pad
                );
            }
        }
    }

    /// O texto do `/N` e o do campo centralizam na mesma caixa: o respiro
    /// vertical é o que sobra da entrelinha na altura da pílula, e uma caixa
    /// de texto mais alta que a pílula não empurra o conteúdo para fora.
    #[test]
    fn the_pair_centers_in_the_same_box() {
        for platform in [Platform::MacOs, Platform::Windows, Platform::Linux] {
            let spec = spec(Metrics::for_platform(platform));
            let v_pad = v_pad(&spec);
            assert_eq!(
                spec.text.line_height.0 + 2.0 * v_pad,
                spec.height,
                "{platform:?}"
            );
        }
        let tall = Spec {
            height: 10.0,
            ..spec(Metrics::for_platform(Platform::Linux))
        };
        assert_eq!(
            v_pad(&tall),
            0.0,
            "caixa mais alta que a pílula não paddeia"
        );
    }

    #[test]
    fn the_pill_is_the_surface_of_the_bar() {
        let t = Tokens::for_theme(crate::kiri::Theme::Light, crate::i18n::Lang::Pt);
        let style = style(t)(&Theme::Light);
        assert!(
            matches!(style.background, Some(iced::Background::Color(c)) if c == t.surface),
            "a pílula é a superfície da barra"
        );
        assert_eq!(style.text_color, Some(t.ink));
        assert_eq!(style.border.width, 0.0);
        assert_eq!(
            style.border.radius,
            kiri::pill_style(t)(&Theme::Light).border.radius
        );
    }
}
