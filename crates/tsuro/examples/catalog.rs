//! Catálogo de prova do stack Kiri (CLA-67): cada componente, cada estado, nos
//! dois temas lado a lado. Roda com `cargo run -p tsuro --example catalog`.
//!
//! As duas colunas são o mesmo código com `Tokens` de temas diferentes — o
//! catálogo não sabe cor, raio nem padding de componente nenhum.

use iced::widget::{column, container, row, scrollable, text, Space};
use iced::{window, Alignment, Background, Element, Length, Padding, Task};
use tsuro::ui::tooltip::Position;

use tsuro::i18n::Lang;
use tsuro::kiri::{self, TextKind, Theme as KiriTheme, Tokens};
use tsuro::ui::card::Surface;
use tsuro::ui::{action, badge, button, card, field, menu, segmented, tooltip, Role, Size, State};

#[derive(Debug, Clone)]
enum Msg {
    Nope,
    Light(String),
    Dark(String),
}

#[derive(Default)]
struct Catalog {
    light: String,
    dark: String,
}

impl Catalog {
    fn update(&mut self, message: Msg) -> Task<Msg> {
        match message {
            Msg::Light(query) => self.light = query,
            Msg::Dark(query) => self.dark = query,
            Msg::Nope => {}
        }
        Task::none()
    }

    fn view(&self) -> Element<'_, Msg> {
        row![
            page(KiriTheme::Light, "Claro", &self.light, Msg::Light),
            page(KiriTheme::Dark, "Escuro", &self.dark, Msg::Dark),
        ]
        .height(Length::Fill)
        .into()
    }
}

fn main() -> iced::Result {
    iced::application(
        || {
            (
                Catalog::default(),
                tsuro::font::load_faces().map(|()| Msg::Nope),
            )
        },
        Catalog::update,
        Catalog::view,
    )
    .title("Kiri — catálogo de componentes")
    .default_font(tsuro::font::INTER)
    .window(window::Settings {
        size: iced::Size::new(1220.0, 900.0),
        ..window::Settings::default()
    })
    .run()
}

fn page<'a>(
    theme: KiriTheme,
    name: &'a str,
    query: &'a str,
    on_input: fn(String) -> Msg,
) -> Element<'a, Msg> {
    let t = Tokens::for_theme(theme, Lang::Pt);
    let body = column![
        header(t, name),
        buttons_section(t),
        actions_section(t),
        card_section(t),
        segmented_section(t),
        fields_section(t, query, on_input),
        pager_section(t, "3", on_input),
        menu_section(t),
        badge_section(t),
        tab_section(t),
        strip_section(t),
        tooltip_section(t),
    ]
    .spacing(14)
    .padding(18);
    container(scrollable(body))
        .width(Length::Fixed(610.0))
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(t.chrome)),
            ..container::Style::default()
        })
        .into()
}

fn header(t: Tokens, theme: &str) -> Element<'_, Msg> {
    row![
        text("Kiri")
            .size(17)
            .font(kiri::text_style(TextKind::Title2, true).font())
            .color(t.ink),
        text(format!("· {theme}"))
            .size(17)
            .font(kiri::text_style(TextKind::Title2, false).font())
            .color(t.muted),
        Space::new().width(Length::Fill),
        text("CLA-67 · catálogo de componentes")
            .size(11)
            .color(t.faint),
    ]
    .align_y(Alignment::Center)
    .into()
}

fn section<'a>(t: Tokens, title: &'a str, body: Element<'a, Msg>) -> Element<'a, Msg> {
    let style = kiri::text_style(TextKind::Section, true);
    column![
        text(title)
            .size(style.size)
            .line_height(style.line_height)
            .font(style.font())
            .color(t.faint),
        body,
    ]
    .spacing(6)
    .into()
}

