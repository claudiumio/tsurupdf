//! Pílula de update da barra (spec §5 Barra): glifo + rótulo num botão só.
//!
//! Dois pesos de ação, que são os dois estados do app: `Role::Ghost` é o aviso
//! informativo ("tem versão nova", o clique leva para onde se atualiza) e
//! `Role::Primary` é a espera por uma ação ("reinicie para atualizar"). A
//! superfície segue a regra do resto do chrome: no escuro o `elevated` sobe do
//! fundo; no claro, onde `elevated` é o próprio `chrome`, o `accent_bg` é o que
//! dá corpo ao chip.
//!
//! O estado quente não escurece o preenchimento: escurecer derruba a tag
//! `muted` de 4,87:1 para 4,07:1. Quem responde ao ponteiro é o anel — 30% no
//! repouso, 100% no hover, 2 px no pressionado.

use std::borrow::Cow;

use iced::widget::{button, row};
use iced::{Background, Border, Color, Element, Length, Padding, Shadow};

use crate::fit::{fit_at, width_px_at, Weight};
use crate::kiri::{self, Metrics, Radius, TextKind, Tokens};
use crate::ui::{mix, State};

/// Medidas da pílula. `height` já inclui o respiro de 2 do trilho, para a
/// altura bater com a do segmentado (`Variant::Mark`) na mesma faixa.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spec {
    pub height: f32,
    pub pad: f32,
    pub gap: f32,
    pub word_gap: f32,
    pub icon: f32,
    pub text: f32,
    pub line_height: f32,
}

/// Respiro entre o item e a borda do trilho — o mesmo do segmentado.
const TRACK_AIR: f32 = 2.0;

/// Teto da tag em px, medido no Medium. Uma nightly completa
/// (`v0.9.2-nightly.20261224.187`, ~166 px) empurra a pílula para ~285 px: a
/// pílula do documento sai do eixo em 1024 e a trilha colide com ela na janela
/// mínima. Com o teto, a pílula cabe em ~163 px — a folga real do orçamento no
/// piso de 700 px, inclusive no macOS — e a tag longa entra com reticências no
/// meio, preservando início e fim.
pub const TAG_MAX: f32 = 49.0;

/// Tamanho do rótulo e vão entre glifo e texto, em px. O par 12/15 é o
/// `Callout` da escala (`TextKind::Callout`), não a entrelinha padrão do iced.
pub fn spec(metrics: Metrics) -> Spec {
    let text = kiri::text_style(TextKind::Callout, false);
    Spec {
        height: metrics.control + 2.0 * TRACK_AIR,
        pad: 10.0,
        gap: 5.0,
        word_gap: 4.0,
        icon: 12.0,
        text: text.size,
        line_height: text.line_height.0,
    }
}

/// A tag como a pílula a desenha: inteira quando cabe em [`TAG_MAX`], senão
/// elipse no meio medida pela mesma tabela de avanços do `width`. O corte pode
/// deixar um ponto colado nos dois lados da elipse (`v0.9….187`, `v0.…187`);
/// ponto junto de elipse lê como quatro pontos, então ele sai.
fn shown_tag(tag: &str, spec: Spec) -> String {
    fit_at(tag, TAG_MAX, spec.text, Weight::Medium)
        .replace("….", "…")
        .replace(".…", "…")
}

/// Largura que a barra precisa reservar para a pílula, medida pela mesma
/// tabela de avanços que o iced desenha. `tag` entra num peso menor que o
/// rótulo; sem tag, a pílula é só glifo + rótulo.
///
/// A tabela soma avanços sem kerning e o iced compõe com kerning, que só tira
/// largura: medido no desenho, a soma sai 0,75% (SemiBold) a 1,7% (Medium)
/// mais longa que o texto. Os 2% em cima disso são folga, não conserto de uma
/// soma curta — um orçamento curto empurraria a pílula do documento para fora
/// do eixo, e sobra aparece como ar, não como corte.
pub fn width(label: &str, tag: Option<&str>) -> f32 {
    let spec = spec(Metrics::current());
    let text = width_px_at(label, spec.text, Weight::SemiBold)
        + match tag {
            Some(tag) => {
                let shown = shown_tag(tag, spec);
                spec.word_gap + width_px_at(&shown, spec.text, Weight::Medium)
            }
            None => 0.0,
        };
    (2.0 * spec.pad + spec.icon + spec.gap + text) * 1.02
}