fn cell<'a>(t: Tokens, label: &'a str, element: Element<'a, Msg>) -> Element<'a, Msg> {
    column![element, text(label).size(10).color(t.faint)]
        .spacing(4)
        .align_x(Alignment::Center)
        .width(Length::Fixed(66.0))
        .into()
}

/// Célula de controle largo (campo, aba): a largura é a do elemento, não a
/// coluna fixa de 66 do `cell`, senão a pílula de 180 ou de 26 sai cortada.
fn fit_cell<'a>(t: Tokens, label: &'a str, element: Element<'a, Msg>) -> Element<'a, Msg> {
    column![element, text(label).size(10).color(t.faint)]
        .spacing(4)
        .align_x(Alignment::Center)
        .into()
}

fn state_cells<'a>(
    t: Tokens,
    make: impl Fn(State) -> Element<'a, Msg>,
    selected: Element<'a, Msg>,
) -> Element<'a, Msg> {
    row![
        cell(t, "repouso", make(State::Rest)),
        cell(t, "hover", make(State::Hover)),
        cell(t, "pressionado", make(State::Pressed)),
        cell(t, "foco", make(State::Focus)),
        cell(t, "desabilitado", make(State::Disabled)),
        cell(t, "selecionado", selected),
    ]
    .spacing(8)
    .into()
}

fn buttons_section(t: Tokens) -> Element<'static, Msg> {
    let bar = state_cells(
        t,
        move |state| button::bar(t, "folder").on_press(Msg::Nope).preview(state),
        button::bar(t, "folder")
            .selected(true)
            .on_press(Msg::Nope)
            .preview(State::Rest),
    );
    let icon = state_cells(
        t,
        move |state| button::icon(t, "pages").on_press(Msg::Nope).preview(state),
        button::icon(t, "pages")
            .selected(true)
            .on_press(Msg::Nope)
            .preview(State::Rest),
    );
    let roles = row![
        cell(
            t,
            "fantasma",
            button::icon(t, "shield")
                .role(Role::Ghost)
                .on_press(Msg::Nope)
                .preview(State::Rest),
        ),
        cell(
            t,
            "secundário",
            button::icon(t, "shield")
                .role(Role::Secondary)
                .on_press(Msg::Nope)
                .preview(State::Rest),
        ),
        cell(
            t,
            "primário",
            button::icon(t, "shield")
                .role(Role::Primary)
                .on_press(Msg::Nope)
                .preview(State::Rest),
        ),
        cell(
            t,
            "destrutivo",
            button::icon(t, "shield")
                .role(Role::Danger)
                .on_press(Msg::Nope)
                .preview(State::Rest),
        ),
    ]
    .spacing(8);
    section(
        t,
        "Botões · barra 28, ícone 24, papéis",
        column![bar, icon, roles].spacing(10).into(),
    )
}

fn actions_section(t: Tokens) -> Element<'static, Msg> {
    let primary = |state| {
        action::primary(t, text("Imprimir").size(13))
            .on_press(Msg::Nope)
            .preview(state)
    };
    let ghost = |state| {
        action::ghost(t, text("Cancelar").size(13))
            .on_press(Msg::Nope)
            .preview(state)
    };
    let headline = |label| text(label).size(10).color(t.faint);
    let busy = action::primary(t, text("Enviando").size(13))
        .busy(true)
        .preview(State::Disabled);
    let regular = action::primary(t, text("Abrir PDF").size(13))
        .size(Size::Regular)
        .on_press(Msg::Nope)
        .preview(State::Rest);
    let mini = action::ghost(t, text("Recarregar").size(13))
        .size(Size::Mini)
        .on_press(Msg::Nope)
        .preview(State::Rest);
    section(
        t,
        "Ação com rótulo · 32/28/24, primário pílula",
        row![
            column![
                headline("primário"),
                primary(State::Rest),
                primary(State::Hover),
                primary(State::Focus),
                primary(State::Disabled),
            ]
            .spacing(6),
            column![
                headline("fantasma"),
                ghost(State::Rest),
                ghost(State::Hover),
                ghost(State::Focus),
                ghost(State::Disabled),
            ]
            .spacing(6),
            column![headline("em curso · 28 · 24"), busy, regular, mini,].spacing(6),
            column![
                headline("rótulo que quebra"),
                action::ghost(
                    t,
                    text("/Users/ana/Documents/relatorio-anual-2026.pdf — página 12").size(12)
                )
                .width(Length::Fixed(240.0))
                .wrap(true)
                .on_press(Msg::Nope)
                .preview(State::Rest),
            ]
            .spacing(6),
        ]
        .spacing(10)
        .into(),
    )
}