/// Pílula de update: glifo, rótulo e — quando há — a tag da versão.
pub struct Badge<'a, M> {
    tokens: Tokens,
    role: crate::ui::Role,
    icon: &'a str,
    label: Cow<'a, str>,
    tag: Option<Cow<'a, str>>,
    focus: bool,
    on_press: Option<M>,
}

pub fn pill<'a, M: Clone + 'static>(tokens: Tokens) -> Badge<'a, M> {
    Badge {
        tokens,
        role: crate::ui::Role::Ghost,
        icon: "download",
        label: Cow::Borrowed(""),
        tag: None,
        focus: false,
        on_press: None,
    }
}

impl<'a, M: Clone + 'static> Badge<'a, M> {
    pub fn role(mut self, role: crate::ui::Role) -> Self {
        self.role = role;
        self
    }

    pub fn icon(mut self, icon: &'a str) -> Self {
        self.icon = icon;
        self
    }

    pub fn label(mut self, label: impl Into<Cow<'a, str>>) -> Self {
        self.label = label.into();
        self
    }

    pub fn tag(mut self, tag: impl Into<Cow<'a, str>>) -> Self {
        self.tag = Some(tag.into());
        self
    }

    pub fn focus(mut self, focus: bool) -> Self {
        self.focus = focus;
        self
    }

    pub fn on_press(mut self, message: M) -> Self {
        self.on_press = Some(message);
        self
    }

    pub fn view(self) -> Element<'a, M> {
        self.build(None).into()
    }

    /// Força um estado (catálogo e regressão visual), com a mesma geometria e a
    /// mesma tabela de pintura do `view()`.
    pub fn preview(self, state: State) -> Element<'a, M> {
        self.build(Some(state)).into()
    }

    fn build(self, forced: Option<State>) -> button::Button<'a, M> {
        let Self {
            tokens,
            role,
            icon,
            label,
            tag,
            focus,
            on_press,
        } = self;
        let spec = spec(Metrics::current());
        let state = forced.unwrap_or(State::Rest);
        let disabled = matches!(state, State::Disabled) || (forced.is_none() && on_press.is_none());
        let ink = content(tokens, role, disabled);
        let word = row![
            kiri::ori_icon(icon, spec.icon, ink.icon),
            iced::widget::text(label)
                .size(spec.text)
                .line_height(iced::Pixels(spec.line_height))
                .font(text_weight(Weight::SemiBold))
                .color(ink.label)
        ]
        .spacing(spec.gap)
        .align_y(iced::Alignment::Center)
        .height(Length::Fill);
        // Linha interna própria: `Row` do iced tem um único `spacing`, e um
        // `word_gap` aplicado na linha inteira encolheria o vão glifo→rótulo
        // que `width` orça por `gap`. A linha externa ocupa toda a altura do
        // botão e centraliza o conteúdo: `Button` alinha o filho no topo, então
        // sem o `Fill` o texto ficaria colado na borda de cima da pílula.
        let tag = tag.map(|tag| shown_tag(&tag, spec));
        let mut content = row![word]
            .spacing(spec.word_gap)
            .align_y(iced::Alignment::Center)
            .height(Length::Fill);
        if let Some(tag) = tag {
            content = content.push(
                iced::widget::text(tag)
                    .size(spec.text)
                    .line_height(iced::Pixels(spec.line_height))
                    .font(text_weight(Weight::Medium))
                    .color(ink.tag),
            );
        }

        let style = move |_theme: &iced::Theme, status: button::Status| {
            let forced_status = match forced {
                Some(state) => state.status(),
                None => status,
            };
            paint(tokens, role, spec, focus, forced_status)
        };
        let handler = if disabled { None } else { on_press };
        button(content)
            .height(Length::Fixed(spec.height))
            .padding(Padding::from([0.0, spec.pad]))
            .style(style)
            .on_press_maybe(handler)
    }
}