fn card_section(t: Tokens) -> Element<'static, Msg> {
    let sample = |surface: Surface, label: &'static str| {
        container(text(label).size(13).color(t.ink))
            .width(Length::Fixed(180.0))
            .padding(Padding::from([14.0, 16.0]))
            .style(card::style(t, surface))
    };
    section(
        t,
        "Cartão elevado · raio 12 (menu) / 20 (popover) / 26 (folha)",
        row![
            column![
                text("menu").size(10).color(t.faint),
                sample(Surface::Menu, "⋯ Salvar cópia"),
            ]
            .spacing(6),
            column![
                text("popover").size(10).color(t.faint),
                sample(Surface::Popover, "Ir para a página"),
            ]
            .spacing(6),
            column![
                text("folha").size(10).color(t.faint),
                sample(Surface::Sheet, "Imprimir documento"),
            ]
            .spacing(6),
        ]
        .spacing(10)
        .into(),
    )
}

fn segmented_section(t: Tokens) -> Element<'static, Msg> {
    let track = container(
        segmented::segmented(
            t,
            segmented::Variant::Track,
            vec![
                segmented::Item::text("Páginas")
                    .selected(true)
                    .on_press(Msg::Nope),
                segmented::Item::text("Sumário").on_press(Msg::Nope),
                segmented::Item::text("Marcações").on_press(Msg::Nope),
            ],
        )
        .separators(true)
        .width(segmented::Width::Fill)
        .view(),
    )
    .width(Length::Fixed(248.0));
    // O seletor de tema do menu: três ícones sem rótulo, a palavra no tooltip.
    let theme = container(
        segmented::segmented(
            t,
            segmented::Variant::Track,
            vec![
                segmented::Item::icon("system")
                    .selected(true)
                    .tooltip("Sistema")
                    .on_press(Msg::Nope),
                segmented::Item::icon("sun")
                    .tooltip("Claro")
                    .on_press(Msg::Nope),
                segmented::Item::icon("moon")
                    .tooltip("Escuro")
                    .on_press(Msg::Nope),
            ],
        )
        .width(segmented::Width::Fill)
        .view(),
    )
    .width(Length::Fixed(248.0));
    let sheet = segmented::segmented(
        t,
        segmented::Variant::Sheet,
        vec![
            segmented::Item::text("Escuro")
                .selected(true)
                .on_press(Msg::Nope),
            segmented::Item::text("Claro").on_press(Msg::Nope),
        ],
    )
    .view();
    let pill = segmented::segmented(
        t,
        segmented::Variant::Pill,
        vec![
            segmented::Item::icon("minus")
                .tooltip("Diminuir zoom")
                .on_press(Msg::Nope),
            segmented::Item::icon("fit-width")
                .tooltip("Ajustar à largura")
                .on_press(Msg::Nope),
            segmented::Item::icon("plus")
                .selected(true)
                .tooltip("Aumentar zoom")
                .on_press(Msg::Nope),
        ],
    )
    .view();
    let states = segmented::segmented(
        t,
        segmented::Variant::Track,
        vec![
            segmented::Item::text("repouso").on_press(Msg::Nope),
            segmented::Item::text("hover").preview(State::Hover),
            segmented::Item::text("pressão").preview(State::Pressed),
            segmented::Item::text("foco").preview(State::Focus),
            segmented::Item::text("desab.").preview(State::Disabled),
            segmented::Item::text("seleção")
                .selected(true)
                .on_press(Msg::Nope),
        ],
    )
    .view();
    section(
        t,
        "Segmentado · painel, tema, folha, barra",
        column![
            track,
            theme,
            row![sheet, Space::new().width(Length::Fixed(12.0)), pill].align_y(Alignment::Center),
            states
        ]
        .spacing(8)
        .into(),
    )
}