fn text_weight(weight: Weight) -> iced::Font {
    let base = kiri::text_style(TextKind::Callout, weight != Weight::Regular).font();
    match weight {
        Weight::SemiBold => iced::Font {
            weight: iced::font::Weight::Semibold,
            ..base
        },
        Weight::Medium => iced::Font {
            weight: iced::font::Weight::Medium,
            ..base
        },
        Weight::Regular => base,
    }
}

struct Ink {
    icon: Color,
    label: Color,
    tag: Color,
}

fn content(tokens: Tokens, role: crate::ui::Role, disabled: bool) -> Ink {
    if disabled {
        return Ink {
            icon: tokens.faint,
            label: tokens.faint,
            tag: tokens.faint,
        };
    }
    match role {
        crate::ui::Role::Primary | crate::ui::Role::Danger => Ink {
            icon: tokens.accent_contrast,
            label: tokens.accent_contrast,
            tag: tokens.accent_contrast,
        },
        _ => Ink {
            icon: tokens.accent,
            label: tokens.ink,
            tag: tokens.muted,
        },
    }
}

/// Superfície de um estado do chip.
fn fill(tokens: Tokens, role: crate::ui::Role, focus: bool) -> Color {
    let quiet = if tokens.is_dark {
        tokens.elevated
    } else {
        tokens.accent_bg
    };
    let quiet_focus = if tokens.is_dark {
        tokens.accent_bg
    } else {
        mix(tokens.accent_bg, tokens.accent, 0.06)
    };
    match role {
        crate::ui::Role::Primary => tokens.accent,
        crate::ui::Role::Danger => tokens.danger,
        _ if focus => quiet_focus,
        _ => quiet,
    }
}

/// Cor do preenchido no hover: afasta o acento do tom do conteúdo — clareia no
/// escuro (texto quase preto) e escurece no claro (texto branco).
fn hot(tokens: Tokens, role: crate::ui::Role) -> Color {
    match role {
        crate::ui::Role::Danger => crate::ui::lift(tokens.danger, 0.08),
        _ if tokens.is_dark => crate::ui::lift(tokens.accent, 0.08),
        _ => mix(tokens.accent, Color::BLACK, 0.08),
    }
}

/// Tabela de pintura do chip. Só esta função decide superfície e anel; as
/// cores do conteúdo saem de [`content`].
pub(crate) fn paint(
    tokens: Tokens,
    role: crate::ui::Role,
    _spec: Spec,
    focus: bool,
    status: button::Status,
) -> button::Style {
    use button::Status;
    let disabled = matches!(status, Status::Disabled);
    let filled = matches!(role, crate::ui::Role::Primary | crate::ui::Role::Danger);
    let pressed = matches!(status, Status::Pressed);
    let background = if disabled {
        tokens.track
    } else if !filled && matches!(status, Status::Hovered) {
        fill(tokens, role, focus)
    } else if filled && matches!(status, Status::Hovered | Status::Pressed) {
        hot(tokens, role)
    } else {
        fill(tokens, role, focus)
    };
    let edge = if disabled {
        Color::TRANSPARENT
    } else if filled {
        if focus {
            tokens.ink
        } else if pressed {
            tokens.accent_contrast
        } else {
            Color::TRANSPARENT
        }
    } else if focus || pressed || matches!(status, Status::Hovered) {
        tokens.accent
    } else {
        Color {
            a: 0.3,
            ..tokens.accent
        }
    };
    let edge_width = if pressed || focus {
        2.0
    } else if edge.a == 0.0 {
        0.0
    } else {
        1.0
    };
    button::Style {
        background: Some(Background::Color(background)),
        text_color: tokens.ink,
        border: Border {
            color: edge,
            width: edge_width,
            radius: kiri::radius(Radius::Pill).into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Lang;
    use crate::kiri::{Platform, Theme};
    use crate::ui::Role;

    fn mac() -> Metrics {
        Metrics::for_platform(Platform::MacOs)
    }

    fn tokens(theme: Theme) -> Tokens {
        Tokens::for_theme(theme, Lang::Pt)
    }

    #[test]
    fn spec_follows_the_track_of_the_segmented_control() {
        let spec = spec(mac());
        assert_eq!(spec.height, 28.0, "item 24 do controle + 2 de trilho");
        assert_eq!(spec.pad, 10.0);
        assert_eq!(spec.gap, 5.0);
        assert_eq!(spec.word_gap, 4.0);
        assert_eq!(spec.icon, 12.0);
        assert_eq!(spec.text, 12.0);
        assert_eq!(
            spec.line_height, 15.0,
            "Callout 12/15, não a entrelinha padrão do iced"
        );
        assert_eq!(
            spec.height,
            crate::ui::segmented::spec(
                crate::ui::segmented::Variant::Mark,
                crate::ui::Size::Regular,
                mac()
            )
            .item
                + 2.0
                    * crate::ui::segmented::spec(
                        crate::ui::segmented::Variant::Mark,
                        crate::ui::Size::Regular,
                        mac()
                    )
                    .track_padding,
            "a pílula e o segmentado da faixa medem a mesma altura"
        );
    }

    #[test]
    fn width_reserves_what_the_pill_draws() {
        // Desenhado no render de 1024 com Inter real: 159 px para a nightly
        // longa (já truncada) e 171,4 px para o reinício. A reserva tem de
        // cobrir o desenho — curta corta o texto, e é o orçamento da pílula do
        // documento que paga a diferença.
        let painted = 159.0;
        let w = width("Nova versão", Some("v0.9.2-nightly.20261224.187"));
        assert!(
            (painted..=painted + 8.0).contains(&w),
            "{w} contra {painted} pintados"
        );
        let painted_restart = 171.4;
        let restart = width("Reiniciar para atualizar", None);
        assert!(
            (painted_restart..=painted_restart + 8.0).contains(&restart),
            "{restart} contra {painted_restart} pintados"
        );
        assert!(
            width("Nova versão", Some("v1")) < width("Nova versão", Some("v1.0.0")),
            "a reserva cresce com a tag"
        );
    }

    #[test]
    fn long_nightly_tag_is_truncated_in_the_middle_within_the_budget() {
        let spec = spec(mac());
        let long = "v0.9.2-nightly.20261224.187";
        let shown = shown_tag(long, spec);
        assert_eq!(
            shown, "v0…187",
            "prefixo e run preservados, sem ponto colado à elipse"
        );
        assert!(width_px_at(&shown, spec.text, Weight::Medium) <= TAG_MAX);
        assert_eq!(
            shown_tag("v0.9.1", spec),
            "v0.9.1",
            "tag curta fica inteira"
        );

        let w = width("Nova versão", Some(long));
        assert!(w <= 167.0, "a pílula longa cabe no orçamento da barra: {w}");
        assert_eq!(
            w,
            width("Nova versão", Some(shown.as_str())),
            "a reserva mede a tag que a pílula desenha, não a inteira"
        );
        for other in [
            "v0.9.2-nightly.20261224.187000000000000",
            "v0.9.10-nightly.20261224.999",
        ] {
            let w = width("Nova versão", Some(other));
            assert!(w <= 167.0, "{other}: {w}");
        }
    }

    #[test]
    fn quiet_chip_raises_from_the_bar_in_both_themes() {
        let dark = tokens(Theme::Dark);
        let style = paint(
            dark,
            Role::Ghost,
            spec(mac()),
            false,
            button::Status::Active,
        );
        assert!(
            matches!(style.background, Some(Background::Color(c)) if c == dark.elevated),
            "no escuro o chip sobe pelo `elevated`"
        );
        let light = tokens(Theme::Light);
        let style = paint(
            light,
            Role::Ghost,
            spec(mac()),
            false,
            button::Status::Active,
        );
        assert!(
            matches!(style.background, Some(Background::Color(c)) if c == light.accent_bg),
            "no claro o `elevated` é o próprio chrome: quem dá corpo é o `accent_bg`"
        );
        assert_eq!(style.border.width, 1.0);
        assert_eq!(style.border.color.a, 0.3, "anel de repouso a 30%");
        assert_eq!(
            style.border.radius,
            kiri::radius(Radius::Pill).into(),
            "a pílula do documento é `Pill`, não o raio 6 do botão"
        );
    }

    #[test]
    fn the_ring_answers_the_pointer_and_the_fill_stays() {
        let t = tokens(Theme::Dark);
        let rest = paint(t, Role::Ghost, spec(mac()), false, button::Status::Active);
        let hover = paint(t, Role::Ghost, spec(mac()), false, button::Status::Hovered);
        let pressed = paint(t, Role::Ghost, spec(mac()), false, button::Status::Pressed);
        assert_eq!(hover.background, rest.background, "o hover não escurece");
        assert_eq!(pressed.background, rest.background);
        assert_eq!(hover.border.color, t.accent, "hover acende o anel");
        assert_eq!(pressed.border.width, 2.0, "pressão engrossa o anel");
        assert_eq!(pressed.border.color, t.accent);
    }

    #[test]
    fn focus_tints_the_chip_teal() {
        let dark = tokens(Theme::Dark);
        let style = paint(dark, Role::Ghost, spec(mac()), true, button::Status::Active);
        assert!(
            matches!(style.background, Some(Background::Color(c)) if c == dark.accent_bg),
            "no foco o chip puxa o `accent_bg`"
        );
        assert_eq!(style.border.width, 2.0);
    }

    #[test]
    fn the_restart_chip_wears_the_full_accent() {
        for theme in [Theme::Dark, Theme::Light] {
            let t = tokens(theme);
            let style = paint(t, Role::Primary, spec(mac()), false, button::Status::Active);
            assert!(
                matches!(style.background, Some(Background::Color(c)) if c == t.accent),
                "{theme:?}: acento cheio"
            );
            let ink = content(t, Role::Primary, false);
            assert_eq!(ink.label, t.accent_contrast);
            assert_eq!(ink.icon, t.accent_contrast);
            let focus = paint(t, Role::Primary, spec(mac()), true, button::Status::Active);
            assert_eq!(
                focus.border.color, t.ink,
                "{theme:?}: anel de foco no preenchido"
            );
        }
    }

    #[test]
    fn the_quiet_chip_splits_label_and_tag_by_weight_not_colour_alike() {
        let t = tokens(Theme::Dark);
        let ink = content(t, Role::Ghost, false);
        assert_eq!(ink.label, t.ink);
        assert_eq!(ink.tag, t.muted);
        assert_eq!(ink.icon, t.accent);
    }

    #[test]
    fn disabled_content_recedes_to_the_faint_glyph() {
        let t = tokens(Theme::Dark);
        let ink = content(t, Role::Ghost, true);
        assert_eq!(ink.label, t.faint);
        let style = paint(t, Role::Ghost, spec(mac()), false, button::Status::Disabled);
        assert!(matches!(style.background, Some(Background::Color(c)) if c == t.track));
        assert_eq!(style.border.width, 0.0);
    }
}