fn fields_section<'a>(t: Tokens, query: &'a str, on_input: fn(String) -> Msg) -> Element<'a, Msg> {
    let width = Length::Fixed(220.0);
    let rest = field::search_field(t, query, "Buscar no documento...")
        .on_input(on_input)
        .width(width)
        .view();
    let focus = field::search_field(t, "", "Buscar no documento...")
        .width(width)
        .preview(State::Focus);
    let disabled = field::search_field(t, "", "Buscar no documento...")
        .width(width)
        .preview(State::Disabled);
    let clear = button::icon(t, "x")
        .size(Size::Mini)
        .on_press(Msg::Nope)
        .view();
    let with_trailing = field::search_field(t, query, "Buscar no documento...")
        .on_input(on_input)
        .width(Length::Fixed(180.0))
        .trailing(clear)
        .view();
    let chrome = field::search_field(t, query, "Buscar no documento...")
        .on_input(on_input)
        .width(Length::Fixed(180.0))
        .tone(button::Tone::Accent)
        .tip("Buscar no documento (Cmd+F)")
        .trailing(
            button::icon(t, "x")
                .size(Size::Mini)
                .on_press(Msg::Nope)
                .view(),
        )
        .view();
    section(
        t,
        "Campo de busca · 24, pílula",
        column![
            row![rest, fit_cell(t, "do chrome · glifo acento + dica", chrome)]
                .spacing(12)
                .align_y(Alignment::Center),
            row![fit_cell(t, "com limpar", with_trailing)]
                .spacing(12)
                .align_y(Alignment::Center),
            row![
                fit_cell(t, "foco", focus),
                fit_cell(t, "desabilitado", disabled)
            ]
            .spacing(12),
        ]
        .spacing(10)
        .into(),
    )
}

fn pager_section<'a>(t: Tokens, value: &'a str, on_input: fn(String) -> Msg) -> Element<'a, Msg> {
    let pager = |value: &'a str, total: u32, label: Option<&'a str>, chars: usize| {
        tsuro::ui::pager::pager(t, value, "Página", total)
            .on_input(on_input)
            .on_submit(Msg::Nope)
            .label(label)
            .label_chars(chars)
            .field_tip("Ir para a página")
            .prev(Some(Msg::Nope), "Página anterior")
            .next(Some(Msg::Nope), "Próxima página")
            .view()
    };
    let plain = pager(value, 8, None, 0);
    let labeled = pager("xii", 16, Some("xii"), 3);
    // Nas bordas do documento a seta correspondente nasce desabilitada: é o
    // único estado do pager que não se lê com o ponteiro.
    let first = tsuro::ui::pager::pager(t, "1", "Página", 16)
        .on_input(on_input)
        .label(Some("capa"))
        .label_chars(4)
        .prev(None, "Página anterior")
        .next(Some(Msg::Nope), "Próxima página")
        .view();
    let last = tsuro::ui::pager::pager(t, "16", "Página", 16)
        .on_input(on_input)
        .label(Some("xii"))
        .label_chars(4)
        .prev(Some(Msg::Nope), "Página anterior")
        .next(None, "Próxima página")
        .view();
    section(
        t,
        "Pager · trilho do segmento, campo por dígito",
        column![
            fit_cell(t, "sem rótulo · 1 dígito", plain),
            fit_cell(t, "com rótulo · `/PageLabels`", labeled),
            row![
                fit_cell(t, "primeira página · seta esquerda off", first),
                fit_cell(t, "última página · seta direita off", last)
            ]
            .spacing(12),
        ]
        .spacing(10)
        .into(),
    )
}

fn menu_section(t: Tokens) -> Element<'static, Msg> {
    let card = container(
        column![
            menu::row(t, "Salvar cópia")
                .icon("save")
                .hint("Ctrl+S")
                .on_press(Msg::Nope)
                .view(),
            menu::row(t, "Imprimir")
                .icon("print")
                .hint("Ctrl+P")
                .on_press(Msg::Nope)
                .preview(State::Hover),
            menu::row(t, "Aparência")
                .icon("settings")
                .selected(true)
                .on_press(Msg::Nope)
                .view(),
            menu::row(t, "Foco no teclado")
                .icon("keyboard")
                .hint("Enter")
                .on_press(Msg::Nope)
                .preview(State::Focus),
            menu::row(t, "Somente leitura").icon("shield").view(),
            menu::row(t, "Recente.pdf")
                .hint("ontem")
                .on_press(Msg::Nope)
                .view(),
        ]
        .spacing(2),
    )
    .width(Length::Fixed(260.0))
    .padding(Padding::from([6.0, 6.0]))
    .style(card::style(t, card::Surface::Menu));
    section(
        t,
        "Linha de menu · 24, raio 8",
        column![
            card,
            text("hover · selecionado · foco · desabilitado · recente (recuado)")
                .size(10)
                .color(t.faint)
        ]
        .spacing(6)
        .into(),
    )
}

fn badge_section(t: Tokens) -> Element<'static, Msg> {
    let quiet = |state| {
        badge::pill(t)
            .icon("download")
            .label("Nova versão")
            .tag("v0.9.2-nightly.20261217.43")
            .on_press(Msg::Nope)
            .preview(state)
    };
    let filled = |state| {
        badge::pill(t)
            .role(Role::Primary)
            .icon("refresh")
            .label("Reiniciar para atualizar")
            .on_press(Msg::Nope)
            .preview(state)
    };
    let states = row![
        column![
            text("oferta").size(10).color(t.faint),
            quiet(State::Rest),
            quiet(State::Hover),
            quiet(State::Pressed),
            quiet(State::Focus),
        ]
        .spacing(6),
        column![
            text("reinício").size(10).color(t.faint),
            filled(State::Rest),
            filled(State::Hover),
            filled(State::Pressed),
            filled(State::Focus),
        ]
        .spacing(6),
    ]
    .spacing(10);
    section(t, "Pílula de update · controle + 4, raio 99", states.into())
}

fn tab_section(t: Tokens) -> Element<'static, Msg> {
    let close = |ink| {
        iced::widget::button(text("×").size(13).line_height(16.0).color(ink))
            .padding(Padding::from([4, 6]))
            .style(kiri::ibtn_style(t, false))
            .on_press(Msg::Nope)
    };
    let dot = container(Space::new().width(Length::Fixed(6.0)))
        .width(Length::Fixed(6.0))
        .height(Length::Fixed(6.0))
        .style(kiri::bar_dot_style(t));
    let name = |ink| text("guia-folio.pdf").size(13).line_height(16.0).color(ink);
    let bar = tsuro::ui::tab::tab(
        t,
        row![dot, name(t.ink), close(t.muted)]
            .spacing(6)
            .align_y(Alignment::Center),
    )
    .placement(tsuro::ui::tab::Placement::Bar)
    .preview(tsuro::ui::tab::Surface::Active)
    .view();
    let active = tsuro::ui::tab::tab(t, row![name(t.ink), close(t.muted)].spacing(6))
        .preview(tsuro::ui::tab::Surface::Active)
        .view();
    let rest = tsuro::ui::tab::tab(t, row![name(t.muted), close(t.faint)].spacing(6))
        .preview(tsuro::ui::tab::Surface::Rest)
        .view();
    section(
        t,
        "Aba · 26, raio 9",
        column![
            fit_cell(t, "barra (inset 9)", bar),
            row![
                fit_cell(t, "faixa · ativa", active),
                fit_cell(t, "faixa · repouso", rest)
            ]
            .spacing(12),
        ]
        .spacing(10)
        .into(),
    )
}

fn strip_section(t: Tokens) -> Element<'static, Msg> {
    let close = |ink| {
        iced::widget::button(text("×").size(13).line_height(16.0).color(ink))
            .padding(Padding::from([4, 6]))
            .style(kiri::ibtn_style(t, false))
            .on_press(Msg::Nope)
    };
    let pill = |name: &'static str, surface: tsuro::ui::tab::Surface| {
        let close_ink = if surface == tsuro::ui::tab::Surface::Active {
            t.muted
        } else {
            t.faint
        };
        // O nome vem de `ui::tab::label_button`, o mesmo botão do app: fonte,
        // corte e padding do rótulo não são recriados aqui.
        tsuro::ui::tab::tab(
            t,
            row![
                tsuro::ui::tab::label_button(t, name, surface, Msg::Nope),
                close(close_ink)
            ]
            .align_y(Alignment::Center),
        )
        .preview(surface)
        .view()
    };
    // Larguras de exemplo: aqui a bancada só mostra o desenho, e a medida real
    // de cada pílula vem de `view::tab_width` no app.
    let width = 170.0;
    let strip = tsuro::ui::tab_strip::strip(t)
        .push(
            pill("guia-folio.pdf", tsuro::ui::tab::Surface::Active),
            width,
        )
        .push(
            pill("sumario-folio.pdf", tsuro::ui::tab::Surface::Rest),
            width,
        )
        .push(
            pill("contrato-assinado.pdf", tsuro::ui::tab::Surface::Rest),
            width,
        )
        .view(600.0, 0.0);
    // A faixa que não cabe, no mesmo estado que o app abre: rolagem em zero e a
    // ativa no fim. É onde o corte e o véu da ponta direita aparecem.
    const NAMES: [&str; 7] = [
        "guia-folio.pdf",
        "sumario-folio.pdf",
        "contrato-assinado.pdf",
        "guia-2.pdf",
        "sumario-2.pdf",
        "contrato-2.pdf",
        "guia-3.pdf",
    ];
    let mut many = tsuro::ui::tab_strip::strip(t);
    for i in 0..14 {
        let active = i == 13;
        let name: &'static str = NAMES[i % NAMES.len()];
        let surface = if active {
            tsuro::ui::tab::Surface::Active
        } else {
            tsuro::ui::tab::Surface::Rest
        };
        many = many.push(pill(name, surface), width);
    }
    let many = many.view(600.0, 0.0);
    section(
        t,
        "Faixa de abas · pílula 26 + 4 de respiro, gap 4",
        column![
            fit_cell(t, "três abas · a ativa em 600", strip),
            fit_cell(t, "quatorze abas · véu na ponta", many)
        ]
        .spacing(10)
        .into(),
    )
}

fn tooltip_section(t: Tokens) -> Element<'static, Msg> {
    let bubble: Element<'static, Msg> = tooltip::bubble(t, "Abrir PDF (Ctrl+O)").into();
    let tip = tooltip::tip(
        t,
        button::bar(t, "folder").on_press(Msg::Nope).view(),
        "Abrir PDF (Ctrl+O)",
        Position::Bottom,
    );
    let caption: Element<'static, Msg> = text("passe o ponteiro no botão")
        .size(10)
        .color(t.faint)
        .into();
    section(
        t,
        "Tooltip · 19, 11/13 w500",
        row![bubble, tip, caption]
            .spacing(16)
            .align_y(Alignment::Center)
            .into(),
    )
}
