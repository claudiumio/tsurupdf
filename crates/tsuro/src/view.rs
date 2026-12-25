use iced::advanced::widget::operation::{Focusable, Operation};
use iced::advanced::widget::{operate, Id as WidgetId};
use iced::font;
use iced::widget::canvas::{Action as CanvasAction, Event as CanvasEvent};
use iced::widget::canvas::{Frame, Geometry, LineDash, Path, Program, Stroke, Style};
use iced::widget::{
    button, column, container, image, mouse_area, pick_list, row, scrollable, stack, text,
    text_editor, text_input, Canvas, Space,
};
use iced::{mouse, Alignment, Background, Border, Color, Element, Length, Padding, Point, Task};
use iced::{Rectangle, Size};
use tsuro_sign::{SignatureInfo, SignatureStatus};

use crate::browse::{EmptyState, FsEntry, Thumb};
use crate::i18n::Lang;
use crate::kiri::{self, CheckSeverity, Theme, Tokens};
use crate::page::{MediaBox, PageNo, Scale, Viewport};
use crate::prefs::{Channel, ThemePref};
use crate::print::{PrintMarks, PrintOrientation, MAX_COPIES};
use crate::search::Search;
use crate::session::CachedSurface;
#[cfg(target_os = "macos")]
use crate::session::PermissionsState;
use crate::session::{
    display_pt, display_rect, is_step_back, marker_side, page_pt_at, resolve_theme, AnnotColor,
    AnnotKind, AnnotScope, AnnotationRow, BookmarkNoteDraft, MenuCommand, MenuEntry, Message,
    NavCmd, NoteDraft, OpenSource, PaletteItem, PaletteState, PanelKey, PanelTab, PrintDialog,
    RangeMode, Ready, RecoveryState, Session, SettingsPanel, SettingsSection, SignaturePresence,
    Signatures, StepBackAsk, Tabs, Tool, UpdateState, ViewMode, Zoom, ZoomFactor, ANNOT_ROW,
    DOC_PAD_BOTTOM, DOC_PAD_TOP, DOC_PAD_X, PAGES_PANEL_W, SIG_PANEL_W, THUMB_ROW,
};
use crate::ui::button::Tone;
use crate::ui::segmented::{
    self as segmented, segmented, track as seg_track, Item as SegmentItem, Variant as SegVariant,
    Width as SegWidth,
};
use crate::ui::tooltip::{tip, Position};

/// Altura da faixa de ferramentas (spec §5). No macOS é a barra unificada,
/// `kiri::Metrics::bar_height` (botão + respiro em cima e embaixo); nas outras
/// plataformas a barra nativa do sistema fica acima e a faixa é o botão mais 16.
pub fn bar_height() -> f32 {
    kiri::Metrics::current().bar_height()
}

/// Respiro da moldura acima da barra: zero na barra unificada, onde a faixa
/// encosta na borda da janela para os controles ficarem na linha dos semáforos.
fn frame_top() -> f32 {
    if kiri::Metrics::current().unified_title() {
        0.0
    } else {
        4.0
    }
}

/// Largura mínima da janela, em pontos lógicos: abaixo dela a barra única
/// (documento, busca e ⋯) começa a cortar o ⋯ e a faixa de comandos fica sem
/// folga para a seleção viva. A mesma nas três plataformas: a régua é o
/// chrome, não o sistema.
pub const MIN_WINDOW_WIDTH: f32 = 700.0;

/// Abaixo desta largura o segmento de anotar sai da faixa de comandos: com
/// seleção viva ele é o maior bloco e a faixa passaria dos 700. A
/// mini-toolbar flutuante da seleção continua anotando, então a função não
/// se perde — só deixa de morar na faixa. O grupo de ferramenta (issue #274)
/// mora no mesmo bloco e escoa no mesmo breakpoint: um escoamento só, sem
/// terceira regra; o HUD e a barra de estado seguem dizendo o modo ativo
/// nas janelas estreitas.
const ANNOT_ROW_MIN_WIDTH: f32 = 880.0;

fn annot_row_visible(width: f32) -> bool {
    width >= ANNOT_ROW_MIN_WIDTH
}

/// Abaixo desta largura a pílula transitória Voltar não entra na faixa. O
/// orçamento é o bloco esquerdo com anotar (~872 px, a dobra de 880) mais a
/// pílula no pior caso: o rótulo mais largo entre os dois idiomas
/// (`Back to p. 999` / `Voltar p. 9999`, Inter Medium 13 px, ~95-100 px) +
/// ícone 14 + vão 4 + padding 20 ≈ 136 px, o que pede ~1008 px. O limiar é a
/// largura em que a janela abre (`1024×768`), com folga de 16 px; entre 1000 e
/// 1023 a pílula ficaria 8 px larga demais, então ela espera. Números de
/// métrica do rótulo, não de uma captura.
const BACK_HINT_MIN_WIDTH: f32 = 1024.0;

fn back_hint_visible(width: f32) -> bool {
    width >= BACK_HINT_MIN_WIDTH
}

/// Largura que o grupo de ferramenta (issue #274) ocupa na faixa, em px
/// lógicos, medida da plataforma corrente. A geometria sai do `Spec` do
/// segmentado, a mesma fonte que o `view()` pinta, então a conta não pode
/// divergir do desenho: cada segmento-ícone é `item` de largura (o
/// `Padding` de `centered(item, icon)` dentro do botão) mais o padding do
/// trilho dos dois lados. É a conta que o teste da dobra lê — não um
/// literal copiado do layout. Só o teste de dobra lê esta conta.
#[cfg(test)]
pub(crate) fn tool_group_width(metrics: kiri::Metrics) -> f32 {
    let spec = segmented::spec(SegVariant::Pill, crate::ui::Size::Regular, metrics);
    2.0 * spec.item + 2.0 * spec.track_padding
}

/// Grupo de ferramenta da faixa (issue #274): selecionar ou marcar direto,
/// dois segmentos-ícone com o ativo desenhado pelo `Pill` (fundo
/// `accent_bg`, glifo em `accent` — o mesmo desenho do pager/zoom, sem cor
/// nova e sem depender só de matiz: a forma é o par de glifos e a pílula
/// sob um deles). `text-select` é o mais literal do catálogo para "o mouse
/// seleciona"; `highlighter` já é o glifo do verbo Destacar. Sem rótulo de
/// texto: o rótulo mora no tooltip, como o resto da faixa.
fn tool_segment(ready: &Ready, t: Tokens) -> Element<'_, Message> {
    let mark = ready.tool.mark_kind();
    segmented(
        t,
        SegVariant::Pill,
        vec![
            SegmentItem::icon("text-select")
                .selected(mark.is_none())
                .tooltip(t.lang.pick("Selecionar (T)", "Select (T)"))
                .on_press(Message::SetTool(Tool::Select)),
            SegmentItem::icon("highlighter")
                .selected(mark.is_some())
                .tooltip(t.lang.pick("Marcador (T)", "Marker (T)"))
                .on_press(Message::SetTool(Tool::Mark {
                    kind: mark.unwrap_or(AnnotKind::Highlight),
                })),
        ],
    )
    .view()
}

/// As linhas do chrome que dependem do estado, não da plataforma. `above` fica
/// entre a barra e o painel (comando e progresso); `below` fica sob o painel
/// (barra de estado). Separadas porque o painel começa depois de `above` e a
/// janela desconta `above + below`: uma conta para cada pergunta.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct ChromeRows {
    pub above: f32,
    pub below: f32,
}

impl ChromeRows {
    /// O que a janela tem e não é painel.
    pub fn height(self) -> f32 {
        self.above + self.below
    }
}

/// Onde o painel do documento começa: barra, linhas acima dele e o respiro
/// antes do painel. Uma conta só, para o painel, o menu ⋯ e o viewport não
/// divergirem.
///
/// `reader` é "documento na frente sem o Início por cima": é o que liga as
/// linhas do leitor, não só o progresso.
fn panel_top(reader: bool) -> f32 {
    frame_top() + bar_height() + chrome_rows(reader).above + kiri::CHROME_GAP
}

/// As linhas do chrome que dependem do estado: as do leitor (comando e estado,
/// só com documento na frente) e o progresso. Quem guarda a altura do painel
/// ajusta por esta diferença quando elas entram ou saem sem resize.
///
/// Esta é a única aritmética das alturas de chrome variáveis: `panel_top` e
/// `chrome_height` saem daqui, e ninguém soma uma linha à mão. A faixa de abas
/// mora na barra do topo, então não entra na conta.
pub(crate) fn chrome_rows(reader: bool) -> ChromeRows {
    if !reader {
        return ChromeRows {
            above: 0.0,
            below: 0.0,
        };
    }
    ChromeRows {
        above: command_row_height() + kiri::PROGRESS_HEIGHT,
        below: kiri::STATUS_HEIGHT,
    }
}

/// Altura da faixa de comandos do leitor (pager, zoom, marcar, imprimir).
pub fn command_row_height() -> f32 {
    kiri::Metrics::current().command_row_height()
}

/// Respiro no topo do modo foco (issue #153): no macOS o conteúdo corre sob a
/// barra de título, então a faixa dos semáforos fica livre — é ela que arrasta
/// a janela. Nas outras plataformas a barra nativa já está acima do nosso
/// conteúdo e o painel começa na primeira linha da janela.
pub(crate) fn focus_top_inset() -> f32 {
    let metrics = kiri::Metrics::current();
    if metrics.unified_title() {
        metrics.bar_air_top() + metrics.button
    } else {
        0.0
    }
}

/// Linhas que o modo foco ainda desenha. A barra de estado só fica quando
/// carrega um aviso de assinatura: falha ou atenção não são adorno que pode
/// sumir com o resto do chrome.
pub(crate) fn focus_rows(ready: &Ready) -> ChromeRows {
    ChromeRows {
        above: focus_top_inset(),
        below: if focus_status(ready) {
            kiri::STATUS_HEIGHT
        } else {
            0.0
        },
    }
}

/// A barra de estado do modo foco carrega aviso que não pode desaparecer? Vale
/// para qualquer severidade que o selo pinte fora do verde — assinatura
/// alterada (`Failure`), atenção, parse ilegível e falha de detecção
/// (`Unavailable`). É a mesma régua do selo, que já usa a pior verificação; sem
/// assinatura confirmada nem falha de detecção não há aviso.
pub(crate) fn focus_status(ready: &Ready) -> bool {
    match &ready.signatures {
        Signatures::Unreadable { .. } => true,
        Signatures::Pending(SignaturePresence::Unavailable) => true,
        Signatures::Read(analysis) => analysis
            .signatures
            .iter()
            .flat_map(|sig| sig_rows(sig, ready.lang))
            .any(|row| row.severity != CheckSeverity::Passed),
        Signatures::Pending(_) | Signatures::Verifying(_) => false,
    }
}

/// Altura do chrome de uma janela com documento na frente, no estado atual das
/// abas: barra, linhas, respiro e moldura. Fonte única de `chrome_height` e do
/// delta que o painel leva quando o chrome muda sem resize.
pub(crate) fn tabs_chrome_height(tabs: &Tabs) -> f32 {
    if tabs.focus_hides_chrome() {
        return frame_top() + focus_rows(tabs.active()).height() + ROOT_PAD;
    }
    let reader = tabs.home().is_none();
    panel_top(reader) + chrome_rows(reader).below + ROOT_PAD
}

/// Altura do chrome de uma janela com documento na frente e no modo foco
/// pedido: o mesmo número que `chrome_height` devolve depois da troca. O modo
/// foco tira a barra e o respiro junto com as linhas, então quem alterna
/// precisa do total, não só de `chrome_rows`.
pub(crate) fn reader_chrome_height(ready: &Ready, focus: bool) -> f32 {
    if focus {
        return frame_top() + focus_rows(ready).height() + ROOT_PAD;
    }
    panel_top(true) + chrome_rows(true).below + ROOT_PAD
}

/// Altura do chrome, para o estado atual da sessão: as linhas acima do painel,
/// as de baixo e o respiro de 4 da moldura. É o que a janela tem que não é
/// painel.
pub fn chrome_height(session: &Session) -> f32 {
    if let Session::Ready(tabs) = session {
        return tabs_chrome_height(tabs);
    }
    // Carregando ou com erro não há linha de leitor: só a barra e a moldura.
    panel_top(false) + ROOT_PAD
}

/// Altura da faixa de abas (issue #40), reservada só com 2+ documentos.
pub fn tab_strip_height() -> f32 {
    crate::ui::tab_strip::spec(kiri::Metrics::current()).height
}

/// Papel do post-it (issue #30): amarelo fixo, como o marcador nota do
/// canvas — papel não segue o tema e a tinta escura lê nos dois.
const STICKY: Color = Color::from_rgb(0.99, 0.80, 0.20);
/// Tinta sobre o papel (marcador, rótulo, texto e botões do post-it).
const STICKY_INK: Color = Color::from_rgb(0.42, 0.30, 0.02);
/// Borda do papel (um tom abaixo do fundo).
const STICKY_LINE: Color = Color::from_rgb(0.80, 0.62, 0.10);
/// Post-it: largura, altura do cartão (posição presa por ela) e altura do
/// campo de texto. A altura do cartão é a do conteúdo montado abaixo
/// (rótulo + editor + rodapé + paddings), só para prender a posição.
const POSTIT_W: f32 = 320.0;
const POSTIT_H: f32 = 210.0;
const POSTIT_EDITOR_H: f32 = 112.0;

pub fn pages_scroll_id() -> iced::widget::Id {
    iced::widget::Id::new("tsuro-pages")
}

pub fn annotations_scroll_id() -> iced::widget::Id {
    iced::widget::Id::new("tsuro-annotations")
}

pub fn doc_scroll_id() -> iced::widget::Id {
    iced::widget::Id::new("tsuro-doc")
}

/// Campo de busca da toolbar (Ctrl+F foca aqui).
pub fn search_input_id() -> iced::widget::Id {
    iced::widget::Id::new("tsuro-search")
}

pub fn page_input_id() -> iced::widget::Id {
    iced::widget::Id::new("tsuro-page")
}

pub fn palette_input_id() -> iced::widget::Id {
    iced::widget::Id::new("tsuro-palette")
}

pub fn palette_scroll_id() -> iced::widget::Id {
    iced::widget::Id::new("tsuro-palette-list")
}

/// Campo da nota do marcador (#221): o editor abre com o foco nele.
pub fn bookmark_note_input_id() -> iced::widget::Id {
    iced::widget::Id::new("tsuro-bookmark-note")
}

/// Altura máxima da lista da paleta (~10 linhas); além disso, scroll.
const PALETTE_LIST_MAX_H: f32 = 420.0;

pub fn chrome(session: &Session, theme: Theme, lang: Lang) -> Element<'_, Message> {
    let t = Tokens::for_theme(theme, lang);
    let body: Element<'_, Message> = match session {
        Session::Empty(empty) => empty_browser(empty, false, t),
        Session::Loading { source, phase, .. } => opening(source, *phase, t),
        Session::Failed {
            source,
            message,
            warning,
            ..
        } => failed(source, message, warning.as_deref(), t),
        Session::Ready(ready) => ready_body(ready, t),
    };

    // Modo foco (issue #153): com documento na frente o chrome persistente sai
    // da coluna e volta por cima da página, numa camada própria — revelá-lo não
    // recolhe o painel, então a leitura não anda sob o ponteiro.
    let focus = matches!(session, Session::Ready(tabs) if tabs.focus_hides_chrome());
    // Barra + faixa de comandos + progresso + respiro antes do painel: a altura
    // que a janela tem e não é painel sai de `chrome_height(session)`, aqui
    // ninguém soma à mão.
    let mut col = column![];
    if focus {
        // Respiro dos semáforos nativos: a página começa abaixo deles e a
        // faixa continua arrastando a janela no macOS.
        col = col.push(drag_band_of(focus_top_inset()));
    } else {
        col = col.push(topbar(session, t));
    }
    if let Session::Ready(tabs) = session {
        // Faixa de comandos e progresso são do documento: somem com o Início
        // na tela, junto com a barra de estado do rodapé.
        if !focus && tabs.home().is_none() {
            col = col.push(command_row(tabs, t));
            col = col.push(progress(tabs, t));
        }
    }
    // Respiro entre o chrome e o painel: a página não encosta no progresso.
    if !focus {
        col = col.push(Space::new().height(Length::Fixed(kiri::CHROME_GAP)));
    }
    col = col.push(body);
    // Barra de estado sob o painel: página, folha, assinatura e seleção. No
    // modo foco ela só fica quando carrega aviso crítico.
    if let Session::Ready(tabs) = session {
        if (!focus && tabs.home().is_none()) || (focus && focus_status(tabs.active())) {
            col = col.push(status_bar(tabs, t));
        }
    }
    let main: Element<'_, Message> = container(
        col.spacing(0)
            .padding(Padding {
                top: frame_top(),
                right: ROOT_PAD,
                bottom: ROOT_PAD,
                left: ROOT_PAD,
            })
            .width(Length::Fill)
            .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .style(move |_| container::Style {
        background: Some(Background::Color(t.bg)),
        text_color: Some(t.ink),
        ..container::Style::default()
    })
    .into();
    let empty = || -> Element<'_, Message> {
        Space::new()
            .width(Length::Shrink)
            .height(Length::Shrink)
            .into()
    };
    // A vista de Configurações cobre o painel e deixa a barra no lugar: ela
    // começa onde o painel começa, então o chrome acima dela não remonta.
    let settings_top = match session {
        // No modo foco a vista começa onde o painel começa: no respiro dos
        // semáforos, não abaixo de um chrome que não está na tela.
        Session::Ready(tabs) if tabs.focus_hides_chrome() => frame_top() + focus_top_inset(),
        Session::Ready(tabs) => panel_top(tabs.home().is_none()),
        _ => panel_top(false),
    };
    // Tela vazia: `stack![janela, camada]` sempre, pelo mesmo motivo abaixo
    // (abrir a paleta não pode zerar a rolagem da grade).
    if let Session::Empty(home) = session {
        let overlay = match home.palette.as_ref() {
            Some(palette) => palette_layer(palette, t),
            None if home.about_open => about_layer(t),
            None if session.settings().open => {
                settings_layer(session.settings(), None, None, settings_top, t)
            }
            None => empty(),
        };
        return stack![main, overlay].into();
    }
    let Session::Ready(tabs) = session else {
        return main;
    };
    // Com documento aberto a raiz é sempre `stack![janela, HUD, camada]`: o
    // que não está na tela vira um espaço vazio, sem sair da árvore. Trocar
    // a forma da raiz recriava o estado de todos os widgets — a rolagem do
    // contínuo voltava ao topo ao abrir um menu ou selecionar texto, e o
    // campo de busca perdia o foco a cada tique do HUD.
    // HUD flutuante (Stitch): pílula bottom-center sobre o canvas, sob os
    // modais — que escurecem por cima e capturam tudo. Some com o mouse
    // parado (ver `HudState`).
    let hud_layer = if tabs.home().is_none() && tabs.hud.visible() {
        hud(tabs, t)
    } else {
        empty()
    };
    // Com o Início por cima, a paleta na tela é a dele.
    let palette = match tabs.home() {
        Some(home) => home.palette.as_ref(),
        None => tabs.palette(),
    };
    let overlay = if tabs.close_prompt() {
        // Fechar com marcações sujas fica por cima dos outros modais.
        close_prompt_layer(t)
    } else if tabs.home().is_none() && tabs.recovery_prompt() {
        // Cartão de recuperação (#128): aparece na abertura, antes da paleta.
        recovery_layer(tabs.active(), t)
    } else if tabs.home().is_none() && tabs.position_offer.is_some() {
        // Retomada por conteúdo (#140): o arquivo abriu, a posição espera escolha.
        position_layer(tabs.active(), t)
    } else if let Some(palette) = palette {
        palette_layer(palette, t)
    } else if let Some(dialog) = tabs.print_dialog.as_ref() {
        // Modal de impressão captura tudo; menu ⋯ nunca abre junto (fecha ao abrir).
        print_layer(tabs, dialog, t)
    } else if tabs.note_draft.is_some() {
        // Post-it (issue #30): editor ancorado no trecho da nota. Sem modal
        // centrado — só o fundo escurece e cancela no clique (como o de
        // impressão), que também captura os cliques de fora.
        note_layer(tabs, t)
    } else if tabs.bookmark_note.is_some() {
        // Nota do marcador (#221): cartão centrado, mesmo padrão de captura.
        bookmark_note_layer(tabs, t)
    } else if tabs.save_warning {
        // Aviso de documento assinado (⋯ → Salvar cópia): captura tudo.
        save_warning_layer(tabs.active(), t)
    } else if tabs.about_open {
        // Sobre (Ajuda): cartão de versão; fundo e Esc fecham.
        about_layer(t)
    } else if tabs.settings.open {
        // Configurações (Ajuda): abre por cima do Sobre; fundo e Esc fecham.
        settings_layer(
            &tabs.settings,
            Some(tabs.active().view_mode),
            Some(tabs.viewport()),
            settings_top,
            t,
        )
    } else if tabs.overflow_open {
        // Overlay visual: só os botões capturam clique, o resto atravessa.
        overflow_layer(tabs, t)
    } else if tabs.home().is_none() && tabs.selection_bar_pos().is_some() {
        // Mini-toolbar da seleção (issue #51): sem dim nem captura — só os
        // quatro botões recebem clique, o resto atravessa para a folha. Os
        // diálogos acima têm precedência; `Annotate` limpa a seleção e a
        // barra some sozinha.
        selection_bar_layer(tabs, t)
    } else {
        empty()
    };
    // Camadas do modo foco: a faixa que devolve o chrome e, por cima dela, o
    // chrome em si. A faixa fica acima da barra para o `Stack` não tirar o
    // hover dela quando o ponteiro está num botão da barra — a barra continua
    // recebendo o ponteiro, que é o que mantém os botões vivos.
    let focus_zone_layer = if focus { focus_zone() } else { empty() };
    let focus_bar_layer = if focus && tabs.focus_bar() {
        focus_bar(session, tabs, t)
    } else {
        empty()
    };
    stack![main, focus_bar_layer, focus_zone_layer, hud_layer, overlay].into()
}

/// HUD flutuante (Stitch §Floating Action Pill): pílula 36px centrada a 24px do
/// rodapé, sobre o canvas. Página e zoom vivem na barra, então aqui fica só o
/// estado de Modo Anotação. Só a pílula captura clique, o resto atravessa.
fn hud(ready: &Ready, t: Tokens) -> Element<'_, Message> {
    // Sem seleção e sem marcações não há nada a dizer: nada de pílula vazia.
    if ready.selection_plain_text().is_none()
        && ready.annotations.is_empty()
        && !matches!(ready.tool, Tool::Mark { .. })
    {
        return Space::new()
            .width(Length::Shrink)
            .height(Length::Shrink)
            .into();
    }
    let pill = row![
        container(Space::new().width(Length::Fixed(7.0)))
            .width(Length::Fixed(7.0))
            .height(Length::Fixed(7.0))
            .style(move |_| container::Style {
                background: Some(Background::Color(t.accent)),
                border: Border {
                    radius: 99.0.into(),
                    ..Border::default()
                },
                ..container::Style::default()
            }),
        text(t.lang.pick("Modo Anotação", "Annotation mode"))
            .size(11)
            .color(t.accent),
    ]
    .spacing(6)
    .align_y(Alignment::Center);
    // Cursor sobre a pílula a segura na tela (não some embaixo da mão).
    container(
        mouse_area(
            container(pill)
                .height(Length::Fixed(28.0))
                .align_y(Alignment::Center)
                .padding(Padding::from([4, 6]))
                .style(kiri::hud_style(t)),
        )
        .on_enter(Message::HudHover(true))
        .on_exit(Message::HudHover(false)),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .align_x(Alignment::Center)
    .align_y(Alignment::End)
    .padding(Padding {
        top: 0.0,
        right: 0.0,
        bottom: 24.0,
        left: 0.0,
    })
    .into()
}

/// Coluna do chrome que volta no modo foco: o respiro dos semáforos, a barra,
/// a faixa de comandos, o progresso e o respiro do painel. Uma expressão só,
/// usada pela barra e pela altura dela — duas cópias foi o que desalinhou o
/// `41d9772`.
fn focus_bar_column<'a>(
    session: &'a Session,
    tabs: &'a Tabs,
    t: Tokens,
) -> iced::widget::Column<'a, Message> {
    let mut col = column![].spacing(0);
    col = col.push(drag_band_of(focus_top_inset()));
    col = col.push(topbar(session, t));
    col = col.push(command_row(tabs, t));
    col = col.push(progress(tabs, t));
    col.push(Space::new().height(Length::Fixed(kiri::CHROME_GAP)))
}

/// Altura do chrome que volta no modo foco — o que `focus_bar` desenha, com a
/// moldura da janela incluída. É também a faixa do topo que devolve o chrome,
/// então o ponteiro não precisa de pontaria: mesma moldura, mesma barra.
fn focus_bar_height() -> f32 {
    frame_top() + focus_top_inset() + bar_height() + chrome_rows(true).above + kiri::CHROME_GAP
}

/// Faixa invisível do modo foco (issue #153): o ponteiro que chega ao topo da
/// janela devolve o chrome e o que sai o esconde. Um `mouse_area` com só
/// `on_enter`/`on_exit` — nenhuma mensagem por pixel, e o clique atravessa
/// para a página, então selecionar texto no alto continua funcionando.
fn focus_zone() -> Element<'static, Message> {
    container(
        mouse_area(
            container(Space::new().width(Length::Fill).height(Length::Fill))
                .width(Length::Fill)
                .height(Length::Fixed(focus_bar_height())),
        )
        .on_enter(Message::FocusBar(true))
        .on_exit(Message::FocusBar(false)),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .align_y(Alignment::Start)
    .into()
}

/// O chrome do modo foco, por cima da página: barra, faixa de comandos,
/// progresso e faixa de abas, com fundo opaco para a folha não vazar atrás. O
/// clique no vazio da barra não cai na página.
///
/// O respiro da moldura entra aqui dentro, e não só na coluna do `chrome`: é o
/// que faz a barra que volta cair no mesmo eixo da barra de sempre e do cartão
/// do ⋯. O fundo pinta a moldura toda, então não sobra fresta de folha no topo.
fn focus_bar<'a>(session: &'a Session, tabs: &'a Tabs, t: Tokens) -> Element<'a, Message> {
    container(
        mouse_area(
            container(focus_bar_column(session, tabs, t))
                .width(Length::Fill)
                .padding(Padding {
                    top: frame_top(),
                    right: ROOT_PAD,
                    bottom: 0.0,
                    left: ROOT_PAD,
                })
                .style(move |_| container::Style {
                    background: Some(Background::Color(t.bg)),
                    ..container::Style::default()
                }),
        )
        .on_press(Message::PrintNop),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .align_y(Alignment::Start)
    .into()
}

fn control_style(
    t: Tokens,
    active: bool,
) -> impl Fn(&iced::Theme, button::Status) -> button::Style {
    kiri::ibtn_style(t, active)
}

fn control_active(
    t: Tokens,
    btn: iced::widget::button::Button<'_, Message>,
    active: bool,
) -> iced::widget::button::Button<'_, Message> {
    btn.padding(Padding::from([9, 10]))
        .style(control_style(t, active))
}

/// Botão-ícone da barra (casa, abrir, painéis, ⋯): alvo, pílula, ícone e a
/// pintura de estado saem do `ui::button::bar`; o chamador diz só o ícone, se
/// está ativo e o que acontece no clique.
fn bar_button(
    t: Tokens,
    file: &'static str,
    active: bool,
    message: Message,
) -> Element<'static, Message> {
    crate::ui::button::bar(t, file)
        .selected(active)
        .on_press(message)
        .view()
}

/// Mensagem das setas do pager: `None` no limite do documento, para a seta
/// nascer desabilitada — "anterior" na primeira página, "próxima" na última
/// (e as duas com uma página só). `page` é 0-based, como `PageNo`.
fn pager_message(total: u32, page: PageNo, next: bool) -> Option<Message> {
    if (next && page.index() + 1 >= total) || (!next && page.index() == 0) {
        return None;
    }
    Some(Message::Nav(if next {
        NavCmd::Next
    } else {
        NavCmd::Previous
    }))
}

fn seg_icon(file: &str, t: Tokens) -> Element<'static, Message> {
    kiri::ori_icon(file, kiri::Metrics::current().icon(), t.accent)
}

/// Verbo do tipo de marcação, para a barra de estado dizer o que a
/// ferramenta `Mark` cria (issue #274). O nome do tipo é `annot_kind_label`
/// (abaixo); aqui é a ação, porque "Marcador: nota" se lê como objeto.
fn annot_kind_verb(kind: AnnotKind, lang: Lang) -> &'static str {
    match kind {
        AnnotKind::Highlight => lang.pick("destacar", "highlight"),
        AnnotKind::Underline => lang.pick("sublinhar", "underline"),
        AnnotKind::Strikeout => lang.pick("riscar", "strikeout"),
        AnnotKind::Note => lang.pick("nota", "note"),
    }
}

/// Texto da dica de identidade: nome inteiro + caminho (abas e pílula).
fn identity_tip(path: &std::path::Path) -> String {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string());
    format!("{}\n{}", name, path.display())
}

fn open_button(t: Tokens) -> Element<'static, Message> {
    tip(
        t,
        bar_button(t, "folder", false, Message::PickFile),
        t.lang.pick("Abrir PDF", "Open PDF"),
        Position::Bottom,
    )
}

/// Casinha: com abas abertas mostra o Início por cima delas (`GoHome`);
/// carregando/erro não têm aba a preservar e fecham (`Close`).
fn home_button(t: Tokens, message: Message) -> Element<'static, Message> {
    tip(
        t,
        bar_button(t, "home", false, message),
        t.lang.pick("Início", "Home"),
        Position::Bottom,
    )
}

/// A oferta é um passo atrás? Acontece quando o app está numa nightly e o
/// canal virou Estável: a estável publicada é numericamente anterior. A mesma
/// conta (`session::is_step_back`) é o portão que pede confirmação antes de
/// instalar para trás, então rótulo e confirmação não divergem.
fn offer_is_step_back(tag: &str) -> bool {
    is_step_back(env!("CARGO_PKG_VERSION"), tag)
}

/// Nome do canal como o seletor o desenha.
fn channel_label(lang: Lang, channel: Channel) -> &'static str {
    match channel {
        Channel::Stable => lang.pick("Estável", "Stable"),
        Channel::Nightly => "Nightly",
    }
}

/// Texto da pergunta de passo atrás: diz o destino, a versão instalada que
/// será substituída e, quando a pergunta veio do seletor, a troca para o canal
/// escolhido. O canal vem do painel (`settings.channel`, que a troca já moveu),
/// não do estado da pergunta: a mesma frase serve para os dois canais.
fn step_back_ask_text(lang: Lang, channel: Channel, ask: &StepBackAsk) -> String {
    let installed = env!("CARGO_PKG_VERSION");
    let target = channel_label(lang, channel);
    match (lang, ask.revert_to.is_some()) {
        (Lang::Pt, true) => format!(
            "Trocar para {target} e instalar {}? A versão instalada ({installed}) é mais nova e será substituída.",
            ask.tag
        ),
        (Lang::En, true) => format!(
            "Switch to {target} and install {}? The installed version ({installed}) is newer and will be replaced.",
            ask.tag
        ),
        (Lang::Pt, false) => format!(
            "Instalar {}? A versão instalada ({installed}) é mais nova e será substituída.",
            ask.tag
        ),
        (Lang::En, false) => format!(
            "Install {}? The installed version ({installed}) is newer and will be replaced.",
            ask.tag
        ),
    }
}

/// Dica da linha Canal. Com instalação em curso ou reinício pendente o
/// segmentado segue desenhado igual e o clique é ignorado (`SetChannel`), então
/// a dica é quem responde ao clique dizendo que a troca está bloqueada.
fn channel_hint(t: Tokens, blocked: bool) -> &'static str {
    if blocked {
        t.lang.pick(
            "Aguarde a instalação terminar.",
            "Wait for the install to finish.",
        )
    } else {
        t.lang.pick(
            "Estável: releases; trocar instala.",
            "Stable: releases; switching installs.",
        )
    }
}

/// Prefixo da oferta de versão. Voltar para uma estável mais antiga não é
/// versão nova: o rótulo diz para onde vai.
fn offer_prefix(t: Tokens, tag: &str) -> &'static str {
    if offer_is_step_back(tag) {
        t.lang.pick("Voltar para", "Switch to")
    } else {
        t.lang.pick("Nova versão", "New version")
    }
}

/// Conteúdo do aviso: o rótulo (prefixo da oferta ou o convite ao reinício), a
/// tag quando há uma e o clique. O aviso desenhado e a largura reservada na
/// barra saem os dois daqui, então rótulo e orçamento não divergem.
fn update_badge_parts(
    t: Tokens,
    update: &UpdateState,
) -> Option<(&'static str, Option<&str>, Message)> {
    match update {
        UpdateState::Available(tag) => Some((
            offer_prefix(t, tag),
            Some(tag.as_str()),
            Message::ToggleSettings,
        )),
        UpdateState::Installed(_) => Some((
            t.lang.pick("Reiniciar para atualizar", "Restart to update"),
            None,
            Message::RestartToUpdate,
        )),
        _ => None,
    }
}

/// Largura que a barra reserva para o aviso: sai da mesma tabela de avanços que
/// desenha a pílula (`ui::badge::width`), no peso do rótulo e da tag.
fn update_badge_width(t: Tokens, update: &UpdateState) -> f32 {
    match update_badge_parts(t, update) {
        Some((label, tag, _)) => crate::ui::badge::width(label, tag),
        None => 0.0,
    }
}

/// Aviso de versão nova na barra, fora do menu: abre Configurações (onde está
/// Atualizar agora) e, com a versão já instalada, reinicia. Um chip silencioso
/// quando é só uma oferta e o acento cheio quando o app espera um reinício.
fn update_badge(t: Tokens, update: &UpdateState) -> Option<Element<'static, Message>> {
    let (label, tag, message) = update_badge_parts(t, update)?;
    let badge = crate::ui::badge::pill(t);
    let badge = match tag {
        Some(tag) => badge
            .icon("download")
            .label(label.to_string())
            .tag(tag.to_string()),
        None => badge
            .role(crate::ui::Role::Primary)
            .icon("refresh")
            .label(label.to_string()),
    };
    let badge = badge.on_press(message).view();
    Some(match tag {
        Some(tag) => tip(
            t,
            badge,
            format!(
                "{} {tag}",
                t.lang.pick("Versão disponível:", "Available version:")
            ),
            Position::Bottom,
        ),
        None => badge,
    })
}

fn settings_button(t: Tokens, open: bool) -> Element<'static, Message> {
    tip(
        t,
        bar_button(t, "settings", open, Message::ToggleSettings),
        t.lang.pick("Configurações", "Settings"),
        Position::Bottom,
    )
}

/// Banda vazia da barra: onde não há controle nem texto, apertar e arrastar
/// move a janela. Fica só nos vãos — um `mouse_area` atrás da barra inteira
/// pegaria também o clique no nome do arquivo e no número da página, que são
/// texto e não consomem o evento (`Stack` cai para a camada de baixo).
///
/// Só a barra unificada precisa disso: o AppKit não arrasta mais por conta
/// própria (`macos_window`), e nas outras plataformas quem arrasta é a barra
/// de título nativa.
fn drag_band() -> Element<'static, Message> {
    drag_band_of(bar_height())
}

/// Faixa vazia que arrasta a janela, com `height` px: a barra unificada inteira
/// e, no modo foco, o respiro que sobra dos semáforos quando o chrome sai.
fn drag_band_of(height: f32) -> Element<'static, Message> {
    if !kiri::Metrics::current().unified_title() {
        return Space::new().width(Length::Fill).into();
    }
    // Altura cheia da faixa: as fileiras vazias acima e abaixo dos controles
    // também arrastam. `Fixed` porque num `row` a altura `Fill` sai da `cross`
    // acumulada até aquele ponto, e a faixa vem depois de tudo; o `Fixed` é
    // então limitado pelo padding do pai, que é a altura da linha de controles.
    mouse_area(
        container(Space::new().width(Length::Fill).height(Length::Fill))
            .width(Length::Fill)
            .height(Length::Fixed(height)),
    )
    .on_press(Message::DragWindow)
    .into()
}

/// Respiro da moldura da janela em volta do chrome: o `padding` da raiz em
/// `chrome()` e a mesma parcela em `chrome_height()`. O eixo de um grupo
/// central é o da **janela**, então a conta do vão desconta este respiro junto
/// com as margens da faixa.
const ROOT_PAD: f32 = 4.0;

/// Margens horizontais da faixa da barra, a partir da moldura da raiz: a
/// esquerda reserva a faixa dos semáforos nativos no macOS (`traffic_lights`)
/// mais o respiro de 8; as outras plataformas têm barra de título própria e
/// ficam só com o respiro. É a mesma conta no desenho (`toolbar_frame`) e no
/// eixo do grupo central (`topbar`): reservar 76 de um lado e 8 do outro põe o
/// eixo do conteúdo 34 px à direita do eixo da janela, então a pílula da aba
/// tem de ser medida contra o eixo da janela, não o do conteúdo.
fn bar_pad(metrics: kiri::Metrics) -> (f32, f32) {
    (8.0 + metrics.traffic_lights(), 8.0)
}

/// Moldura da toolbar Kiri: `bar_height()`, fundo `chrome`, respiro horizontal 8px.
fn toolbar_frame(t: Tokens, content: Element<'_, Message>) -> Element<'_, Message> {
    // Barra unificada (spec §5): o conteúdo corre sob os semáforos nativos, então
    // a faixa deles fica reservada à esquerda. Nas outras plataformas é 0.
    let metrics = kiri::Metrics::current();
    let unified = metrics.unified_title();
    let (left, right) = bar_pad(metrics);
    let frame: Element<'_, Message> = container(content)
        .width(Length::Fill)
        .height(Length::Fixed(bar_height()))
        .align_y(Alignment::Center)
        .padding(Padding {
            top: if unified { metrics.bar_air_top() } else { 0.0 },
            right,
            bottom: if unified {
                metrics.bar_air_bottom()
            } else {
                0.0
            },
            left,
        })
        .style(move |_| container::Style {
            background: Some(Background::Color(t.chrome)),
            ..container::Style::default()
        })
        .into();
    if unified {
        // As faixas vazias arrastam a janela: a fileira de cima, a de baixo e a
        // área dos semáforos, à esquerda, onde nada nosso é desenhado. O resto
        // da barra pertence aos controles.
        let band = |w: Length, h: Length| -> Element<'_, Message> {
            mouse_area(
                container(Space::new().width(Length::Fill).height(Length::Fill))
                    .width(w)
                    .height(h),
            )
            .on_press(Message::DragWindow)
            .into()
        };
        let bottom = container(band(Length::Fill, Length::Fixed(metrics.bar_air_bottom())))
            .width(Length::Fill)
            .height(Length::Fill)
            .align_y(Alignment::End);
        stack![
            frame,
            band(Length::Fixed(metrics.traffic_lights()), Length::Fill),
            band(Length::Fill, Length::Fixed(metrics.bar_air_top())),
            bottom,
        ]
        .width(Length::Fill)
        .height(Length::Fixed(bar_height()))
        .into()
    } else {
        frame
    }
}

/// Texto do chrome num estilo nomeado da escala (spec §2): tamanho,
/// entrelinha e peso saem de `kiri::text_style`, nunca de literais aqui.
fn styled<'a>(
    content: impl iced::widget::text::IntoFragment<'a>,
    kind: kiri::TextKind,
    emphasized: bool,
    color: Color,
) -> Element<'a, Message> {
    let style = kiri::text_style(kind, emphasized);
    text(content)
        .size(style.size)
        .line_height(style.line_height)
        .font(style.font())
        .color(color)
        .into()
}

/// Contador de caracteres da seleção: singular em 1, plural nos demais.
fn selection_count_text(count: usize, lang: Lang) -> String {
    let noun = if count == 1 {
        lang.pick("caractere", "character")
    } else {
        lang.pick("caracteres", "characters")
    };
    format!("{}: {} {}", lang.pick("Seleção", "Selection"), count, noun)
}

/// Nome do arquivo com elipse no meio (`Contrato_Locacao_..._2024.pdf`).
fn middle_truncate(name: &str, max: usize) -> String {
    let count = name.chars().count();
    if count <= max {
        return name.to_string();
    }
    // A elipse ocupa 1; o resto divide cabeça e cauda.
    let head = (max - 1) / 2;
    let tail = max - 1 - head;
    let head_end = name.char_indices().nth(head).map_or(name.len(), |(i, _)| i);
    let tail_start = name
        .char_indices()
        .nth(count - tail)
        .map_or(name.len(), |(i, _)| i);
    format!("{}…{}", &name[..head_end], &name[tail_start..])
}

/// Contador da busca (#43): `None` sem consulta, `"0"` sem hits, total puro
/// digitando (`"12"`) e `"3 de 12"` navegando. O sufixo `+` marca total que
/// não cobre o documento: cortado pelo teto de hits ou com página fora da
/// busca (`search_count_tip` diz qual).
/// `scanning`: ainda há páginas sem texto na fila da busca — o "…" avisa
/// que o total pode crescer.
fn search_count_text(search: &Search, scanning: bool, lang: Lang) -> Option<String> {
    if search.query().is_empty() {
        return None;
    }
    let total = if search.truncated() || search.incomplete() {
        format!("{}+", search.hits().len())
    } else {
        search.hits().len().to_string()
    };
    let count = match search.current() {
        Some(i) if !search.hits().is_empty() => {
            format!("{} {} {}", i + 1, lang.pick("de", "of"), total)
        }
        _ => total,
    };
    Some(if scanning {
        format!("{count}…")
    } else {
        count
    })
}

/// Por que o contador leva `+`; `None` quando o total cobre o documento.
/// `gaps` é `(página fora da busca, texto cortado no teto)` — os dois motivos
/// aparecem separados, porque um some da busca e o outro só a deixa parcial.
fn search_count_tip(search: &Search, gaps: (bool, bool), lang: Lang) -> Option<String> {
    let mut why: Vec<&'static str> = Vec::new();
    if search.truncated() {
        why.push(lang.pick(
            "Total cortado no teto da busca",
            "Total cut at the search limit",
        ));
    }
    if gaps.0 {
        // Neutro de propósito: o mesmo buraco vem de página densa demais e de
        // texto que o Pdfium não entregou — chamar tudo de denso mentiria na
        // página corrompida.
        why.push(lang.pick(
            "Páginas fora da busca (texto não lido)",
            "Pages left out of the search (text not read)",
        ));
    }
    if gaps.1 {
        why.push(lang.pick(
            "Texto cortado em página longa (busca parcial)",
            "Text cut on a long page (partial search)",
        ));
    }
    (!why.is_empty()).then(|| why.join("; "))
}

/// Largura fixa do texto dentro do campo de busca; a moldura, o ícone e o
/// `trailing` crescem por fora. O orçamento da barra lê este mesmo número.
const SEARCH_INPUT_W: f32 = 150.0;

/// Tamanho e vão do contador/chevrons da busca, os mesmos que `search_nav`
/// desenha e que o orçamento da barra precisa para não deixar a faixa de abas
/// invadir o campo.
const SEARCH_COUNT_SIZE: f32 = 11.0;
const SEARCH_NAV_GAP: f32 = 2.0;

/// Navegação da busca na pílula: contador + ‹ › (só com consulta; botões só
/// com hits). Vazio encolhe para não empurrar a página.
fn search_nav<'a>(ready: &'a Ready, t: Tokens) -> Element<'a, Message> {
    if ready.search.query().is_empty() {
        return Space::new().width(Length::Shrink).into();
    }
    let mut nav = row![].spacing(SEARCH_NAV_GAP).align_y(Alignment::Center);
    if let Some(count) = search_count_text(&ready.search, ready.search_scanning(), t.lang) {
        let counter: Element<'a, Message> =
            text(count).size(SEARCH_COUNT_SIZE).color(t.muted).into();
        nav = nav.push(
            match search_count_tip(&ready.search, ready.text_gaps(), t.lang) {
                Some(why) => tip(t, counter, why, Position::Bottom),
                None => counter,
            },
        );
    }
    if !ready.search.hits().is_empty() {
        // No teto o passo não dá a volta: na borda o chevron fica desabilitado
        // e a dica diz por quê, em vez de parecer um botão que não responde.
        let capped = ready.search.truncated();
        let at_first = ready.search.current() == Some(0);
        let at_last = ready.search.current() == Some(ready.search.hits().len() - 1);
        let prev_tip = if capped && at_first {
            t.lang
                .pick("Início dos hits listados", "Start of the listed hits")
        } else {
            t.lang
                .pick("Anterior (Shift+Enter)", "Previous (Shift+Enter)")
        };
        let next_tip = if capped && at_last {
            t.lang
                .pick("Fim dos hits listados", "End of the listed hits")
        } else {
            t.lang.pick("Próximo (Enter)", "Next (Enter)")
        };
        nav = nav.push(tip(
            t,
            crate::ui::button::icon(t, "chevron-left")
                .tone(Tone::Accent)
                .on_press_maybe((!(capped && at_first)).then_some(Message::SearchPrev))
                .view(),
            prev_tip,
            Position::Bottom,
        ));
        nav = nav.push(tip(
            t,
            crate::ui::button::icon(t, "chevron-right")
                .tone(Tone::Accent)
                .on_press_maybe((!(capped && at_last)).then_some(Message::SearchNext))
                .view(),
            next_tip,
            Position::Bottom,
        ));
    }
    nav.into()
}

/// Pager do leitor: campo de página, `/N` e as setas ‹ › no mesmo trilho. A
/// peça e a geometria moram em `ui::pager`; aqui só o estado e as mensagens.
fn pager_pill(ready: &Ready, t: Tokens) -> Element<'_, Message> {
    let n = ready.page_count().max(1);
    let hint = if ready.labels.has_any() {
        t.lang.pick(
            "Ir para página: posição física, rótulo do PDF, ou p/l antes do número (Enter confirma)",
            "Go to page: physical position, PDF label, or p/l before the number (Enter confirms)",
        )
    } else {
        t.lang.pick(
            "Ir para página (Enter confirma)",
            "Go to page (Enter confirms)",
        )
    };
    crate::ui::pager::pager(t, ready.page_input(), t.lang.pick("Página", "Page"), n)
        .id(page_input_id())
        .on_input(Message::PageInput)
        .on_submit(Message::PageSubmit)
        .label(ready.page_label(ready.visible))
        .label_chars(ready.labels.longest_chars())
        .field_tip(hint)
        .prev(
            pager_message(n, ready.visible, false),
            t.lang.pick("Página anterior", "Previous page"),
        )
        .next(
            pager_message(n, ready.visible, true),
            t.lang.pick("Próxima página", "Next page"),
        )
        .view()
}

/// Zoom do leitor: −, o percentual, + e ajuste à largura.
fn zoom_segment(ready: &Ready, t: Tokens) -> Element<'_, Message> {
    let body = kiri::text_style(kiri::TextKind::Body, false);
    let current = ready.zoom_step_factor();
    let out = Zoom::Manual(ZoomFactor::new(current / 1.1));
    let into = Zoom::Manual(ZoomFactor::new(current * 1.1));
    segmented(
        t,
        SegVariant::Pill,
        vec![
            SegmentItem::icon("minus")
                .tone(Tone::Accent)
                .tooltip(t.lang.pick("Diminuir zoom (-)", "Zoom out (-)"))
                .on_press(Message::SetZoom(out)),
            SegmentItem::custom(
                container(
                    text(format!("{}%", ready.zoom_percent()))
                        .size(body.size)
                        .line_height(body.line_height)
                        .font(crate::font::inter(font::Weight::Normal))
                        .color(t.muted),
                )
                .padding(Padding::from([0, 6])),
            )
            .tooltip(t.lang.pick("Zoom atual", "Current zoom")),
            SegmentItem::icon("plus")
                .tone(Tone::Accent)
                .tooltip(t.lang.pick("Aumentar zoom (+)", "Zoom in (+)"))
                .on_press(Message::SetZoom(into)),
            SegmentItem::icon("fit-width")
                .tone(Tone::Accent)
                .tooltip(t.lang.pick("Ajustar à largura", "Fit width"))
                .on_press(Message::SetZoom(Zoom::Width)),
        ],
    )
    .view()
}

/// Segmento de anotar: os quatro verbos e a tira de cores. Sem ferramenta
/// `Mark`, os verbos só existem com seleção viva (`Annotate` sem seleção é
/// no-op e o botão seria controle morto); com `Mark` ativo eles são o tipo
/// que o gesto cria, sempre visíveis e acesos no tipo corrente. A tira de
/// cores fica sempre — `Message::SetAnnotColor` só grava preferência, e o
/// leitor escolhe a cor da próxima marcação antes de selecionar.
///
/// As cores nomeadas (#132, F-MARC-05): cinco swatches explícitos em vez de um
/// botão que cicla, mais o herdado, que apaga a preferência e devolve o default
/// de cada tipo. O estado se lê **pelo desenho, não pelo matiz**: a escolhida
/// leva contorno de 2 px na tinta; a herdada é o quadrado vazado com contorno
/// tracejado e a diagonal, sinais de "sem cor própria"; as demais seguem no fio
/// de 1 px do kit. Escolha é diferença de peso, herança é diferença de forma —
/// quem não separa matiz lê as duas —, e o rótulo "padrão" saiu da faixa: o
/// swatch mostra o estado em vez de falar sobre ele. Nenhum swatch acende sem
/// preferência, então o indicador nunca mente sobre a cor da próxima marcação.
/// 0–5 escolhem pelo teclado.
/// Desenho do verbo aceso no tipo que a ferramenta `Mark` cria: fundo
/// `accent_bg` (o par do botão de barra ativo, `ibtn_style`) com o texto em
/// `ink`, não em `accent` — o rótulo de 12px em `accent` sobre `accent_bg`
/// mede 4,22:1 no tema claro, abaixo do piso de 4,5:1, e o desenho do
/// estado não pode custar a leitura do rótulo. O glifo segue em `accent`
/// via `seg_icon`; quem não separa matiz lê o fundo, não a cor da tinta.
fn annot_verb_style(
    t: Tokens,
    active: bool,
) -> impl Fn(&iced::Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let background = if active {
            t.accent_bg
        } else {
            match status {
                button::Status::Hovered | button::Status::Pressed => t.hover,
                _ => Color::TRANSPARENT,
            }
        };
        button::Style {
            background: Some(Background::Color(background)),
            text_color: t.ink,
            ..button::Style::default()
        }
    }
}

fn annot_segment(ready: &Ready, t: Tokens) -> Element<'_, Message> {
    // Rótulo só com janela larga (Stitch: `hidden xl:inline`, 1280px); estreita
    // fica ícone + tecla, que é o que cabe na faixa.
    let wide = ready.viewport().width >= 1280.0;
    let mut segments = row![].spacing(0).align_y(Alignment::Center);
    // Com o marcador ligado os verbos são "o que vou criar" (issue #274):
    // aparecem sempre (sem seleção viva, que não existe no gesto), acesos
    // no tipo que a ferramenta cria. Sem marcador, voltam a exigir seleção
    // viva — `Annotate` sem seleção é no-op e o botão seria controle morto.
    // Os dois estados usam a mesma mensagem: `Annotate` troca o tipo quando
    // `Mark` está ativo e marca a seleção quando está em `Select`.
    let show_verbs =
        ready.selection_plain_text().is_some() || matches!(ready.tool, Tool::Mark { .. });
    if show_verbs {
        let mark_kind = ready.tool.mark_kind();
        let hint = |key: &'static str| {
            text(key)
                .size(10)
                .font(crate::font::inter(font::Weight::Normal))
                .color(t.muted)
        };
        let tool = |icon: Element<'static, Message>, label: &'static str, key: &'static str| {
            let mut content = row![icon].spacing(4).align_y(Alignment::Center);
            if wide {
                content = content.push(text(label).size(12));
            }
            content.push(hint(key))
        };
        // O verbo que a ferramenta cria ganha a pintura de ativo (issue
        // #274): com `Mark`, é o tipo do próximo gesto, não uma ação sobre a
        // seleção. O clique segue mandando `Annotate` — quem lê o estado é
        // o handler da sessão.
        let verb = |icon: &'static str, kind: AnnotKind, label: &'static str, key: &'static str| {
            let content = tool(seg_icon(icon, t), label, key);
            tip(
                t,
                button(content)
                    .padding(Padding::from([2, 4]))
                    .style(annot_verb_style(t, mark_kind == Some(kind)))
                    .on_press(Message::Annotate(kind)),
                format!("{label} ({key})"),
                Position::Bottom,
            )
        };
        segments = segments
            .push(verb(
                "highlighter",
                AnnotKind::Highlight,
                t.lang.pick("Destacar", "Highlight"),
                "H",
            ))
            .push(verb(
                "underline",
                AnnotKind::Underline,
                t.lang.pick("Sublinhar", "Underline"),
                "U",
            ))
            .push(verb(
                "strike",
                AnnotKind::Strikeout,
                t.lang.pick("Riscar", "Strikeout"),
                "S",
            ))
            .push(verb(
                "note",
                AnnotKind::Note,
                t.lang.pick("Nota", "Note"),
                "N",
            ));
    }
    let mut swatches = row![].spacing(0).align_y(Alignment::Center);
    swatches = swatches.push(annot_swatch(
        t,
        None,
        ready.annot_color_pref.is_none(),
        Message::SetAnnotColor(None),
        format!(
            "{} — {} (0)",
            t.lang.pick("padrão do tipo", "type default"),
            t.lang.pick(
                "herda a cor de cada marcação",
                "inherits each mark's colour"
            )
        ),
    ));
    for (index, color) in AnnotColor::ALL.iter().copied().enumerate() {
        swatches = swatches.push(annot_swatch(
            t,
            Some(kiri::annot_swatch(color)),
            ready.annot_color_pref == Some(color),
            Message::SetAnnotColor(Some(color)),
            format!("{} ({})", color.label(t.lang), index + 1),
        ));
    }
    segments = segments.push(container(swatches).padding(Padding::from([2, 4])));
    seg_track(t, SegVariant::Mark, segments)
}

/// Medidas do swatch de cor: o chip e o alvo. O chip é o quadrado visível; o
/// alvo fecha 24×24 com o padding, o piso de conforto do controle nesta barra
/// (antes cada swatch era 14×14 de alvo e o chip era o próprio alvo).
pub(crate) const ANNOT_CHIP: f32 = 16.0;
pub(crate) const ANNOT_CHIP_PAD: f32 = 4.0;

/// Alvo clicável do swatch: o chip mais o respiro dos dois lados.
pub(crate) fn annot_swatch_target() -> f32 {
    ANNOT_CHIP + 2.0 * ANNOT_CHIP_PAD
}

/// Camadas do desenho do swatch herdado, em bits. É o contrato entre o estilo
/// e o canvas: o `SwatchInherit` só desenha a camada que está no bit, então um
/// teste que leia este campo mede o que sai na tela — não um campo paralelo que
/// ninguém consome.
pub(crate) const INHERIT_OUTLINE: u8 = 1 << 0;
pub(crate) const INHERIT_DIAGONAL: u8 = 1 << 1;

/// O que distingue um swatch do outro, sem matiz: o herdado é vazado com
/// contorno tracejado e a diagonal; a cor escolhida acende o anel de 2 px; as
/// demais ficam no fio de 1 px. `fill` `None` é o herdado.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SwatchSpec {
    pub target: f32,
    pub chip: f32,
    pub border: f32,
    /// Camadas do canvas do herdado (`INHERIT_*`); vazio nos coloridos.
    pub layers: u8,
}

pub(crate) fn swatch_spec(fill: Option<Color>, chosen: bool) -> SwatchSpec {
    SwatchSpec {
        target: annot_swatch_target(),
        chip: ANNOT_CHIP,
        border: if chosen { 2.0 } else { 1.0 },
        layers: if fill.is_none() {
            INHERIT_OUTLINE | INHERIT_DIAGONAL
        } else {
            0
        },
    }
}

/// Um swatch da tira de cores: alvo de 24, chip de 16 e o estado no desenho.
fn annot_swatch(
    t: Tokens,
    fill: Option<Color>,
    chosen: bool,
    on_press: Message,
    label: String,
) -> Element<'static, Message> {
    let spec = swatch_spec(fill, chosen);
    let ink = t.ink;
    let hairline = Color::from_rgba(0.0, 0.0, 0.0, 0.25);
    let chip: Element<'static, Message> = match fill {
        Some(fill) => container(
            Space::new()
                .width(Length::Fixed(spec.chip))
                .height(Length::Fixed(spec.chip)),
        )
        .width(Length::Fixed(spec.chip))
        .height(Length::Fixed(spec.chip))
        .style(move |_| container::Style {
            background: Some(Background::Color(fill)),
            border: Border {
                color: if chosen { ink } else { hairline },
                width: spec.border,
                radius: 3.0.into(),
            },
            ..container::Style::default()
        })
        .into(),
        None => Canvas::new(SwatchInherit {
            color: if chosen { t.ink } else { t.muted },
            side: spec.chip,
            layers: spec.layers,
        })
        .width(Length::Fixed(spec.chip))
        .height(Length::Fixed(spec.chip))
        .into(),
    };
    tip(
        t,
        button(chip)
            .padding(Padding::from(ANNOT_CHIP_PAD))
            .style(|_: &iced::Theme, _: button::Status| button::Style {
                background: None,
                ..button::Style::default()
            })
            .on_press(on_press),
        label,
        Position::Bottom,
    )
}

/// Chip herdado ("nenhuma cor escolhida"): o `Border` do iced não tem dash,
/// então o contorno tracejado e a diagonal saem do canvas. São os dois sinais
/// que sobrevivem a quem não separa matiz (e à escala de cinza): forma, não
/// cor. O traço diagonal é a convenção de "sem valor próprio".
///
/// `layers` vem de [`SwatchSpec::layers`] e é a única entrada do desenho:
/// tirar um bit tira o traço da tela.
struct SwatchInherit {
    color: Color,
    side: f32,
    layers: u8,
}

impl SwatchInherit {
    /// Uma camada, já decidida. O `draw` monta a lista por `strokes()` e não
    /// por `if` inline, para o teste medir o mesmo que a tela desenha.
    fn stroke_outline(&self) -> Option<(Path, Stroke<'_>)> {
        let dash: &'static [f32] = &[3.0, 2.0];
        Some((
            // Meio pixel para dentro, como a moldura tracejada do Início.
            Path::rounded_rectangle(
                Point::new(0.5, 0.5),
                Size::new(self.side - 1.0, self.side - 1.0),
                3.0.into(),
            ),
            Stroke {
                style: Style::Solid(self.color),
                width: 1.0,
                line_dash: LineDash {
                    segments: dash,
                    offset: 0,
                },
                ..Stroke::default()
            },
        ))
    }

    fn stroke_diagonal(&self) -> Option<(Path, Stroke<'_>)> {
        let inset = self.side * 0.28;
        Some((
            Path::line(
                Point::new(inset, self.side - inset),
                Point::new(self.side - inset, inset),
            ),
            Stroke {
                style: Style::Solid(self.color),
                width: 1.5,
                ..Stroke::default()
            },
        ))
    }

    /// As camadas que a tela desenha, na ordem. É a única leitura de
    /// `self.layers` no desenho: mutar um `if` daqui muda este resultado.
    fn strokes(&self) -> Vec<(Path, Stroke<'_>)> {
        let mut out = Vec::new();
        if self.layers & INHERIT_OUTLINE != 0 {
            out.extend(self.stroke_outline());
        }
        if self.layers & INHERIT_DIAGONAL != 0 {
            out.extend(self.stroke_diagonal());
        }
        out
    }
}

impl Program<Message> for SwatchInherit {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &iced::Renderer,
        _theme: &iced::Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        for (path, stroke) in self.strokes() {
            frame.stroke(&path, stroke);
        }
        vec![frame.into_geometry()]
    }
}

/// Escudo de assinaturas com o dot da pior verificação. O dot pinta a
/// gravidade (`worst_check_color`) no canto do alvo, como um selo: é o que
/// deixa o estado das assinaturas visível sem abrir o painel.
fn shield_toggle(ready: &Ready, t: Tokens) -> Element<'_, Message> {
    let shield = bar_button(
        t,
        "shield",
        ready.signatures_open,
        Message::ToggleSignatures,
    );
    let dot = match &ready.signatures {
        Signatures::Read(analysis) => kiri::worst_check_color(
            t,
            analysis
                .signatures
                .iter()
                .flat_map(|s| sig_rows(s, t.lang).map(|r| r.severity)),
        ),
        Signatures::Pending(_) | Signatures::Verifying(_) | Signatures::Unreadable { .. } => None,
    };
    let Some(dot) = dot else {
        return tip(
            t,
            shield,
            t.lang.pick("Assinaturas", "Signatures"),
            Position::Bottom,
        );
    };
    tip(
        t,
        stack![
            shield,
            container(
                container(Space::new().width(Length::Fixed(7.0)))
                    .width(Length::Fixed(7.0))
                    .height(Length::Fixed(7.0))
                    .style(move |_| container::Style {
                        background: Some(Background::Color(dot)),
                        border: Border {
                            color: t.chrome,
                            width: 2.0,
                            radius: 99.0.into(),
                        },
                        ..container::Style::default()
                    })
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::End)
            .align_y(Alignment::Start)
            .padding(Padding {
                top: 6.0,
                right: 6.0,
                bottom: 0.0,
                left: 0.0,
            })
        ],
        t.lang.pick("Assinaturas", "Signatures"),
        Position::Bottom,
    )
}

/// Faixa de comandos do leitor (`Session::Ready` sem o Início): página, zoom e
/// marcar à esquerda, imprimir e os dois painéis à direita. Existe porque o
/// pager e o zoom na barra de título empurravam a busca e o nome do arquivo
/// para fora da tela estreita; aqui não há identidade a proteger, então a faixa
/// pode ser baixa (`command_row_height`).
/// Lado esquerdo da faixa de comandos, antes do vão: pager, zoom e, quando a
/// janela cabe, o segmento de anotar. Devolve os widgets para o teste medir a
/// dobra sem renderizar a janela.
pub(crate) fn command_row_left<'a>(ready: &'a Ready, t: Tokens) -> Vec<Element<'a, Message>> {
    let mut left = vec![pager_pill(ready, t), kiri::vsep(t), zoom_segment(ready, t)];
    // A pílula Voltar tem orçamento próprio de largura (o do anotar mais a
    // própria pílula): abaixo dele ela não entra e o comando segue no
    // atalho, no mouse e no ⋯.
    if back_hint_visible(ready.viewport().width) {
        if let Some(pill) = back_hint_pill(ready, t) {
            left.push(kiri::vsep(t));
            left.push(pill);
        }
    }
    if annot_row_visible(ready.viewport().width) {
        // Grupo de ferramenta + segmento de anotar no mesmo bloco (issue
        // #274): os dois escoam juntos abaixo de 880. Fio entre eles para
        // não fundir duas ideias — ferramenta é o gesto, verbos são o tipo.
        left.push(kiri::vsep(t));
        left.push(tool_segment(ready, t));
        left.push(kiri::vsep(t));
        left.push(annot_segment(ready, t));
    }
    left
}

/// Ação transitória Voltar depois de um salto (F-NAV-01): nomeia a página de
/// origem e some sozinha. Clique e cursor não pegam foco; o mesmo comando está
/// no atalho, no ⋯ e nos botões voltar/avançar do mouse.
fn back_hint_pill<'a>(ready: &Ready, t: Tokens) -> Option<Element<'a, Message>> {
    let hint = ready.back_hint?;
    let body = kiri::text_style(kiri::TextKind::Body, false);
    let label = match t.lang {
        Lang::Pt => format!("Voltar p. {}", hint.origin),
        Lang::En => format!("Back to p. {}", hint.origin),
    };
    let icon: Element<'a, Message> = kiri::ori_icon("chevron-left", 14.0, t.accent);
    let pill = row![
        icon,
        text(label)
            .size(body.size)
            .line_height(body.line_height)
            .font(crate::font::inter(font::Weight::Medium))
            .color(t.ink),
    ]
    .spacing(4)
    .align_y(Alignment::Center);
    Some(
        mouse_area(
            container(pill)
                .height(Length::Fixed(28.0))
                .align_y(Alignment::Center)
                .padding(Padding::from([0, 10]))
                .style(kiri::pill_style(t)),
        )
        .on_press(Message::HistoryBack)
        .on_enter(Message::BackHintHover(true))
        .on_exit(Message::BackHintHover(false))
        .into(),
    )
}

/// Folga mínima entre o grupo de comandos e o fim da faixa quando a janela
/// não sustenta o grupo no eixo central. O deslocamento acompanha a sobra do
/// vão continuamente até zero — sem troca de regime, sem salto ao
/// redimensionar; no eixo completo o fim fica sobreposto na mesma linha.
const COMMAND_CENTER_GAP: f32 = 6.0;

/// Respiro horizontal da faixa de comandos, dos dois lados: o `Padding` do
/// desenho e a margem que o eixo do grupo desconta.
const COMMAND_ROW_PAD: f32 = 8.0;

/// Respiro entre os blocos do grupo de comandos: o `spacing` do `row` do
/// desenho, de cada lado do fio de 1 px que separa dois blocos.
const COMMAND_GROUP_GAP: f32 = 6.0;

/// Largura do grupo de comandos no frame corrente, nas mesmas geometrias que
/// o desenho usa (`ui::pager::spec`, `segmented::spec`, `fit::width_px`):
/// é o número de que o vão inicial contínuo precisa para pôr o grupo no eixo
/// e nunca encostar no fim, em qualquer largura. Sai do estado visível —
/// blocos que o frame não desenha (pílula Voltar fora de salto, verbos sem
/// seleção nem marcador) não entram; quando eles aparecem o grupo cresce em
/// volta do próprio centro e o vão recua junto, sem salto de regime.
fn command_group_budget(ready: &Ready, t: Tokens, metrics: kiri::Metrics) -> f32 {
    let seg = segmented::spec(SegVariant::Pill, crate::ui::Size::Regular, metrics);
    let track = 2.0 * seg.track_padding;
    let icon_item = seg.item;
    let icon = seg.icon;
    // Cada segmento-ícone do trilho Pill/Mark ocupa `item` (o miolo de
    // `centered(item, icon)`), não o ícone mais padding: o alvo é o campo
    // que o desenho dá a cada glifo.
    // Pager: campo dimensionado por dígitos (ou pelo maior rótulo, até
    // `LABEL_CHARS`), "/N", rótulo da página visível e o par ‹ ›.
    let pager_spec = crate::ui::pager::spec(metrics);
    let label_chars = ready.labels.longest_chars();
    let field = crate::ui::pager::field_width(ready.page_count().max(1), label_chars, &pager_spec);
    let mut pager = 2.0 * pager_spec.pill_h_pad + field + pager_spec.outer_gap + 2.0 * icon_item;
    pager += crate::fit::width_px(
        &format!("/{}", ready.page_count().max(1)),
        kiri::text_style(kiri::TextKind::Body, false).size,
    );
    if let Some(label) = ready.page_label(ready.visible) {
        pager += crate::fit::width_px(label, kiri::text_style(kiri::TextKind::Body, false).size);
    }
    // Zoom: três ícones e o percentual no pior caso exibível.
    let zoom_pct = format!("{}%", ready.zoom_percent().abs());
    let mut zoom = 3.0 * icon_item;
    zoom += crate::fit::width_px(
        &zoom_pct,
        kiri::text_style(kiri::TextKind::Body, false).size,
    ) + 12.0;
    // A pílula Voltar entra no pior caso do idioma corrente quando o frame
    // a desenha; o número sai do mesmo rótulo que `back_hint_pill` pinta.
    let back_label = match t.lang {
        Lang::Pt => "Voltar p. 9999",
        Lang::En => "Back to p. 9999",
    };
    let body = kiri::text_style(kiri::TextKind::Body, false);
    let back = 14.0 + 4.0 + crate::fit::width_px(back_label, body.size) * 1.06 + 20.0;
    let mut group = pager + zoom;
    let mut blocks = 2.0;
    // A pílula Voltar só entra com salto ativo na largura que a desenha
    // (`back_hint_visible` + `back_hint`): fora disso o frame não a pinta e
    // o eixo não reserva um vão para ela.
    if back_hint_visible(ready.viewport().width) && ready.back_hint.is_some() {
        group += back;
        blocks += 1.0;
    }
    if annot_row_visible(ready.viewport().width) {
        // Ferramenta: dois segmentos-ícone mais o trilho.
        group += 2.0 * icon_item;
        blocks += 1.0;
        // Anotar: seis amostras de 24 com o respiro da tira, mais os quatro
        // verbos quando o desenho os exibe (seleção viva ou marcador
        // ativo), com rótulo só na largura larga — o mesmo recorte de
        // `annot_segment`.
        let wide = ready.viewport().width >= 1280.0;
        let show_verbs =
            ready.selection_plain_text().is_some() || matches!(ready.tool, Tool::Mark { .. });
        let mut verbs = 6.0 * annot_swatch_target() + 8.0; // herdado + 5 cores
        if show_verbs {
            for label in [
                t.lang.pick("Destacar", "Highlight"),
                t.lang.pick("Sublinhar", "Underline"),
                t.lang.pick("Riscar", "Strikeout"),
                t.lang.pick("Nota", "Note"),
            ] {
                let mut verb = icon + 4.0 + 8.0 + 8.0;
                if wide {
                    verb += crate::fit::width_px(
                        label,
                        kiri::text_style(kiri::TextKind::Body, false).size,
                    ) * 1.06
                        + 4.0;
                }
                verbs += verb;
            }
        }
        group += verbs;
        blocks += 1.0;
    }
    // O trilho do pager, do zoom, da ferramenta e do anotar: o padding
    // horizontal de cada bloco de segmento (`track` já é os dois lados) e,
    // entre dois blocos, o fio de 1 do `vsep` com o respiro de uma linha nas
    // duas pontas — a mesma geometria que o `row` do desenho monta.
    let seams = blocks - 1.0;
    group + track * blocks + seams * (1.0 + 2.0 * COMMAND_GROUP_GAP)
}

/// Vão inicial de um grupo central na faixa, em px a partir do começo do
/// conteúdo: com folga, o centro do grupo cai no eixo da **janela** — não no
/// eixo do conteúdo, que no macOS fica 34 px à direita dele porque a margem
/// esquerda reserva os semáforos nativos (68) e a direita só 8. Ao apertar, o
/// vão recua junto, num regime só e sem degrau, até a folga mínima do vizinho
/// da frente; ali para, sem encostar nele nem sair pela margem.
///
/// `window` é a largura da janela; `frame`, as margens (esquerda, direita) da
/// faixa; `before`, o que vem antes do grupo mais o vão até ele; `group`, a
/// largura do grupo; `after`, o vizinho da frente sem o vão; `gap`, a folga
/// mínima dos dois lados.
fn centered_lead(
    window: f32,
    frame: (f32, f32),
    before: f32,
    group: f32,
    after: f32,
    gap: f32,
) -> f32 {
    let natural = window / 2.0 - frame.0 - before - group / 2.0;
    let spare = (window - frame.0 - frame.1) - before - after - group - gap;
    natural.min(spare.max(0.0)).max(0.0)
}

/// Medidas da faixa de abas centrada na barra: largura externa (com o respiro
/// das pontas), interna (o que a rolagem enxerga) e o deslocamento do eixo.
struct StripPlacement {
    outer: f32,
    inner: f32,
    shift: f32,
}

fn strip_placement(
    window: f32,
    frame: (f32, f32),
    lead_w: f32,
    trail_w: f32,
    widths: &[f32],
    gap: f32,
) -> StripPlacement {
    let side_pad = crate::ui::tab_strip::spec(kiri::Metrics::current()).side_pad;
    let content = crate::ui::tab_strip::content_width(widths);
    let max_outer = (window - frame.0 - frame.1 - lead_w - trail_w - 2.0 * gap).max(0.0);
    let outer = (content + 2.0 * side_pad).min(max_outer);
    let shift = centered_lead(window, frame, lead_w + gap, outer, trail_w, gap);
    let inner = (outer - 2.0 * side_pad).max(0.0);
    StripPlacement {
        outer,
        inner,
        shift,
    }
}

/// Largura externa do campo de busca no frame corrente: a moldura, o ícone,
/// os dois vãos da linha e o texto fixo, mais o `trailing` que `search_nav`
/// desenha quando há consulta. Derivar do desenho evita o orçamento fixo de
/// 206 px que, com hits, ficava ~70 px curto e deixava a faixa de abas cobrir a
/// busca.
fn search_nav_width(count: Option<&str>, has_hits: bool, metrics: kiri::Metrics) -> f32 {
    let Some(count) = count else {
        return 0.0;
    };
    let mut width = crate::fit::width_px_at(count, SEARCH_COUNT_SIZE, crate::fit::Weight::Regular);
    if has_hits {
        width += 2.0 * SEARCH_NAV_GAP + 2.0 * metrics.control;
    }
    width
}

pub(crate) fn search_field_width(ready: &Ready, t: Tokens, metrics: kiri::Metrics) -> f32 {
    let spec = crate::ui::field::spec();
    let base = spec.frame_padding.left
        + spec.frame_padding.right
        + spec.icon
        + 2.0 * spec.gap
        + SEARCH_INPUT_W;
    let count = search_count_text(&ready.search, ready.search_scanning(), t.lang);
    base + search_nav_width(count.as_deref(), !ready.search.hits().is_empty(), metrics)
}

/// Largura da ponta direita da barra: busca, separador de 1, botão ⋯ e o
/// aviso de versão quando existe (`right` tem 4 px entre os dois).
fn bar_trail_width(ready: &Ready, badge_w: f32, t: Tokens, metrics: kiri::Metrics) -> f32 {
    let right = metrics.button + if badge_w > 0.0 { 4.0 + badge_w } else { 0.0 };
    search_field_width(ready, t, metrics) + 1.0 + 2.0 * 6.0 + right
}

/// As pontas que a barra reserva: esquerda (Início/Abrir), direita
/// (busca/⋯) e o vão entre elas e a faixa. Início por cima das abas tem
/// outra ponta esquerda (só Abrir) e um vão de 4px.
fn strip_ends(tabs: &Tabs, t: Tokens) -> ((f32, f32), f32, f32, f32) {
    let metrics = kiri::Metrics::current();
    let (bar_left, bar_right) = bar_pad(metrics);
    let frame = (ROOT_PAD + bar_left, ROOT_PAD + bar_right);
    let badge_w = update_badge_width(t, &tabs.settings.update);
    if tabs.home().is_none() {
        let lead_w = 2.0 * metrics.button + 1.0 + 2.0 * 6.0;
        let trail_w = bar_trail_width(tabs.active(), badge_w, t, metrics);
        (frame, lead_w, trail_w, TAB_CENTER_GAP)
    } else {
        let gap = 4.0;
        let lead_w = metrics.button;
        let trail_w = metrics.button + if badge_w > 0.0 { gap + badge_w } else { 0.0 };
        (frame, lead_w, trail_w, gap)
    }
}

/// Entradas e geometria da faixa dentro da barra: o mesmo cálculo desenha
/// e rola, então o strip_follow nunca mede uma largura diferente da tela.
fn tabs_strip_layout(tabs: &Tabs, t: Tokens) -> (Vec<crate::tab_model::TabEntry>, StripPlacement) {
    let entries = crate::tab_model::ready_entries(tabs);
    let widths: Vec<f32> = entries.iter().map(tab_entry_width).collect();
    let (frame, lead_w, trail_w, gap) = strip_ends(tabs, t);
    let placement = strip_placement(
        tabs.active().viewport().width,
        frame,
        lead_w,
        trail_w,
        &widths,
        gap,
    );
    (entries, placement)
}

/// Largura interna (visível, sem o respiro das pontas) que a faixa tem na
/// barra para rolar a aba ativa.
pub(crate) fn strip_view_width(tabs: &Tabs, t: Tokens) -> f32 {
    tabs_strip_layout(tabs, t).1.inner
}

/// A faixa como camada no centro da barra, depois do que fica à esquerda.
fn centered_strip_layer<'a>(
    entries: &[crate::tab_model::TabEntry],
    offset: f32,
    placement: StripPlacement,
    lead_w: f32,
    gap: f32,
    t: Tokens,
) -> Element<'a, Message> {
    container(row![
        Space::new().width(Length::Fixed(lead_w + gap + placement.shift)),
        container(tab_strip_of(entries, placement.inner, offset, t))
            .width(Length::Fixed(placement.outer))
            .height(Length::Shrink),
    ])
    .width(Length::Fill)
    .height(Length::Fill)
    .align_y(Alignment::Center)
    .into()
}

fn command_row(ready: &Ready, t: Tokens) -> Element<'_, Message> {
    let center = row(command_row_left(ready, t))
        .spacing(COMMAND_GROUP_GAP)
        .align_y(Alignment::Center);
    // Fim da faixa: imprimir, páginas e o escudo de assinaturas.
    let tail = row![
        tip(
            t,
            bar_button(t, "print", false, Message::OpenPrintDialog),
            // D3: o atalho sai do `shortcut_hint` (Cmd no macOS, Ctrl no
            // resto) — o tooltip era o único "Cmd+P" hardcoded e lia errado
            // no Linux/Windows.
            format!(
                "{} ({})",
                t.lang.pick("Imprimir", "Print"),
                crate::session::shortcut_hint(&Message::OpenPrintDialog).unwrap_or("Ctrl+P")
            ),
            Position::Bottom,
        ),
        tip(
            t,
            bar_button(t, "pages", ready.pages_open, Message::TogglePages),
            t.lang.pick("Páginas", "Pages"),
            Position::Bottom,
        ),
        shield_toggle(ready, t),
    ]
    .spacing(4)
    .align_y(Alignment::Center);
    // O grupo de comandos fica no eixo da janela quando cabe (CLA-72, CLA-75):
    // à esquerda ele encostava na borda e deixava um vão morto entre ele e o
    // documento, que é centrado. Um regime só, em `stack!`: o fim fica fixo no
    // lado direito e o grupo entra com o vão de `centered_lead` — o centro
    // exato quando há folga e o centro da sobra quando a janela aperta, sem
    // corte binário, então o redimensionar não salta em largura nenhuma.
    let metrics = kiri::Metrics::current();
    let viewport_w = ready.viewport().width;
    let tail_w = 3.0 * metrics.button + 2.0 * 4.0;
    let budget = command_group_budget(ready, t, metrics);
    let shift = centered_lead(
        viewport_w,
        (ROOT_PAD + COMMAND_ROW_PAD, ROOT_PAD + COMMAND_ROW_PAD),
        0.0,
        budget,
        tail_w,
        COMMAND_CENTER_GAP,
    );
    let body: Element<'_, Message> = stack![
        container(row![Space::new().width(Length::Fixed(shift)), center])
            .width(Length::Fill)
            .height(Length::Fill)
            .align_y(Alignment::Center),
        container(tail)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::End)
            .align_y(Alignment::Center),
    ]
    .into();
    container(body)
        .width(Length::Fill)
        .height(Length::Fixed(command_row_height()))
        .padding(Padding::from([0.0, COMMAND_ROW_PAD]))
        .align_y(Alignment::Center)
        .style(move |_| container::Style {
            background: Some(Background::Color(t.chrome)),
            ..container::Style::default()
        })
        .into()
}

/// Página do rodapé. A busca move `visible` (`search_step`), então o texto sai
/// do mesmo estado que os chevrons ‹ › movem: o rodapé não pode anunciar uma
/// página enquanto o hit atual está em outra.
pub(crate) fn status_page_text(ready: &Ready, t: Tokens) -> String {
    format!(
        "{} {} {} {}",
        t.lang.pick("Página", "Page"),
        ready.visible.index() + 1,
        t.lang.pick("de", "of"),
        ready.page_count().max(1)
    )
}

/// Selo da assinatura na barra de estado: a pior verificação vence, como no dot
/// do escudo — a barra não pode dizer "válida" enquanto o painel mostra uma
/// linha em atenção. É o texto que o modo foco não pode esconder quando carrega
/// falha (issue #153).
pub(crate) fn signature_badge(ready: &Ready, t: Tokens) -> (&'static str, Color) {
    match &ready.signatures {
        Signatures::Pending(presence) => match presence {
            SignaturePresence::Indicated => (t.lang.pick("ASSINATURA", "SIGNATURE"), t.muted),
            SignaturePresence::NoneDetected => {
                (t.lang.pick("NENHUMA DETECTADA", "NONE DETECTED"), t.muted)
            }
            SignaturePresence::Unavailable => {
                (t.lang.pick("DETECÇÃO FALHOU", "DETECTION FAILED"), t.warn)
            }
        },
        Signatures::Verifying(_) => (t.lang.pick("VERIFICANDO", "CHECKING"), t.muted),
        Signatures::Unreadable { .. } => (t.lang.pick("ILEGÍVEL", "UNREADABLE"), t.warn),
        Signatures::Read(analysis) if analysis.signatures.is_empty() => {
            (t.lang.pick("SEM ASSINATURA", "UNSIGNED"), t.muted)
        }
        Signatures::Read(analysis) => {
            let worst = analysis
                .signatures
                .iter()
                .flat_map(|s| sig_rows(s, t.lang).map(|r| r.severity))
                .max()
                .unwrap_or(CheckSeverity::Passed);
            let label = match worst {
                CheckSeverity::Passed => t.lang.pick("VÁLIDA", "VALID"),
                CheckSeverity::Attention => t.lang.pick("ATENÇÃO", "ATTENTION"),
                CheckSeverity::Failure => t.lang.pick("FALHA", "FAILURE"),
            };
            (label, kiri::check_color(t, worst))
        }
    }
}

/// Barra de estado do rodapé: onde o leitor está (página, zoom, tamanho da
/// folha), se o arquivo está assinado e o que está selecionado. Existe porque a
/// faixa de comandos não mostra página e zoom como texto e porque a assinatura
/// não deve depender de abrir o painel: os fatos cabem numa linha de 10 px sob o
/// painel, sem competir com o papel.
fn status_bar(ready: &Ready, t: Tokens) -> Element<'_, Message> {
    let muted = |content: String| styled(content, kiri::TextKind::Footnote, false, t.muted);
    let page = styled(
        status_page_text(ready, t),
        kiri::TextKind::Subheadline,
        true,
        t.ink,
    );
    let media = ready.media(ready.visible);
    let left = row![
        page,
        muted(format!("· {}%", ready.zoom_percent())),
        muted(format!(
            "{} × {} pt",
            media.width.round() as i32,
            media.height.round() as i32
        )),
    ]
    .spacing(5)
    .align_y(Alignment::Center);
    let (label, color) = signature_badge(ready, t);
    let badge = container(styled(
        label.to_string(),
        kiri::TextKind::Footnote,
        true,
        color,
    ))
    .padding(Padding::from([1, 6]))
    .style(move |_| container::Style {
        border: Border {
            color,
            width: 1.0,
            radius: 3.0.into(),
        },
        ..container::Style::default()
    });
    // Seleção: o contador é o que `annotate_selection` exige. Sem seleção a
    // barra diz que não há marcação, não "zero caracteres". Com o marcador
    // ligado o fato é outro — o gesto já marca — então a barra diz a
    // ferramenta ativa em vez de "nenhuma" (issue #274): quem está
    // marcando em um gesto não pode olhar para "nenhuma" e achar que não
    // está marcando.
    let selection = match ready.selection_plain_text() {
        Some(text) => selection_count_text(text.chars().count(), t.lang),
        None => match ready.tool {
            Tool::Mark { kind } => format!(
                "{}: {} ({})",
                t.lang.pick("Marcador", "Marker"),
                annot_kind_verb(kind, t.lang),
                t.lang.pick("Esc volta", "Esc exits")
            ),
            Tool::Select => format!(
                "{}: {}",
                t.lang.pick("Marcação", "Markup"),
                t.lang.pick("nenhuma", "none")
            ),
        },
    };
    let content = row![
        left,
        Space::new().width(Length::Fill),
        row![
            badge,
            styled(selection, kiri::TextKind::Footnote, false, t.muted)
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    ]
    .spacing(12)
    .align_y(Alignment::Center);
    container(content)
        .width(Length::Fill)
        .height(Length::Fixed(kiri::STATUS_HEIGHT))
        .padding(Padding::from([0, 8]))
        .align_y(Alignment::Center)
        .style(move |_| container::Style {
            background: Some(Background::Color(t.chrome)),
            ..container::Style::default()
        })
        .into()
}

/// Barra única Kiri (`Session::Ready`): abrir │ pílula do documento │ busca e
/// painéis │ ⋯. O pager, o zoom e o marcar vivem na faixa de comandos
/// (`command_row`), logo abaixo.
/// Folga mínima da pílula da aba para os controles vizinhos quando ela está
/// no eixo da janela. O nome é orçado por largura medida (`fit::fit`,
/// `TAB_NAME_MAX` = 200 px, #287), então a pílula inteira fica em ~262 px
/// (dot, nome, ×, paddings). Abaixo da largura que sustenta o eixo, o vão
/// inicial é limitado continuamente pela folga real — sem corte binário.
const TAB_CENTER_GAP: f32 = 6.0;

/// Respiro entre os itens da linha da pílula da aba (dot, nome, ×).
const DOC_ROW_GAP: f32 = 4.0;

/// O dot das marcas sujas na pílula: o lado que a linha desenha e que o
/// orçamento cobra.
const TAB_DOT: f32 = 6.0;

/// Largura da pílula da aba no frame corrente: o nome medido (já cortado em
/// `TAB_NAME_MAX` por `fit::fit`), o dot quando as marcas estão sujas, o ×
/// medido, os respiros entre os itens e os paddings da pílula. É a largura que
/// o desenho dá à pílula — nem o teto de 200 px para um nome curto, nem a soma
/// sem o dot quando ele está na tela — para o vão inicial pôr o eixo exato
/// quando cabe.
fn pill_fixed_width(ready: &Ready) -> f32 {
    let body = kiri::text_style(kiri::TextKind::Body, false);
    let mut fixed = if ready.marks_dirty() { TAB_DOT } else { 0.0 };
    let items = if ready.marks_dirty() { 3.0 } else { 2.0 };
    // ×: glifo de 13 px mais o miolo do botão [4, 6].
    fixed += crate::fit::width_px("×", body.size) + 12.0;
    // O respiro entre os itens da linha (`DOC_ROW_GAP`), um vão a menos que o
    // número de itens.
    fixed += DOC_ROW_GAP * (items - 1.0);
    // Paddings da pílula: saem do papel da barra (`ui::tab::spec`), não de um
    // literal. Os 2 px a mais vêm da conta original, que presumia moldura de
    // 1 px dos dois lados; a pílula nunca desenhou fio (`ui::tab::style` tem
    // `border.width` zero, e o `tab_pill_style` do `kiri` também não declarava
    // largura). Ficam porque o orçamento é o do desenho de hoje — tirá-los
    // move a folga do eixo em 1 px, e isso é outro PR, com medida.
    let pad = crate::ui::tab::spec(crate::ui::tab::Placement::Bar).pad;
    fixed += pad.left + pad.right + 2.0;
    fixed
}

fn doc_pill_budget(ready: &Ready, label: &str) -> f32 {
    let active = crate::ui::tab::Surface::Active;
    crate::ui::tab::label_width(label, active) + pill_fixed_width(ready)
}

fn tab_pill_budget(ready: &Ready, _metrics: kiri::Metrics) -> f32 {
    let name = ready
        .source
        .path()
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let label = crate::ui::tab::fit_label(&name, crate::ui::tab::Surface::Active);
    doc_pill_budget(ready, &label)
}

/// Rótulo e largura da pílula de um documento só, encurtando o nome quando a
/// busca com hits não deixa a pílula inteira caber antes do campo.
fn single_doc_pill(ready: &Ready, name: &str, available: f32) -> (String, f32) {
    let surface = crate::ui::tab::Surface::Active;
    let label = crate::ui::tab::fit_label(name, surface);
    let budget = doc_pill_budget(ready, &label);
    if budget <= available {
        return (label, budget);
    }
    let label_budget = (available - pill_fixed_width(ready)).max(0.0);
    let label = crate::ui::tab::fit_label_to(name, surface, label_budget);
    let budget = doc_pill_budget(ready, &label);
    (label, budget)
}

fn topbar(session: &Session, t: Tokens) -> Element<'_, Message> {
    // Com o Início por cima das abas, a barra é a da tela inicial.
    let doc = match session {
        Session::Ready(ready) if ready.home().is_none() => Some(ready),
        _ => None,
    };
    if let Some(ready) = doc {
        let body = kiri::text_style(kiri::TextKind::Body, false);
        // Aba do documento na barra: dot (marcas da sessão ainda não salvas) +
        // nome do arquivo com elipse no meio + × de fechar. É a aba ativa na
        // linguagem da faixa de abas — mesma superfície, mesmo raio, mesma
        // altura de pílula (`ui::tab`) —, então com um documento só o
        // leitor já vê que o PDF aberto é uma aba, sem a faixa entrar e sem
        // custar altura de chrome. A faixa de verdade continua a partir de dois
        // documentos; aqui nada muda em `chrome_rows`.
        let name = ready
            .source
            .path()
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let metrics = kiri::Metrics::current();
        let unified = metrics.unified_title();
        let (bar_left, bar_right) = bar_pad(metrics);
        let frame = (ROOT_PAD + bar_left, ROOT_PAD + bar_right);
        let lead_w = 2.0 * metrics.button + 1.0 + 2.0 * 6.0;
        let badge_w = update_badge_width(t, &session.settings().update);
        let trail_w = bar_trail_width(ready, badge_w, t, metrics);
        // Com um documento só, a pílula cede largura do rótulo antes de
        // encostar na busca quando o campo cresce com hits.
        let available =
            (ready.viewport().width - frame.0 - frame.1 - lead_w - trail_w - 2.0 * TAB_CENTER_GAP)
                .max(0.0);
        let name_surface = crate::ui::tab::Surface::Active;
        let name_style = crate::ui::tab::label_style(name_surface);
        let (pill_label, budget) = single_doc_pill(ready, &name, available);
        let mut doc_row = row![].spacing(DOC_ROW_GAP).align_y(Alignment::Center);
        if ready.marks_dirty() {
            doc_row = doc_row.push(
                container(Space::new().width(Length::Fixed(TAB_DOT)))
                    .width(Length::Fixed(TAB_DOT))
                    .height(Length::Fixed(TAB_DOT))
                    .style(kiri::bar_dot_style(t)),
            );
        }
        // O nome da aba ativa é 600 na faixa e aqui: a pílula da barra é a
        // mesma aba, então o peso vem do papel (`ui::tab::label_style`), não de
        // um `true` local.
        doc_row = doc_row.push(tip(
            t,
            text(pill_label)
                .size(name_style.size)
                .line_height(name_style.line_height)
                .font(name_style.font())
                .color(t.ink),
            identity_tip(ready.source.path()),
            Position::Bottom,
        ));
        // Fechar a aba da barra é `CloseTab` como na faixa: com uma aba só ele
        // cai em `close_document` (com o aviso de marcações sujas), e com mais
        // de uma fecha esta e a janela segue nas outras.
        doc_row = doc_row.push(tip(
            t,
            button(
                text("×")
                    .size(body.size)
                    .line_height(body.line_height)
                    .color(t.muted),
            )
            .padding(Padding::from([4, 6]))
            .style(kiri::ibtn_style(t, false))
            .on_press(Message::CloseTab(ready.active_index())),
            if cfg!(target_os = "macos") {
                t.lang.pick("Fechar aba (Cmd+W)", "Close tab (Cmd+W)")
            } else {
                t.lang.pick("Fechar aba (Ctrl+W)", "Close tab (Ctrl+W)")
            },
            Position::Bottom,
        ));
        // Padding da pílula: 1 de moldura em cima, à direita e embaixo (o
        // hover do × não encosta na borda, como na faixa de abas) e 9 à
        // esquerda, o mesmo inset do nome na faixa (1 + 8): antes o nome
        // nascia a 1 px do canto arredondado e parecia cortado. O × leva
        // [4, 6] para medir os 24 da caixa (26 − 2 de moldura): com [2, 5] o
        // conteúdo media 20 e a linha ficava 2 px acima do centro da pílula.
        let doc_pill = crate::ui::tab::tab(t, doc_row)
            .placement(crate::ui::tab::Placement::Bar)
            .active(true)
            .view();
        // Busca (zona final, spec §5): campo próprio, 24 de altura, raio
        // pílula. A navegação (contador + ‹ ›) fica dentro do campo.
        let search = crate::ui::field::search_field(
            t,
            ready.search.query(),
            t.lang.pick("Buscar no documento...", "Find in document..."),
        )
        .id(search_input_id())
        .on_input(Message::SearchChanged)
        .on_submit(Message::SearchSubmit)
        .tone(crate::ui::button::Tone::Accent)
        .tip(if cfg!(target_os = "macos") {
            t.lang
                .pick("Buscar no documento (Cmd+F)", "Find in document (Cmd+F)")
        } else {
            t.lang
                .pick("Buscar no documento (Ctrl+F)", "Find in document (Ctrl+F)")
        })
        .trailing(search_nav(ready, t))
        .width(Length::Fixed(SEARCH_INPUT_W))
        .view();

        // O fim da barra é o que sobrou do chrome depois que os painéis
        // desceram para a faixa de comandos: o aviso de versão e o ⋯.
        let mut right = row![].spacing(4).align_y(Alignment::Center);
        if let Some(badge) = update_badge(t, &session.settings().update) {
            right = right.push(badge);
        }
        // O anel de foco vem do estado (`dots_focus`): aceso da abertura até
        // o Esc que fecha, nunca do próprio botão.
        right = right.push(tip(
            t,
            crate::ui::button::bar(t, "more")
                .selected(ready.overflow_open)
                .focus(ready.dots_focus)
                .on_press(Message::ToggleOverflow)
                .view(),
            t.lang.pick("Mais opções", "More options"),
            Position::Bottom,
        ));

        // Três zonas (spec §5): início (Início, Abrir), centro (o grupo de abas,
        // centrado como a faixa de comandos), fim (busca, versão, ⋯). Página,
        // zoom, marcar e os dois painéis desceram para a faixa de comandos
        // (`command_row`).
        let lead = row![
            home_button(t, Message::GoHome),
            open_button(t),
            kiri::vsep(t)
        ]
        .spacing(6)
        .align_y(Alignment::Center);
        let trail = row![search, kiri::vsep(t), right]
            .spacing(6)
            .align_y(Alignment::Center);
        // A pílula da aba é o grupo de abas com um documento só: fica no centro
        // da janela em vez de encostada no botão Abrir (CLA-73). Um regime só:
        // Início/Abrir e busca/⋯ fixos nas pontas, e a pílula entra com um vão
        // inicial contínuo — o eixo exato quando há folga dos dois lados e, ao
        // apertar, o centro do vão que sobra, até as sobras irem a zero sem
        // encostar em nenhum dos dois. Sem corte binário, redimensionar não
        // salta em largura nenhuma.
        // O vão entre o início e o fim é a sobra real do eixo da janela: centro
        // exato em janela larga, e o centro dessa sobra ao apertar — a sobra
        // integral dos dois lados juntos, com a folga mínima, até zero, sem
        // corte binário e sem salto ao redimensionar. O eixo sai do
        // `centered_lead` contra a janela, não contra o conteúdo: a margem
        // esquerda reserva os semáforos nativos no macOS.
        let shift = centered_lead(
            ready.viewport().width,
            frame,
            lead_w + TAB_CENTER_GAP,
            budget,
            trail_w,
            TAB_CENTER_GAP,
        );
        // Centro da barra: a faixa de abas quando ela aparece (2+ documentos,
        // Início ou Ajustes) e a pílula do documento só quando há um documento
        // só. As duas ocupam o mesmo eixo, entre o início e o fim.
        let center: Element<'_, Message> = if ready.strip_visible() {
            let (entries, placement) = tabs_strip_layout(ready, t);
            centered_strip_layer(
                &entries,
                ready.strip_offset(),
                placement,
                lead_w,
                TAB_CENTER_GAP,
                t,
            )
        } else {
            container(row![
                Space::new().width(Length::Fixed(lead_w + TAB_CENTER_GAP + shift)),
                doc_pill
            ])
            .width(Length::Fill)
            .height(Length::Fill)
            .align_y(Alignment::Center)
            .into()
        };
        let bar: Element<'_, Message> = stack![
            container(row![lead, drag_band(), trail])
                .width(Length::Fill)
                .height(Length::Fill)
                .align_y(Alignment::Center),
            center,
        ]
        .into();
        let _ = unified;

        return toolbar_frame(t, bar);
    }

    // Tela inicial (vazia ou por cima das abas) não precisa de home;
    // erro/carregando usam para voltar.
    let mut items: Vec<Element<'_, Message>> = Vec::new();
    if matches!(session, Session::Loading { .. } | Session::Failed { .. }) {
        items.push(home_button(t, Message::Close));
    }
    items.push(open_button(t));
    if matches!(session, Session::Empty(_) | Session::Ready(_)) {
        items.push(drag_band());
        if let Some(badge) = update_badge(t, &session.settings().update) {
            items.push(badge);
        }
        items.push(settings_button(t, session.settings().open));
    }
    let base: Element<'_, Message> = container(row(items).spacing(4).align_y(Alignment::Center))
        .width(Length::Fill)
        .height(Length::Fill)
        .align_y(Alignment::Center)
        .into();
    if !crate::tab_model::strip_visible(session) {
        return toolbar_frame(t, base);
    }
    if let Session::Ready(tabs) = session {
        let (entries, placement) = tabs_strip_layout(tabs, t);
        let (_, lead_w, _, gap) = strip_ends(tabs, t);
        let overlay =
            centered_strip_layer(&entries, tabs.strip_offset(), placement, lead_w, gap, t);
        return toolbar_frame(t, stack![base, overlay].into());
    }
    let entries = crate::tab_model::entries(session);
    let widths: Vec<f32> = entries.iter().map(tab_entry_width).collect();
    let offset = 0.0;
    let window = match session {
        Session::Empty(empty) if empty.window_width > 0.0 => empty.window_width,
        _ => MIN_WINDOW_WIDTH,
    };
    let metrics = kiri::Metrics::current();
    let (bar_left, bar_right) = bar_pad(metrics);
    let frame = (ROOT_PAD + bar_left, ROOT_PAD + bar_right);
    let gap = 4.0;
    let lead_w = metrics.button;
    let badge_w = update_badge_width(t, &session.settings().update);
    let trail_w = metrics.button + if badge_w > 0.0 { gap + badge_w } else { 0.0 };
    let placement = strip_placement(window, frame, lead_w, trail_w, &widths, gap);
    let overlay = centered_strip_layer(&entries, offset, placement, lead_w, gap, t);
    toolbar_frame(t, stack![base, overlay].into())
}

/// Centro da janela, para as camadas modais que não ancoram.
const MODAL_CENTER: (Alignment, Alignment) = (Alignment::Center, Alignment::Center);

/// Topo da paleta (Spotlight/VSCode), 64 px abaixo da borda — fora da escala do
/// `kiri`, que para em `S24`.
const PALETTE_TOP: f32 = 64.0;

/// Camada modal: o fundo escurece e fecha no clique (`cancel`); o cartão engole
/// o clique (`PrintNop` é no-op), então nada atravessa para o documento atrás.
/// `align` e `padding` põem o cartão onde o componente pede — centro, canto ou
/// ancorado num ponto da folha.
fn modal_layer<'a>(
    card: impl Into<Element<'a, Message>>,
    cancel: Message,
    align: (Alignment, Alignment),
    padding: Padding,
) -> Element<'a, Message> {
    let dim = container(Space::new().width(Length::Fill))
        .width(Length::Fill)
        .height(Length::Fill)
        .style(|_| container::Style {
            background: Some(Background::Color(kiri::scrim())),
            ..container::Style::default()
        });
    let card = container(mouse_area(card).on_press(Message::PrintNop))
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(align.0)
        .align_y(align.1)
        .padding(padding);
    stack![mouse_area(dim).on_press(cancel), card].into()
}

/// Modal centrado na janela — o caso comum das camadas sobre o documento.
fn modal_centered<'a>(
    card: impl Into<Element<'a, Message>>,
    cancel: Message,
) -> Element<'a, Message> {
    modal_layer(card, cancel, MODAL_CENTER, Padding::ZERO)
}

/// Camada do menu ⋯: fundo fecha ao clicar, menu no canto.
fn overflow_layer(tabs: &Tabs, t: Tokens) -> Element<'_, Message> {
    // Abaixo do chrome inteiro: barra, progresso e faixa de abas quando há.
    let top = panel_top(tabs.home().is_none());
    modal_layer(
        overflow_menu(tabs, t),
        Message::ToggleOverflow,
        (Alignment::End, Alignment::Start),
        Padding {
            top,
            right: kiri::spacing(kiri::Spacing::S8),
            bottom: 0.0,
            left: 0.0,
        },
    )
}

/// Menu ⋯ (#42): a lista vem de `Ready::menu_entries`, a mesma que o teclado
/// percorre — vista e cursor não podem divergir. Padrão shadcn: grupo com
/// rótulo e fio entre grupos, ícone Ori antes do rótulo, atalho à direita,
/// submenu nos recentes e o tema num segmentado.
fn overflow_menu(tabs: &Tabs, t: Tokens) -> Element<'_, Message> {
    let entries = tabs.menu_entries(tabs.settings.theme_pref, tabs.focus_active());
    let cursor = tabs.menu_cursor();
    let mut items = column![].spacing(2).width(Length::Fill);
    let mut opened = false;
    for (index, entry) in entries.into_iter().enumerate() {
        let focus = cursor == Some(index);
        match entry {
            MenuEntry::Group(label) => {
                if opened {
                    items = items.push(kiri::menu_separator(t));
                }
                items = items.push(kiri::menu_group_label(t, label));
                opened = true;
            }
            MenuEntry::Command(cmd) => items = items.push(menu_row(t, cmd, focus)),
            MenuEntry::Recents { open } => items = items.push(menu_recents(t, open, focus)),
            MenuEntry::Recent(path) => {
                items = items.push(menu_recent(t, recent_label(&path), &path, focus))
            }
            MenuEntry::Theme(pref) => items = items.push(menu_theme(t, pref)),
        }
    }
    // Teto com a janela: 600 cobre o menu cheio (561 medidos com os recentes
    // abertos), mas numa janela mais baixa o cartão encolhe até a margem em
    // vez de passar da borda.
    let top = panel_top(tabs.home().is_none());
    let max_h = (tabs.viewport().height - top - MENU_BOTTOM_MARGIN).clamp(1.0, MENU_MAX_H);
    container(scrollable(items))
        .width(Length::Fixed(300.0))
        // Altura máxima com rolagem interna: com muitos recentes o menu
        // nunca deixa item fora da tela.
        .max_height(max_h)
        .padding(6)
        .style(crate::ui::card::style(t, crate::ui::card::Surface::Menu))
        .into()
}

/// Altura máxima do menu ⋯ antes de rolar por dentro. Cobre o menu com os
/// recentes abertos (561 px medidos), para que abrir o submenu não esconda
/// o segmentado de tema atrás de uma rolagem. É teto, não valor: o cartão
/// usa o menor entre ele e a janela menos a margem.
const MENU_MAX_H: f32 = 600.0;
/// Respiro entre o cartão do ⋯ e a borda inferior da janela, espelhando os
/// 8 px da direita.
const MENU_BOTTOM_MARGIN: f32 = 8.0;

/// Rótulo de recente no menu: `pasta/arquivo.pdf` (como o cartão da tela
/// vazia, numa linha só), com elipse no meio se passar de 30.
fn recent_label(path: &std::path::Path) -> String {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string());
    let full = match path.parent().and_then(|p| p.file_name()) {
        Some(parent) => format!("{}/{}", parent.to_string_lossy(), name),
        None => name,
    };
    middle_truncate(&full, 30)
}

/// Linha de ação do menu. O desenho vem de [`crate::ui::menu`], a mesma linha
/// que o catálogo mostra: ícone de 16, gap 8, rótulo 12/15 e atalho em `muted`
/// à direita. Sem ícone a linha recua até o rótulo das demais; sem mensagem
/// nasce morta, em `faint` e sem cursor.
fn menu_row(t: Tokens, cmd: MenuCommand, focus: bool) -> Element<'static, Message> {
    let hint = cmd.message.as_ref().and_then(crate::session::shortcut_hint);
    let mut row = crate::ui::menu::row(t, cmd.label)
        .selected(cmd.selected)
        .destructive(cmd.destructive)
        .focus(focus)
        .on_press_maybe(cmd.message);
    if let Some(icon) = cmd.icon {
        row = row.icon(icon);
    }
    if let Some(hint) = hint {
        row = row.hint(hint);
    }
    row.view()
}

/// Sub-trigger Recentes: a linha abre e fecha a lista, e o chevron à direita
/// diz em que estado ela está (padrão `DropdownMenuSubTrigger`).
fn menu_recents(t: Tokens, open: bool, focus: bool) -> Element<'static, Message> {
    crate::ui::menu::row(t, t.lang.pick("Recentes", "Recent"))
        .icon("recent")
        .trailing(if open {
            "chevron-down"
        } else {
            "chevron-right"
        })
        .focus(focus)
        .on_press(Message::ToggleRecents)
        .view()
}

/// Filho do submenu: documento recente, sem ícone. O componente recua a linha
/// até o rótulo das demais para ela ler como filho, não como comando.
fn menu_recent(
    t: Tokens,
    label: String,
    path: &std::path::Path,
    focus: bool,
) -> Element<'static, Message> {
    crate::ui::menu::row(t, label)
        .focus(focus)
        .on_press(Message::OpenRecent(path.to_path_buf()))
        .view()
}

/// Sistema/Claro/Escuro num segmentado (o "Device/iPad" da referência): o
/// controle do Kiri no trilho do menu, com o vigente em pílula.
/// O ícone carrega a palavra no tooltip: sem rótulo o
/// segmentado economiza 3 × ~40 px de texto, mas "sistema" não tem desenho
/// óbvio, então a dica é o que mantém o significado.
/// Só mouse nesta versão (CLA-84): o cursor do teclado pula o controle;
/// o painel de Configurações oferece os três modos por teclado.
fn menu_theme(t: Tokens, pref: ThemePref) -> Element<'static, Message> {
    let item = |icon: &'static str, label: &'static str, value: ThemePref| {
        SegmentItem::icon(icon)
            .selected(pref == value)
            .tooltip(label)
            .on_press(Message::SetTheme(value))
    };
    container(
        segmented(
            t,
            SegVariant::Track,
            vec![
                item(
                    "system",
                    t.lang.pick("Sistema", "System"),
                    ThemePref::System,
                ),
                item("sun", t.lang.pick("Claro", "Light"), ThemePref::Light),
                item("moon", t.lang.pick("Escuro", "Dark"), ThemePref::Dark),
            ],
        )
        .width(SegWidth::Fill)
        .view(),
    )
    .padding(Padding::from([4, 4]))
    .into()
}

/// Painel de impressão (spec §4): folha com padding 20, prévia à esquerda e
/// configuração à direita. O cartão encolhe até caber na janela e a prévia é
/// a primeira a ceder espaço — o rodapé e os controles nunca saem da tela.
const PRINT_CARD_W: f32 = 860.0;
const PRINT_CARD_MIN_W: f32 = 520.0;
const PRINT_CARD_PAD: f32 = 20.0;
/// Respiro entre a prévia e os controles, e entre grupos de campos.
const PRINT_GAP: f32 = 18.0;
/// Margem entre o cartão e a borda do painel do documento.
const PRINT_MARGIN: f32 = 16.0;
/// Altura do cartão que não é corpo: padding 2×20, cabeçalho 46, respiro
/// acima e abaixo do corpo 2×18, rodapé 58 e banner de erro 16 — o banner
/// entra no orçamento para o erro não espremer a prévia quando aparece.
const PRINT_CHROME_H: f32 = 196.0;
/// Setas da prévia mais o rótulo e o respiro até a mesa.
const PRINT_PAGER_H: f32 = 62.0;
const PRINT_PAGE_MAX_W: f32 = 320.0;
const PRINT_PAGE_MAX_H: f32 = 420.0;
/// Piso de utilidade da folha: abaixo disto a miniatura não deixa reconhecer a
/// página e só rouba largura do formulário, então a coluna da prévia sai.
const PRINT_PREVIEW_MIN_W: f32 = 180.0;
/// Piso do corpo em janelas baixas: abaixo dele os ajustes rolam.
const PRINT_BODY_MIN_H: f32 = 180.0;
/// Borda da mesa em volta da folha da prévia.
const PRINT_PREVIEW_INSET: f32 = 12.0;
/// Abaixo desta largura o formulário não cabe ao lado da prévia.
const PRINT_CONTROLS_MIN_W: f32 = 288.0;
/// Altura dos controles (rótulos, campos, segmentados, resumo, marcações).
/// Define o corpo quando ele é o mais alto da linha: janelas mais baixas rolam
/// os controles em vez de cortá-los.
const PRINT_CONTROLS_H: f32 = 470.0;

/// Geometria do painel orçada a partir do painel do documento.
#[derive(Debug, Clone, Copy, PartialEq)]
struct PrintLayout {
    card_w: f32,
    /// Folha da prévia em px (0 quando a prévia sai de cena).
    page_w: f32,
    page_h: f32,
    /// Altura disponível para o corpo do cartão.
    body_h: f32,
    preview: bool,
}

/// Linha «Aberto em …»: 14 px de texto mais o respiro da coluna do cartão.
const PRINT_TEMP_ROW_H: f32 = 18.0 + PRINT_GAP;
/// Faixa do banner de erro: ícone de 14 px, `Padding::from([8, 10])` e o fio de
/// 1 px dos dois lados, mais o respiro da coluna.
const PRINT_BANNER_H: f32 = 14.0 + 2.0 * 8.0 + 2.0 + PRINT_GAP;

fn print_layout(viewport: Viewport, aspect: f32, chrome_extra: f32) -> PrintLayout {
    let card_w = (viewport.width - 2.0 * PRINT_MARGIN).clamp(PRINT_CARD_MIN_W, PRINT_CARD_W);
    let inner_w = card_w - 2.0 * PRINT_CARD_PAD;
    // Espaço que a janela oferece ao corpo. Não é o corpo: uma janela alta não
    // deve esticar o cartão além do conteúdo.
    let available = (viewport.height - 2.0 * PRINT_MARGIN - PRINT_CHROME_H - chrome_extra)
        .max(PRINT_BODY_MIN_H);
    let aspect = if aspect.is_finite() {
        aspect.clamp(0.3, 3.0)
    } else {
        0.707
    };
    let room_w = inner_w - PRINT_GAP - PRINT_CONTROLS_MIN_W - 2.0 * PRINT_PREVIEW_INSET;
    let room_h = (available - PRINT_PAGER_H).max(0.0);
    let page_w = PRINT_PAGE_MAX_W
        .min(room_w)
        .min(room_h * aspect)
        .min(PRINT_PAGE_MAX_H * aspect);
    let preview = page_w >= PRINT_PREVIEW_MIN_W;
    let (page_w, page_h) = if preview {
        (page_w, (page_w / aspect).min(PRINT_PAGE_MAX_H))
    } else {
        (0.0, 0.0)
    };
    // O corpo vale o conteúdo — a maior coluna da linha, prévia com pager ou
    // ajustes — e nunca mais que o espaço que a janela dá.
    let content_h = if preview {
        PRINT_CONTROLS_H.max(page_h + PRINT_PAGER_H)
    } else {
        PRINT_CONTROLS_H
    };
    PrintLayout {
        card_w,
        page_w,
        page_h,
        body_h: available.min(content_h),
        preview,
    }
}

/// Modal de impressão: fundo fecha ao clicar, cartão captura sem efeito —
/// nada atravessa para o documento atrás.
fn print_layer<'a>(ready: &'a Ready, dialog: &'a PrintDialog, t: Tokens) -> Element<'a, Message> {
    let layer = modal_centered(print_card(ready, dialog, t), Message::ClosePrintDialog);
    // O aviso do temporário mora na mesma pilha do diálogo, e por cima dele:
    // a geometria do cartão de impressão não muda com o aviso aberto (#145).
    if dialog.confirm_temp_file {
        stack![layer, print_temp_file_layer(t)].into()
    } else {
        layer
    }
}

fn print_card<'a>(ready: &'a Ready, dialog: &'a PrintDialog, t: Tokens) -> Element<'a, Message> {
    let count = ready.page_count();
    let current = ready.visible;
    let pages = dialog.preview_pages(count, current);
    let at = dialog.preview.min(pages.len().saturating_sub(1));
    let media = ready.media(pages.get(at).copied().unwrap_or(current));
    let selection = dialog.selection(count, current);
    let range_error = selection.as_ref().err().cloned();
    // Intervalo inválido fala na linha do próprio intervalo; o banner do rodapé
    // fica para a falha do envio (impressora, spooler), que não tem outro lugar.
    let banner = if range_error.is_some() {
        None
    } else {
        dialog.error.clone()
    };
    // Banner e caminho moram dentro do cartão: entram no orçamento do chrome,
    // senão o cartão passa da janela baixa quando os dois aparecem juntos
    // (envio falhou depois de «Abrir PDF» ter aberto).
    let mut chrome_extra = 0.0;
    if banner.is_some() {
        chrome_extra += PRINT_BANNER_H;
    }
    if dialog.opened_temp_file.is_some() {
        chrome_extra += PRINT_TEMP_ROW_H;
    }
    let layout = print_layout(
        ready.viewport(),
        media.width / media.height.max(0.01),
        chrome_extra,
    );

    let header = row![
        column![
            styled(
                t.lang.pick("Imprimir", "Print"),
                kiri::TextKind::Title3,
                true,
                t.ink
            ),
            styled(
                format!(
                    "{} · {} {}",
                    // O cabeçalho do diálogo corta como a aba: o nome inteiro
                    // empurra o "· N páginas" para a linha de baixo numa janela
                    // estreita.
                    crate::ui::tab::fit_label(
                        &short_name(ready.source.path()),
                        crate::ui::tab::Surface::Rest
                    ),
                    count,
                    t.lang.pick("páginas", "pages")
                ),
                kiri::TextKind::Callout,
                false,
                t.muted
            ),
        ]
        .spacing(2),
        Space::new().width(Length::Fill),
        button(kiri::ori_icon(
            "x",
            kiri::Metrics::current().icon(),
            t.muted
        ))
        .padding(Padding::from([6, 6]))
        .style(kiri::ibtn_style(t, false))
        .on_press_maybe((!dialog.busy).then_some(Message::ClosePrintDialog)),
    ]
    .align_y(Alignment::Start);

    let controls = print_controls(
        dialog,
        count,
        pages.len(),
        range_error.clone(),
        ready.annotations.len(),
        ready.print_marks_pending(),
        t,
    );
    let controls: Element<'a, Message> = if layout.body_h + 0.5 < PRINT_CONTROLS_H {
        scrollable(controls)
            .height(Length::Fixed(layout.body_h))
            .width(Length::Fill)
            .into()
    } else {
        controls
    };
    let body: Element<'a, Message> = if layout.preview {
        // A prévia é a coluna alta; os ajustes se ancoram no meio dela para o
        // respiro acima e abaixo ficar igual em vez de sobrar vazio no pé.
        row![
            print_preview(ready, dialog, &pages, at, count, &layout, t),
            controls
        ]
        .spacing(PRINT_GAP)
        .align_y(Alignment::Center)
        .into()
    } else {
        controls
    };

    let mut col = column![header, body].spacing(PRINT_GAP);
    if let Some(message) = banner {
        col = col.push(print_banner(&message, t));
    }
    // O nome do temporário não carrega o documento (#145): é esta linha que
    // diz ao usuário qual arquivo apagar.
    if let Some(path) = dialog.opened_temp_file.as_deref() {
        col = col.push(styled(
            format!("{} {path}", t.lang.pick("Aberto em", "Opened at")),
            kiri::TextKind::Callout,
            false,
            t.muted,
        ));
    }
    // Sem impressora, intervalo inválido ou marcações a caminho o botão não
    // age: o erro fica na linha do intervalo e a rota «Abrir PDF» continua
    // aberta (com as marcações, ela também espera a mesma origem da prévia).
    let marks_pending = ready.print_marks_pending();
    let can_submit = selection.is_ok() && dialog.selected_printer().is_some() && !marks_pending;
    col = col.push(print_footer(
        dialog,
        layout.card_w,
        can_submit,
        marks_pending,
        t,
    ));
    container(col)
        .width(Length::Fixed(layout.card_w))
        .padding(PRINT_CARD_PAD)
        .style(crate::ui::card::style(t, crate::ui::card::Surface::Sheet))
        .into()
}

/// Aviso antes de gravar o temporário de «Abrir PDF» (#145): o arquivo não
/// herda a proteção do documento e não tem descarte garantido, então a rota
/// só grava depois da confirmação — mesmo padrão do aviso de assinado.
fn print_temp_file_layer(t: Tokens) -> Element<'static, Message> {
    modal_centered(print_temp_file_card(t), Message::PrintOpenPdfCancelled)
}

fn print_temp_file_card(t: Tokens) -> Element<'static, Message> {
    container(
        column![
            text(t.lang.pick(
                "Arquivo temporário sem proteção",
                "Unprotected temporary file"
            ))
            .size(16),
            text(t.lang.pick(
                "«Abrir PDF» grava a seleção numa pasta temporária do sistema e a entrega ao \
                 visualizador. O arquivo não herda a proteção do documento e fica lá até ser \
                 apagado — o caminho aparece aqui depois de abrir; apague a pasta inteira para \
                 remover o arquivo.",
                "“Open PDF” writes the selection to a system temporary folder and hands it to your \
                 viewer. The file does not inherit the document's protection and stays there \
                 until deleted — the path appears here once it opens; delete the whole folder to \
                 remove the file.",
            ))
            .size(13),
            row![
                Space::new().width(Length::Fill),
                crate::ui::action::ghost(t, text(t.lang.pick("Cancelar", "Cancel")).size(13))
                    .on_press(Message::PrintOpenPdfCancelled)
                    .view(),
                crate::ui::action::primary(
                    t,
                    text(t.lang.pick("Abrir mesmo assim", "Open anyway")).size(13)
                )
                .on_press(Message::PrintOpenPdf)
                .view(),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        ]
        .spacing(12),
    )
    .width(Length::Fixed(440.0))
    .padding(16)
    .style(crate::ui::card::style(t, crate::ui::card::Surface::Sheet))
    .into()
}

/// Prévia: folha sobre a mesa, setas e a posição dentro do que será impresso.
fn print_preview<'a>(
    ready: &'a Ready,
    dialog: &'a PrintDialog,
    pages: &[PageNo],
    at: usize,
    count: u32,
    layout: &PrintLayout,
    t: Tokens,
) -> Element<'a, Message> {
    let page = pages.get(at).copied();
    let surface = page.and_then(|page| ready.print_preview_surface(page));
    let sheet = |content: Element<'a, Message>| {
        container(content)
            .width(Length::Fixed(layout.page_w))
            .height(Length::Fixed(layout.page_h))
            .style(kiri::page_frame(&t))
            .into()
    };
    let paper: Element<'a, Message> = match surface {
        Some(surface) => sheet(
            image(surface.image.clone())
                .content_fit(iced::ContentFit::Contain)
                .width(Length::Fill)
                .height(Length::Fill)
                .into(),
        ),
        None => sheet(
            container(styled(
                t.lang.pick("Gerando prévia…", "Rendering preview…"),
                kiri::TextKind::Subheadline,
                false,
                t.muted,
            ))
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center)
            .into(),
        ),
    };
    let mesa_w = layout.page_w + 2.0 * PRINT_PREVIEW_INSET;
    let mesa = container(paper)
        .padding(PRINT_PREVIEW_INSET)
        .style(move |_| container::Style {
            background: Some(Background::Color(t.bg)),
            border: Border {
                color: t.hairline,
                width: 1.0,
                radius: 12.0.into(),
            },
            ..container::Style::default()
        });

    let can_prev = !dialog.busy && at > 0;
    let can_next = !dialog.busy && at + 1 < pages.len();
    let arrow =
        |file: &'static str, on: bool| kiri::ori_icon(file, 14.0, if on { t.ink } else { t.faint });
    let pager = row![
        button(arrow("chevron-left", can_prev))
            .padding(Padding::from([6, 8]))
            .style(kiri::ibtn_style(t, false))
            .on_press_maybe(can_prev.then_some(Message::PrintPreviewPrev)),
        styled(
            format!(
                "{} {} {} {}",
                t.lang.pick("Página", "Page"),
                at + 1,
                t.lang.pick("de", "of"),
                pages.len().max(1)
            ),
            kiri::TextKind::Body,
            true,
            t.ink
        ),
        button(arrow("chevron-right", can_next))
            .padding(Padding::from([6, 8]))
            .style(kiri::ibtn_style(t, false))
            .on_press_maybe(can_next.then_some(Message::PrintPreviewNext)),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let mut col = column![mesa, pager].spacing(10).align_x(Alignment::Center);
    if let Some(page) = page.filter(|_| pages.len() < count as usize) {
        col = col.push(styled(
            format!(
                "{} {} {}",
                t.lang.pick("página", "document page"),
                page.index().saturating_add(1),
                t.lang.pick("no documento", "of the document")
            ),
            kiri::TextKind::Subheadline,
            false,
            t.muted,
        ));
    }
    col.width(Length::Fixed(mesa_w)).into()
}

/// Rótulo de grupo das folhas (impressão e Configurações): 11/14 w700 em
/// `label_2` com um fio até a borda — a estrutura vem do fio, sem caixa alta.
fn field_label(label: &'static str, t: Tokens) -> Element<'static, Message> {
    row![
        styled(label, kiri::TextKind::Section, false, t.muted),
        container(Space::new().height(Length::Fixed(1.0)))
            .width(Length::Fill)
            .height(Length::Fixed(1.0))
            .style(move |_| container::Style {
                background: Some(Background::Color(t.hairline_soft)),
                ..container::Style::default()
            }),
    ]
    .spacing(10)
    .align_y(Alignment::Center)
    .into()
}

/// Segmento de um controle segmentado (spec §5): o ativo é a pílula elevada.
fn print_seg<'a>(
    t: Tokens,
    label: &'static str,
    active: bool,
    on_press: Option<Message>,
) -> Element<'a, Message> {
    // O rótulo toma a altura da pílula e se centra nos dois eixos: sem o
    // `Fill` de altura ele encosta no topo e o texto sobe em relação à pílula.
    button(
        container(styled(label, kiri::TextKind::Body, active, t.ink))
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .height(Length::Fixed(kiri::Metrics::current().control))
    .padding(Padding::from([0, 6]))
    .style(kiri::panel_seg_style(t, active))
    .on_press_maybe(on_press)
    .into()
}

fn print_seg_group<'a>(t: Tokens, segs: Vec<Element<'a, Message>>) -> Element<'a, Message> {
    container(row(segs))
        .padding(Padding::from(2))
        .width(Length::Fill)
        .style(kiri::panel_seg_track_style(t))
        .into()
}

fn print_controls<'a>(
    dialog: &'a PrintDialog,
    count: u32,
    selected: usize,
    range_error: Option<String>,
    marks_count: usize,
    marks_pending: bool,
    t: Tokens,
) -> Element<'a, Message> {
    let busy = dialog.busy;
    let printer: Element<'a, Message> = if dialog.printers_loading {
        styled(
            t.lang.pick("Carregando impressoras…", "Loading printers…"),
            kiri::TextKind::Body,
            false,
            t.muted,
        )
    } else if dialog.printers.is_empty() {
        styled(
            t.lang
                .pick("Nenhuma impressora encontrada", "No printer found"),
            kiri::TextKind::Body,
            false,
            t.warn,
        )
    } else {
        let names: Vec<String> = dialog.printers.iter().map(|p| p.name.clone()).collect();
        let selected = dialog.selected_printer().map(|p| p.name.clone());
        pick_list(names.clone(), selected, move |name: String| {
            Message::PrintSelectPrinter(names.iter().position(|n| *n == name).unwrap_or(0))
        })
        .text_size(kiri::text_style(kiri::TextKind::Body, false).size)
        .padding(Padding::from([6, 8]))
        .width(Length::Fill)
        .style(kiri::pick_list_style(t))
        .menu_style(kiri::pick_list_menu_style(t))
        .into()
    };
    let printer_hint: Element<'a, Message> =
        if dialog.printers.is_empty() && !dialog.printers_loading {
            styled(
                t.lang.pick(
                    "Use «Abrir PDF» para imprimir pelo sistema.",
                    "Use “Open PDF” to print through the system.",
                ),
                kiri::TextKind::Subheadline,
                false,
                t.muted,
            )
        } else if dialog
            .selected_printer()
            .is_some_and(|printer| printer.is_default)
        {
            styled(
                t.lang.pick("Impressora padrão", "Default printer"),
                kiri::TextKind::Subheadline,
                false,
                t.muted,
            )
        } else {
            Space::new()
                .width(Length::Shrink)
                .height(Length::Shrink)
                .into()
        };
    let printer_block = column![
        field_label(t.lang.pick("Impressora", "Printer"), t),
        printer,
        printer_hint,
    ]
    .spacing(6);

    let range_group = print_seg_group(
        t,
        vec![
            print_seg(
                t,
                t.lang.pick("Todas", "All"),
                dialog.range_mode == RangeMode::All,
                (!busy).then_some(Message::PrintSetRangeMode(RangeMode::All)),
            ),
            print_seg(
                t,
                t.lang.pick("Atual", "Current"),
                dialog.range_mode == RangeMode::Current,
                (!busy).then_some(Message::PrintSetRangeMode(RangeMode::Current)),
            ),
            print_seg(
                t,
                t.lang.pick("De–Até", "From–To"),
                dialog.range_mode == RangeMode::Custom,
                (!busy).then_some(Message::PrintSetRangeMode(RangeMode::Custom)),
            ),
        ],
    );
    let mut pages_block =
        column![field_label(t.lang.pick("Páginas", "Pages"), t), range_group].spacing(8);
    if dialog.range_mode == RangeMode::Custom {
        // Campo com superfície própria: o `bar_input_style` é transparente
        // (na barra ele mora dentro da pílula de busca) e sozinho no cartão
        // não teria onde clicar.
        let field =
            |placeholder: &'static str, value: &'a String, on_input: fn(String) -> Message| {
                container(
                    text_input(placeholder, value)
                        .on_input(on_input)
                        .style(kiri::bar_input_style(t))
                        .padding(Padding::from([4, 8]))
                        .size(kiri::text_style(kiri::TextKind::Body, false).size)
                        .width(Length::Fixed(44.0)),
                )
                .padding(Padding::from([2, 6]))
                .style(kiri::panel_seg_track_style(t))
            };
        pages_block = pages_block.push(
            row![
                field(
                    t.lang.pick("De", "From"),
                    &dialog.from_input,
                    Message::PrintSetFromInput
                ),
                styled(
                    t.lang.pick("até", "to"),
                    kiri::TextKind::Body,
                    false,
                    t.muted
                ),
                field(
                    t.lang.pick("Até", "To"),
                    &dialog.to_input,
                    Message::PrintSetToInput
                ),
                styled(
                    format!("{} {count}", t.lang.pick("de", "of")),
                    kiri::TextKind::Callout,
                    false,
                    t.muted
                ),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        );
    }
    pages_block = pages_block.push(print_summary(dialog, selected, range_error, t));

    let can_minus = !busy && dialog.copies > 1;
    let can_plus = !busy && dialog.copies < MAX_COPIES;
    let copy_arrow =
        |file: &'static str, on: bool| kiri::ori_icon(file, 14.0, if on { t.ink } else { t.faint });
    let stepper = container(
        row![
            button(copy_arrow("minus", can_minus))
                .padding(Padding::from([4, 6]))
                .style(kiri::ibtn_style(t, false))
                .on_press_maybe(can_minus.then_some(Message::PrintCopiesMinus)),
            container(styled(
                dialog.copies.to_string(),
                kiri::TextKind::Body,
                true,
                t.ink
            ))
            .width(Length::Fixed(32.0))
            .align_x(Alignment::Center),
            button(copy_arrow("plus", can_plus))
                .padding(Padding::from([4, 6]))
                .style(kiri::ibtn_style(t, false))
                .on_press_maybe(can_plus.then_some(Message::PrintCopiesPlus)),
        ]
        .spacing(2)
        .align_y(Alignment::Center),
    )
    .padding(Padding::from(2))
    .style(kiri::panel_seg_track_style(t));
    let copies_block = row![
        styled(
            t.lang.pick("Cópias", "Copies"),
            kiri::TextKind::Section,
            false,
            t.muted
        ),
        Space::new().width(Length::Fill),
        stepper,
    ]
    .align_y(Alignment::Center);

    let orientation_group = print_seg_group(
        t,
        vec![
            print_seg(
                t,
                t.lang.pick("Automática", "Automatic"),
                dialog.orientation == PrintOrientation::Auto,
                (!busy).then_some(Message::PrintSetOrientation(PrintOrientation::Auto)),
            ),
            print_seg(
                t,
                t.lang.pick("Retrato", "Portrait"),
                dialog.orientation == PrintOrientation::Portrait,
                (!busy).then_some(Message::PrintSetOrientation(PrintOrientation::Portrait)),
            ),
            print_seg(
                t,
                t.lang.pick("Paisagem", "Landscape"),
                dialog.orientation == PrintOrientation::Landscape,
                (!busy).then_some(Message::PrintSetOrientation(PrintOrientation::Landscape)),
            ),
        ],
    );
    let orientation_block = column![
        field_label(t.lang.pick("Orientação", "Orientation"), t),
        orientation_group
    ]
    .spacing(8);

    // Marcações da sessão (issue #148): uma política só, e a nota abaixo diz
    // o que ela não decide — anotação padrão do PDF e marca achatada na
    // página vêm nos pixels do documento, com ou sem esta opção.
    let has_marks = marks_count > 0;
    let can_pick = has_marks && !busy && !marks_pending;
    let marks_group = print_seg_group(
        t,
        vec![
            print_seg(
                t,
                t.lang.pick("Incluir", "Include"),
                dialog.marks.includes_session(),
                can_pick.then_some(Message::PrintSetMarks(PrintMarks::Include)),
            ),
            print_seg(
                t,
                t.lang.pick("Omitir", "Omit"),
                !dialog.marks.includes_session(),
                can_pick.then_some(Message::PrintSetMarks(PrintMarks::Omit)),
            ),
        ],
    );
    let marks_hint = if !has_marks {
        t.lang
            .pick("Sem marcações nesta sessão.", "No marks in this session.")
    } else if marks_pending {
        t.lang
            .pick("Preparando as marcações…", "Preparing the marks…")
    } else if dialog.marks.includes_session() {
        t.lang.pick(
            "Anotações padrão do PDF e marcas já achatadas na página fazem parte do documento e continuam na impressão.",
            "Standard PDF annotations and marks already flattened into the page are part of the document and stay in the print.",
        )
    } else {
        t.lang.pick(
            "A sessão mantém as marcações; elas só não vão para a prévia nem para a impressão. Anotações padrão e marcas achatadas continuam.",
            "The session keeps its marks; they just stay out of the preview and the print. Standard annotations and flattened marks remain.",
        )
    };
    let marks_block = column![
        field_label(t.lang.pick("Marcações da sessão", "Session marks"), t),
        marks_group,
        styled(marks_hint, kiri::TextKind::Subheadline, false, t.muted),
    ]
    .spacing(8);

    let controls = column![
        printer_block,
        pages_block,
        copies_block,
        orientation_block,
        marks_block
    ]
    .spacing(16)
    .width(Length::Fill);
    controls.into()
}

/// Resumo do que será enviado — ou o erro do intervalo, no lugar do resumo.
fn print_summary(
    dialog: &PrintDialog,
    pages: usize,
    range_error: Option<String>,
    t: Tokens,
) -> Element<'static, Message> {
    if let Some(error) = range_error {
        return styled(error, kiri::TextKind::Callout, false, t.danger);
    }
    let copies = dialog.copies;
    let pages_label = if pages == 1 {
        t.lang.pick("página", "page")
    } else {
        t.lang.pick("páginas", "pages")
    };
    let copies_label = if copies == 1 {
        t.lang.pick("cópia", "copy")
    } else {
        t.lang.pick("cópias", "copies")
    };
    let mut summary = format!("{pages} {pages_label} · {copies} {copies_label}");
    if copies > 1 {
        summary.push_str(&format!(
            " · {} {}",
            pages * copies as usize,
            t.lang.pick("no total", "in total")
        ));
    }
    styled(summary, kiri::TextKind::Callout, false, t.muted)
}

fn print_banner(message: &str, t: Tokens) -> Element<'static, Message> {
    container(
        row![
            kiri::ori_icon("x", 14.0, t.danger),
            styled(
                format!(
                    "{}: {message}",
                    t.lang.pick("Não foi possível imprimir", "Could not print")
                ),
                kiri::TextKind::Callout,
                false,
                t.ink
            ),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding(Padding::from([8, 10]))
    .style(move |_| container::Style {
        background: Some(Background::Color(Color {
            a: 0.10,
            ..t.danger
        })),
        border: Border {
            color: t.danger,
            width: 1.0,
            radius: 8.0.into(),
        },
        ..container::Style::default()
    })
    .into()
}

fn print_footer(
    dialog: &PrintDialog,
    card_w: f32,
    can_submit: bool,
    marks_pending: bool,
    t: Tokens,
) -> Element<'static, Message> {
    let busy = dialog.busy;
    let primary: Element<'static, Message> = if busy {
        // Rótulo com o modelo `text-dots` (loading-ui): um ponto acende por
        // vez, no lugar da reticência estática — mesmo espaço, sem salto.
        row![
            text(t.lang.pick("Enviando", "Sending")).size(13),
            sending_dots(dialog.sending_phase, t.bg),
        ]
        .spacing(1)
        .align_y(Alignment::Center)
        .into()
    } else {
        text(t.lang.pick("Imprimir", "Print")).size(13).into()
    };
    let secondary = |label: &'static str, message: Message| {
        crate::ui::action::ghost(t, text(label).size(13))
            .on_press_maybe((!busy).then_some(message))
            .view()
    };
    let actions = row![
        Space::new().width(Length::Fill),
        // «Abrir PDF» espera a mesma origem da prévia: com as marcações ainda
        // em preparo, o PDF aberto sairia de outro documento.
        crate::ui::action::ghost(t, text(t.lang.pick("Abrir PDF", "Open PDF")).size(13))
            .on_press_maybe((!busy && !marks_pending).then_some(Message::PrintOpenPdf))
            .view(),
        secondary(t.lang.pick("Cancelar", "Cancel"), Message::ClosePrintDialog),
        // Sem impressora ou com intervalo inválido o botão não age: sai do
        // acento para superfície neutra, para não parecer o CTA da tela.
        crate::ui::action::primary(t, primary)
            .busy(busy)
            .on_press_maybe((!busy && can_submit).then_some(Message::PrintSubmit))
            .view(),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    let separator = container(Space::new().width(Length::Fill))
        .width(Length::Fill)
        .height(Length::Fixed(1.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(t.hairline_soft)),
            ..container::Style::default()
        });
    if !busy {
        return column![separator, actions].spacing(12).into();
    }
    // Envio (issue #204): barra indeterminada sob as ações — não há fração
    // honesta do job, que depende do documento e da impressora. Aqui ela usa
    // o passo com `ease-in-out`, não o linear da abertura (#41).
    let track = card_w - 2.0 * PRINT_CARD_PAD;
    column![
        separator,
        actions,
        loading_bar_x(sweep_x_eased(dialog.sending_phase, track), track, t),
    ]
    .spacing(10)
    .into()
}

/// Post-it (issue #30): o editor abre ancorado no trecho da nota, não no
/// centro da janela — o rascunho guarda o canto (origem da folha no clique +
/// rolagem) e a vista o desenha ali, preso à janela. Mesmo padrão do modal de
/// impressão: o fundo escurece e cancela no clique, o cartão engole o clique
/// (`PrintNop` é no-op) e o editor dentro dele recebe os eventos primeiro.
fn note_layer(ready: &Ready, t: Tokens) -> Element<'_, Message> {
    let Some(draft) = ready.note_draft.as_ref() else {
        return Space::new().width(Length::Fill).into();
    };
    let [x, y] = ready.postit_pos([POSTIT_W, POSTIT_H]);
    modal_layer(
        note_card(draft, t),
        Message::NoteCancel,
        (Alignment::Start, Alignment::Start),
        Padding {
            top: y,
            right: 0.0,
            bottom: 0.0,
            left: x,
        },
    )
}

/// Nota do marcador (#221): cartão centrado com um campo de uma linha. Mesmo
/// padrão do post-it — o fundo escurece e cancela no clique, o cartão engole o
/// clique e o campo recebe o foco ao abrir. Esc fecha (EscapeCaptured).
fn bookmark_note_layer(ready: &Ready, t: Tokens) -> Element<'_, Message> {
    let Some(draft) = ready.bookmark_note.as_ref() else {
        return Space::new().width(Length::Fill).into();
    };
    let page_label = ready.page_title(draft.page);
    modal_centered(
        bookmark_note_card(draft, page_label, t),
        Message::BookmarkNoteCancel,
    )
}

fn bookmark_note_card(
    draft: &BookmarkNoteDraft,
    page_label: String,
    t: Tokens,
) -> Element<'_, Message> {
    // Sem marcador, salvar vazio não cria nada: o botão só vale com texto.
    let can_save = draft.existed || !draft.text.trim().is_empty();
    let input = text_input(
        t.lang
            .pick("Escreva uma nota curta…", "Write a short note…"),
        &draft.text,
    )
    .id(bookmark_note_input_id())
    .on_input(Message::BookmarkNoteChanged)
    .on_submit(Message::BookmarkNoteSave)
    .style(kiri::bar_input_style(t))
    .padding([8, 10])
    .size(13)
    .width(Length::Fill);
    container(
        column![
            styled(
                t.lang.pick("Nota do marcador", "Bookmark note"),
                kiri::TextKind::Title3,
                true,
                t.ink,
            ),
            text(format!("{} {page_label}", t.lang.pick("Página", "Page")))
                .size(13)
                .color(t.muted),
            input,
            row![
                Space::new().width(Length::Fill),
                crate::ui::action::ghost(t, text(t.lang.pick("Cancelar", "Cancel")).size(13))
                    .on_press(Message::BookmarkNoteCancel)
                    .view(),
                crate::ui::action::primary(t, text(t.lang.pick("Salvar", "Save")).size(13))
                    .on_press_maybe(can_save.then_some(Message::BookmarkNoteSave))
                    .view(),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        ]
        .spacing(12),
    )
    .width(Length::Fixed(440.0))
    .padding(16)
    .style(crate::ui::card::style(t, crate::ui::card::Surface::Sheet))
    .into()
}

/// Mini-toolbar da seleção (issue #51): os mesmos quatro `Annotate` da topbar
/// num segmento flutuante ancorado no trecho. Sem dim: o cartão posicionado
/// por padding não captura clique fora dos botões. Folha sempre branca, então
/// o segmento usa o estilo da barra em qualquer tema.
fn selection_bar_layer(ready: &Ready, t: Tokens) -> Element<'_, Message> {
    let Some([x, y]) = ready.selection_bar_pos() else {
        return Space::new().width(Length::Fill).into();
    };
    let seg = |icon: &'static str, label: &'static str, kind| {
        SegmentItem::icon(icon)
            .tone(Tone::Accent)
            .tooltip(label)
            .on_press(Message::Annotate(kind))
    };
    let bar = segmented(
        t,
        SegVariant::Mark,
        vec![
            seg(
                "highlighter",
                t.lang.pick("Destacar (H)", "Highlight (H)"),
                AnnotKind::Highlight,
            ),
            seg(
                "underline",
                t.lang.pick("Sublinhar (U)", "Underline (U)"),
                AnnotKind::Underline,
            ),
            seg(
                "strike",
                t.lang.pick("Riscar (S)", "Strikeout (S)"),
                AnnotKind::Strikeout,
            ),
            seg("note", t.lang.pick("Nota (N)", "Note (N)"), AnnotKind::Note),
        ],
    )
    .view();
    container(bar)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Start)
        .align_y(Alignment::Start)
        .padding(Padding {
            top: y,
            right: 0.0,
            bottom: 0.0,
            left: x,
        })
        .into()
}

/// Cartão do post-it: rótulo caps + editor multilinha + rodapé com o vermelho
/// `remover nota` (só em edição), `Cancelar` ghost e `Salvar` primária. Texto
/// escuro fixo: o papel é amarelo em qualquer tema.
fn note_card(draft: &NoteDraft, t: Tokens) -> Element<'_, Message> {
    let editing = draft.editing.is_some();
    let can_save = !draft.content.text().trim().is_empty();
    let mut footer = row![].spacing(8).align_y(Alignment::Center);
    if editing {
        footer = footer.push(
            button(text(t.lang.pick("remover nota", "delete note")).size(13))
                .padding(Padding::from([8, 12]))
                .style(sticky_button_style(t.danger))
                .on_press(Message::NoteDelete),
        );
    }
    container(
        column![
            text(if editing {
                t.lang.pick("EDITAR NOTA", "EDIT NOTE")
            } else {
                t.lang.pick("NOVA NOTA", "NEW NOTE")
            })
            .size(10)
            .color(STICKY_INK),
            container(Space::new().height(Length::Fixed(1.0)))
                .width(Length::Fill)
                .style(|_| container::Style {
                    background: Some(Background::Color(STICKY_LINE)),
                    ..container::Style::default()
                }),
            scrollable(
                text_editor(&draft.content)
                    .placeholder(t.lang.pick("Escreva a nota…", "Write the note…"))
                    .on_action(Message::NoteEdit)
                    .padding(6)
                    .size(13)
                    .min_height(POSTIT_EDITOR_H)
                    .style(sticky_editor_style),
            )
            .height(Length::Fixed(POSTIT_EDITOR_H))
            .direction(scrollable::Direction::Vertical(
                scrollable::Scrollbar::new().width(6).scroller_width(4),
            ))
            .style(sticky_scroll_style),
            footer
                .push(Space::new().width(Length::Fill))
                .push(
                    button(text(t.lang.pick("Cancelar", "Cancel")).size(13))
                        .padding(Padding::from([8, 12]))
                        .style(sticky_button_style(STICKY_INK))
                        .on_press(Message::NoteCancel),
                )
                .push(
                    crate::ui::action::primary(t, text(t.lang.pick("Salvar", "Save")).size(13))
                        .on_press_maybe(can_save.then_some(Message::NoteSave))
                        .view(),
                ),
        ]
        .spacing(8),
    )
    .width(Length::Fixed(POSTIT_W))
    .padding(12)
    .style(sticky_style)
    .into()
}

/// Papel do post-it: fundo amarelo, borda discreta e sombra de papel solto
/// (o cartão flutua sobre a folha, então precisa descolar dela).
fn sticky_style(_theme: &iced::Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(STICKY)),
        border: Border {
            color: STICKY_LINE,
            width: 1.0,
            radius: 3.0.into(),
        },
        shadow: iced::Shadow {
            color: Color::from_rgba(0.0, 0.0, 0.0, 0.35),
            offset: iced::Vector::new(0.0, 4.0),
            blur_radius: 16.0,
        },
        text_color: Some(STICKY_INK),
        ..container::Style::default()
    }
}

/// Botão de texto sobre o papel (ghost): sem fundo, tinta da cor pedida —
/// `t.danger` no `remover nota`, a tinta do papel no `Cancelar`.
fn sticky_button_style(color: Color) -> impl Fn(&iced::Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let interactive = matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            snap: true,
            background: Some(Background::Color(if interactive {
                Color::from_rgba(0.0, 0.0, 0.0, 0.10)
            } else {
                Color::TRANSPARENT
            })),
            text_color: color,
            border: Border {
                radius: 6.0.into(),
                ..Border::default()
            },
            shadow: iced::Shadow::default(),
        }
    }
}

/// Editor sobre o papel: fundo do próprio papel (sem caixa branca), tinta
/// escura e cursor/seleção legíveis no amarelo.
fn sticky_editor_style(_theme: &iced::Theme, _status: text_editor::Status) -> text_editor::Style {
    text_editor::Style {
        background: Background::Color(STICKY),
        border: Border::default(),
        placeholder: Color::from_rgba(STICKY_INK.r, STICKY_INK.g, STICKY_INK.b, 0.55),
        value: STICKY_INK,
        selection: Color::from_rgba(0.42, 0.30, 0.02, 0.25),
    }
}

/// Barra de rolagem do post-it: polegar em tinta do papel, visível sobre o
/// amarelo; o trilho não ganha fundo para o papel continuar contínuo.
fn sticky_scroll_style(_theme: &iced::Theme, status: scrollable::Status) -> scrollable::Style {
    let active = match status {
        scrollable::Status::Hovered {
            is_vertical_scrollbar_hovered,
            ..
        } => is_vertical_scrollbar_hovered,
        scrollable::Status::Dragged {
            is_vertical_scrollbar_dragged,
            ..
        } => is_vertical_scrollbar_dragged,
        scrollable::Status::Active { .. } => false,
    };
    let ink = Color {
        a: if active { 0.7 } else { 0.4 },
        ..STICKY_INK
    };
    let rail = scrollable::Rail {
        background: None,
        border: Border::default(),
        scroller: scrollable::Scroller {
            background: Background::Color(ink),
            border: Border {
                radius: 2.0.into(),
                ..Border::default()
            },
        },
    };
    scrollable::Style {
        container: container::Style::default(),
        vertical_rail: rail,
        horizontal_rail: rail,
        gap: None,
        auto_scroll: scrollable::AutoScroll {
            background: Background::Color(STICKY),
            border: Border::default(),
            shadow: iced::Shadow::default(),
            icon: STICKY_INK,
        },
    }
}

/// Cartão de recuperação (#128, `funcoes/01-marcacoes.md`): aviso modal como o
/// de assinatura. O fundo equivale a "Decidir depois": não apaga nada.
fn recovery_layer(ready: &Ready, t: Tokens) -> Element<'static, Message> {
    modal_centered(recovery_card(ready, t), Message::RecoveryLater)
}

fn recovery_card(ready: &Ready, t: Tokens) -> Element<'static, Message> {
    let lang = t.lang;
    let (title, detail, restorable) = match &ready.recovery {
        RecoveryState::Disponivel(offers) => {
            let count = offers
                .first()
                .map_or(0, |offer| offer.checkpoint.annotations.len());
            let noun = if count == 1 {
                lang.pick(
                    "marcação de uma sessão anterior.",
                    "mark from an earlier session.",
                )
            } else {
                lang.pick(
                    "marcações de uma sessão anterior.",
                    "marks from an earlier session.",
                )
            };
            (
                lang.pick(
                    "Marcações recuperáveis encontradas.",
                    "Recoverable annotations found.",
                ),
                format!("{count} {noun}"),
                true,
            )
        }
        RecoveryState::Incompativel(_) => (
            lang.pick(
                "Marcações de uma versão anterior.",
                "Marks from an earlier version.",
            ),
            lang.pick(
                "O arquivo mudou desde essas marcações. Nada foi aplicado.",
                "The file changed since those marks. Nothing was applied.",
            )
            .to_string(),
            false,
        ),
        _ => {
            return Space::new()
                .width(Length::Shrink)
                .height(Length::Shrink)
                .into()
        }
    };
    // Diário de outro caminho com o mesmo conteúdo: mostra de onde veio.
    let origin = match &ready.recovery {
        RecoveryState::Disponivel(offers) | RecoveryState::Incompativel(offers) => offers
            .first()
            .filter(|offer| offer.checkpoint.path.as_path() != ready.source.path())
            .map(|offer| {
                format!(
                    "{} {}",
                    lang.pick("Origem:", "From:"),
                    offer.checkpoint.path.display()
                )
            }),
        _ => None,
    };
    let mut body = column![text(title).size(16), text(detail).size(13)].spacing(12);
    if let Some(origin) = origin {
        body = body.push(text(origin).size(12).color(t.muted));
    }
    if ready.discard_ask {
        body = body.push(
            text(lang.pick(
                "Descartar essas marcações? Não dá para desfazer.",
                "Discard these marks? This cannot be undone.",
            ))
            .size(13),
        );
    }
    let mut buttons = row![Space::new().width(Length::Fill)]
        .spacing(8)
        .align_y(Alignment::Center);
    if ready.discard_ask {
        buttons = buttons
            .push(
                crate::ui::action::ghost(t, text(lang.pick("Cancelar", "Cancel")).size(13))
                    .on_press(Message::RecoveryDiscardAsk(false))
                    .view(),
            )
            .push(
                crate::ui::action::primary(t, text(lang.pick("Descartar", "Discard")).size(13))
                    .on_press(Message::RecoveryDiscardConfirm)
                    .view(),
            );
    } else {
        buttons = buttons.push(
            crate::ui::action::ghost(
                t,
                text(lang.pick("Decidir depois", "Decide later")).size(13),
            )
            .on_press(Message::RecoveryLater)
            .view(),
        );
        buttons = buttons.push(
            crate::ui::action::ghost(t, text(lang.pick("Descartar", "Discard")).size(13))
                .on_press(Message::RecoveryDiscardAsk(true))
                .view(),
        );
        if restorable {
            buttons = buttons.push(
                crate::ui::action::primary(t, text(lang.pick("Restaurar", "Restore")).size(13))
                    .on_press(Message::RecoveryRestore)
                    .view(),
            );
        }
    }
    container(body.push(buttons))
        .width(Length::Fixed(440.0))
        .padding(16)
        .style(crate::ui::card::style(t, crate::ui::card::Surface::Sheet))
        .into()
}

/// Retomada por conteúdo (#140): cópias conhecidas do mesmo PDF têm posição.
/// Modal como o de recuperação — o documento já abriu, a escolha vem antes.
fn position_layer(ready: &Ready, t: Tokens) -> Element<'static, Message> {
    modal_centered(position_card(ready, t), Message::PositionDismiss)
}

fn position_card(ready: &Ready, t: Tokens) -> Element<'static, Message> {
    let lang = t.lang;
    let Some(offer) = ready.position_offer.as_ref() else {
        return Space::new()
            .width(Length::Shrink)
            .height(Length::Shrink)
            .into();
    };
    let mut body =
        column![text(lang.pick("Retomar a leitura?", "Resume reading?")).size(16)].spacing(12);
    let start_over = lang.pick("Começar do início", "Start from the beginning");
    let mut buttons = row![Space::new().width(Length::Fill)]
        .spacing(8)
        .align_y(Alignment::Center);
    if let [(path, pos)] = offer.candidates.as_slice() {
        let page = pos.page + 1;
        body = body.push(
            text(format!(
                "{} {} · {} {page}",
                lang.pick("Esta cópia é igual à de", "This copy matches"),
                path.display(),
                lang.pick("Retomar na página", "Resume at page"),
            ))
            .size(13),
        );
        buttons = buttons.push(
            crate::ui::action::ghost(t, text(start_over).size(13))
                .on_press(Message::PositionDismiss)
                .view(),
        );
        buttons = buttons.push(
            crate::ui::action::primary(
                t,
                text(format!(
                    "{} {page}",
                    lang.pick("Retomar na página", "Resume at page")
                ))
                .size(13),
            )
            .on_press(Message::PositionResume(0))
            .view(),
        );
    } else {
        body = body.push(
            text(lang.pick(
                "Cópias conhecidas deste arquivo têm posições diferentes. Escolha uma.",
                "Known copies of this file have different positions. Pick one.",
            ))
            .size(13),
        );
        for (index, (path, pos)) in offer
            .candidates
            .iter()
            .take(POSITION_CANDIDATES)
            .enumerate()
        {
            body = body.push(
                crate::ui::action::ghost(
                    t,
                    text(format!(
                        "{} — {} {}",
                        path.display(),
                        lang.pick("página", "page"),
                        pos.page + 1
                    ))
                    .size(12),
                )
                .width(Length::Fill)
                .wrap(true)
                .on_press(Message::PositionResume(index))
                .view(),
            );
        }
        buttons = buttons.push(
            crate::ui::action::ghost(t, text(start_over).size(13))
                .on_press(Message::PositionDismiss)
                .view(),
        );
    }
    container(body.push(buttons))
        .width(Length::Fixed(440.0))
        .padding(16)
        .style(crate::ui::card::style(t, crate::ui::card::Surface::Sheet))
        .into()
}

/// Candidatos listados no cartão de retomada; o resto fica de fora da lista.
const POSITION_CANDIDATES: usize = 5;

/// Falha de gravação do diário: aviso na faixa do documento, memória intacta.
fn recovery_failed_row(t: Tokens) -> Element<'static, Message> {
    text(t.lang.pick(
        "Não foi possível guardar a recuperação.",
        "Recovery could not be saved.",
    ))
    .size(13)
    .color(t.danger)
    .into()
}

/// Aviso de documento assinado antes de salvar a cópia (⋯ → Salvar cópia):
/// mesmo padrão do popover de nota — fundo escurece e cancela no clique,
/// cartão engole o clique (`PrintNop` é no-op).
fn save_warning_layer(ready: &Ready, t: Tokens) -> Element<'static, Message> {
    modal_centered(save_warning_card(ready, t), Message::SaveCopyCancelled)
}

/// Sobre (Ajuda → Sobre o TsuruPDF): nome, versão e missão — mesmo padrão
/// do aviso de assinado (fundo fecha, cartão engole o clique).
fn about_layer(t: Tokens) -> Element<'static, Message> {
    modal_centered(about_card(t), Message::ToggleAbout)
}

fn about_card(t: Tokens) -> Element<'static, Message> {
    let mut body = column![
        text("TsuruPDF").size(16).color(t.ink),
        text(format!(
            "{} {}",
            t.lang.pick("Versão", "Version"),
            env!("CARGO_PKG_VERSION")
        ))
        .size(13)
        .color(t.muted),
        text(t.lang.pick(
            "Ler, anotar, marcar, imprimir. Nada além disso.",
            "Read, annotate, mark, print. Nothing more."
        ))
        .size(13)
        .color(t.ink),
        button(text(t.lang.pick("Fechar", "Close")).size(13))
            .padding(Padding::from([8, 12]))
            .style(kiri::menu_item_style(t))
            .on_press(Message::ToggleAbout),
    ];
    // macOS: trocar o leitor padrão é escolha do usuário no Finder.
    if cfg!(target_os = "macos") {
        body = body.push(
            text(t.lang.pick(
                "Leitor padrão: Finder › Obter Informações › Abrir com › TsuruPDF › Alterar tudo.",
                "Default reader: Finder › Get Info › Open With › TsuruPDF › Change All.",
            ))
            .size(12)
            .color(t.muted),
        );
    }
    // Linux: o item de menu roda `xdg-mime` no escopo do usuário; a linha fica
    // como o caminho manual, para o gerenciador que teimar em abrir outro app.
    #[cfg(target_os = "linux")]
    {
        body = body.push(
            text(t.lang.pick(
                "Leitor padrão: xdg-mime default tsurupdf.desktop application/pdf",
                "Default reader: xdg-mime default tsurupdf.desktop application/pdf",
            ))
            .size(12)
            .color(t.muted),
        );
    }
    let body = body.spacing(8).align_x(Alignment::Center);
    container(body)
        .width(Length::Fixed(320.0))
        .padding(16)
        .style(crate::ui::card::style(t, crate::ui::card::Surface::Sheet))
        .into()
}

// ── Configurações (Ajuda → Configurações) ─────────────────────────────────
//
// Vista de janela inteira: trilho de seções à esquerda, coluna de leitura à
// direita e a busca do cabeçalho filtrando as linhas de todas as seções. O
// estado (seção em foco e busca) mora em `SettingsPanel`; aqui só composição.
//
// A coluna mantém a lista agrupada aprovada — seção em `label_3` caixa-alta,
// poço `fill_3` com as linhas, fio recuado entre elas, rótulo à esquerda e
// controle à direita —, mas dentro da vista em vez de num cartão.

/// Medidas da vista. Cada valor diz de onde vem: token de `kiri` quando o §4
/// ou o §5 do documento de fundação dão um, e medida nossa (múltiplo de 4)
/// quando é dimensão de layout. As alturas de linha são fixas porque o trilho
/// calcula a posição de cada seção a partir delas: quem forçar uma linha a
/// outra altura quebra a rolagem do trilho.
const SETTINGS_NAV_W: f32 = 244.0;
/// Respiro do trilho em volta dos itens: `spacing(S12)`.
const SETTINGS_NAV_PAD: f32 = kiri::spacing(kiri::Spacing::S12);
/// Item do trilho: 36, o alvo da sidebar com ícone e rótulo.
const SETTINGS_NAV_ITEM_H: f32 = 36.0;
/// Recuo do rótulo dentro do item: 10.
const SETTINGS_NAV_ITEM_PAD: f32 = 10.0;
/// Ícone do item da sidebar: 15, o mesmo dos ícones de chrome.
const SETTINGS_NAV_ICON: f32 = 15.0;
/// Vão entre o ícone e o rótulo do item.
const SETTINGS_NAV_ICON_GAP: f32 = 9.0;
/// Respiro superior da sidebar e do painel.
const SETTINGS_MAIN_TOP: f32 = 14.0;
/// Respiro inferior do painel: espaço para a última linha não encostar na borda.
const SETTINGS_MAIN_BOTTOM: f32 = 160.0;
/// Altura da faixa do X no topo do painel.
const SETTINGS_TOPBAR_H: f32 = 28.0;
/// Vão entre a faixa do X e o conteúdo da seção.
const SETTINGS_TOPBAR_GAP: f32 = 4.0;
/// Teto da coluna de leitura: mais larga que isso, o rótulo e o controle à
/// direita ficam longe demais um do outro para ler como a mesma linha.
const SETTINGS_CONTENT_W: f32 = 620.0;
/// Piso da coluna: abaixo disso o rótulo e o segmentado não cabem na mesma
/// linha e a janela já não tem largura útil para a vista.
const SETTINGS_CONTENT_MIN_W: f32 = 320.0;
/// Respiro entre a coluna e o trilho, e entre a coluna e a borda: `spacing(S20)`.
/// Respiro lateral do painel de conteúdo: 28.
const SETTINGS_PAD: f32 = 28.0;
/// Altura do título da seção: 19/26.
const SETTINGS_TITLE_H: f32 = 26.0;
/// Altura da descrição da seção: 13/18.
const SETTINGS_DESC_H: f32 = 18.0;
/// Vão entre o título e a descrição da seção.
const SETTINGS_DESC_GAP: f32 = 4.0;
/// Vão entre o cabeçalho da seção e o cartão.
const SETTINGS_HEAD_GAP: f32 = 14.0;
/// Altura do cabeçalho da seção: título, vão, descrição e vão do cartão.
const SETTINGS_SEC_H: f32 =
    SETTINGS_TITLE_H + SETTINGS_DESC_GAP + SETTINGS_DESC_H + SETTINGS_HEAD_GAP;
/// Recuo horizontal da linha: 18.
const SETTINGS_ROW_PAD: f32 = 18.0;
/// Respiro vertical da linha: 16 em cima e embaixo.
const SETTINGS_ROW_V_PAD: f32 = 16.0;
/// Entrelinha entre o rótulo e a dica da mesma linha.
const SETTINGS_ROW_TEXT_GAP: f32 = 2.0;
/// Vão entre o texto e o controle: `spacing(S8)`. O rótulo longo quebra em
/// duas linhas e não encosta nos botões.
const SETTINGS_ROW_CONTROL_GAP: f32 = kiri::spacing(kiri::Spacing::S8);
/// Pista do interruptor: 32×18, com 2 de respiro em volta.
const SETTINGS_SWITCH_W: f32 = 32.0;
const SETTINGS_SWITCH_TRACK_H: f32 = 18.0;
const SETTINGS_SWITCH_PAD: f32 = 2.0;
/// Trilho do segmentado: 2 de respiro em volta das pílulas.
const SETTINGS_SEG_TRACK_PAD: f32 = 2.0;
/// Alturas de linha sem controle (32), com interruptor (38), com segmentado
/// (44), com par de botões (84) e com dica (49). Todas são
/// `2 * SETTINGS_ROW_V_PAD` mais a altura do conteúdo, e o conteúdo sai da
/// escala tipográfica (`kiri::text_style`) e do próprio controle, não da grade:
/// quem manda é o que a linha segura.
const SETTINGS_ROW_H: f32 =
    2.0 * SETTINGS_ROW_V_PAD + kiri::text_style(kiri::TextKind::Body, false).line_height.0;
const SETTINGS_ROW_SWITCH_H: f32 =
    2.0 * SETTINGS_ROW_V_PAD + SETTINGS_SWITCH_TRACK_H + 2.0 * SETTINGS_SWITCH_PAD;
const SETTINGS_ROW_TALL_H: f32 =
    2.0 * SETTINGS_ROW_V_PAD + SETTINGS_SEG_H + 2.0 * SETTINGS_SEG_TRACK_PAD;
const SETTINGS_ROW_HINT_H: f32 = 2.0 * SETTINGS_ROW_V_PAD
    + kiri::text_style(kiri::TextKind::Body, false).line_height.0
    + SETTINGS_ROW_TEXT_GAP
    + kiri::text_style(kiri::TextKind::Callout, false)
        .line_height
        .0;
/// Linha do par de botões: o rótulo em cima e os botões embaixo. Ela precisa
/// de duas linhas de texto porque a frase do "Esquecer diários" passa de 500 px
/// e, sozinha na coluna mínima, quebra em duas; com os botões ao lado seriam
/// mais de três e o fim da frase ficaria fora da linha.
const SETTINGS_ROW_CONFIRM_H: f32 = 2.0 * SETTINGS_ROW_V_PAD
    + 2.0 * kiri::text_style(kiri::TextKind::Body, false).line_height.0
    + SETTINGS_ROW_CONTROL_GAP
    + kiri::control_height(kiri::ControlHeight::Alert);
/// Altura do cartão de tema: respiro de 10 em volta, mini janela de 80,
/// rótulo de 16 e legenda de 13, com vãos de 8 e 2.
const SETTINGS_THEME_CARD_PAD: f32 = 10.0;
const SETTINGS_THEME_PREVIEW_H: f32 = 80.0;
const SETTINGS_THEME_GAP: f32 = 8.0;
const SETTINGS_THEME_CAPTION_GAP: f32 = 2.0;
const SETTINGS_THEME_LABEL_H: f32 = kiri::text_style(kiri::TextKind::Body, true).line_height.0;
const SETTINGS_THEME_CAPTION_H: f32 = kiri::text_style(kiri::TextKind::Footnote, false)
    .line_height
    .0;
const SETTINGS_THEME_CARD_H: f32 = 2.0 * SETTINGS_THEME_CARD_PAD
    + SETTINGS_THEME_PREVIEW_H
    + SETTINGS_THEME_GAP
    + SETTINGS_THEME_LABEL_H
    + SETTINGS_THEME_CAPTION_GAP
    + SETTINGS_THEME_CAPTION_H;
/// Altura da linha do seletor de tema: o rótulo em cima e os três cartões
/// embaixo, na mesma coluna de leitura.
const SETTINGS_ROW_THEME_H: f32 = 2.0 * SETTINGS_ROW_V_PAD + SETTINGS_THEME_CARD_H;
/// Segmentado da linha: o conteúdo de 24 da spec §5 (`ControlHeight::Regular`),
/// o mesmo nas três plataformas — a altura de barra pesaria dentro da linha.
const SETTINGS_SEG_H: f32 = kiri::control_height(kiri::ControlHeight::Regular);
/// Barra de rolagem da coluna (spec §5): trilho de 12, polegar de 6.
const SETTINGS_SCROLL_W: f32 = 12.0;
const SETTINGS_SCROLL_THUMB: f32 = 6.0;

/// Id da coluna rolável: o trilho pede a rolagem até a seção e a mensagem de
/// volta precisa de um id estável.
pub(crate) fn settings_scroll_id() -> iced::widget::Id {
    iced::widget::Id::new("settings-column")
}

/// Id do campo de busca da sidebar: a abertura de Ajustes devolve o foco
/// para ele, como o campo da busca do documento faz no Cmd/Ctrl+F.
pub(crate) fn settings_search_id() -> iced::widget::Id {
    iced::widget::Id::new("settings-search")
}

/// Nome da seção no trilho e no cabeçalho do grupo.
fn settings_section_label(section: SettingsSection, lang: Lang) -> &'static str {
    match section {
        SettingsSection::Appearance => lang.pick("Aparência", "Appearance"),
        SettingsSection::Reading => lang.pick("Leitura", "Reading"),
        #[cfg(target_os = "macos")]
        SettingsSection::Permissions => lang.pick("Permissões", "Permissions"),
        SettingsSection::Language => lang.pick("Idioma", "Language"),
        SettingsSection::Recovery => lang.pick("Recuperação", "Recovery"),
        SettingsSection::Updates => lang.pick("Atualizações", "Updates"),
    }
}

/// Descrição da seção, logo abaixo do título.
fn settings_section_desc(section: SettingsSection, lang: Lang) -> &'static str {
    match section {
        SettingsSection::Appearance => lang.pick(
            "Como o app se veste ao abrir.",
            "How the app dresses when it opens.",
        ),
        SettingsSection::Reading => lang.pick(
            "Como o documento rola e como o TsuruPDF abre PDFs.",
            "How the document scrolls and how TsuruPDF opens PDFs.",
        ),
        #[cfg(target_os = "macos")]
        SettingsSection::Permissions => lang.pick(
            "O que o macOS deixa o TsuruPDF acessar.",
            "What macOS lets TsuruPDF access.",
        ),
        SettingsSection::Language => lang.pick(
            "Idioma dos menus e mensagens.",
            "Language of menus and messages.",
        ),
        SettingsSection::Recovery => lang.pick(
            "Diários de anotações que sobrevivem a um fechamento inesperado.",
            "Annotation journals that survive an unexpected close.",
        ),
        SettingsSection::Updates => lang.pick(
            "Versão instalada e canal de atualização.",
            "Installed version and update channel.",
        ),
    }
}

/// Ícone da seção no trilho e nos resultados da busca.
fn settings_section_icon(section: SettingsSection) -> &'static str {
    match section {
        SettingsSection::Appearance => "swatch",
        SettingsSection::Reading => "reading",
        #[cfg(target_os = "macos")]
        SettingsSection::Permissions => "shield",
        SettingsSection::Language => "text-box",
        SettingsSection::Recovery => "archive",
        SettingsSection::Updates => "download",
    }
}

/// Controle da linha. Cada variante sabe sua altura, o que deixa o cálculo do
/// trilho valer para qualquer estado — inclusive os que só existem no macOS.
#[derive(Debug, Clone)]
enum SettingsControl {
    Segments(Vec<(String, bool, Message)>),
    /// Três cartões com mini janela do leitor: a preferência escolhida e o
    /// tema resolvido para o cartão Sistema.
    Theme {
        selected: ThemePref,
        system_theme: Theme,
    },
    /// Seletor de idioma: lista suspensa com todos os idiomas de `Lang::ALL`.
    Language(Lang),
    Switch(bool),
    #[cfg(target_os = "macos")]
    Dot(Color),
    /// Valor em `label_2` à direita, como a versão instalada.
    Value(String),
    /// Par de botões na linha: (rótulo, mensagem, é o primário).
    Buttons(Vec<(String, Message, bool)>),
}

/// Uma linha da coluna, antes de virar widget: rótulo, dica opcional, controle
/// e, quando a linha inteira é o alvo, a mensagem do clique.
#[derive(Debug, Clone)]
struct SettingsRowSpec {
    label: String,
    hint: Option<&'static str>,
    control: Option<SettingsControl>,
    press: Option<Message>,
}

impl SettingsRowSpec {
    fn new(label: impl Into<String>, control: Option<SettingsControl>) -> Self {
        Self {
            label: label.into(),
            hint: None,
            control,
            press: None,
        }
    }

    fn hint(mut self, hint: &'static str) -> Self {
        self.hint = Some(hint);
        self
    }

    fn press(mut self, message: Message) -> Self {
        self.press = Some(message);
        self
    }

    fn height(&self) -> f32 {
        if self.hint.is_some() {
            return SETTINGS_ROW_HINT_H;
        }
        match self.control {
            Some(SettingsControl::Theme { .. }) => SETTINGS_ROW_THEME_H,
            Some(SettingsControl::Segments(_) | SettingsControl::Language(_)) => {
                SETTINGS_ROW_TALL_H
            }
            Some(SettingsControl::Buttons(_)) => SETTINGS_ROW_CONFIRM_H,
            Some(SettingsControl::Switch(_)) => SETTINGS_ROW_SWITCH_H,
            _ => SETTINGS_ROW_H,
        }
    }

    /// A busca casa no rótulo e na dica, sem diferenciar maiúsculas — quem
    /// digita "rolagem" não precisa saber que a linha diz "Rolagem contínua".
    fn matches(&self, query: &str) -> bool {
        self.label.to_lowercase().contains(query)
            || self
                .hint
                .is_some_and(|hint| hint.to_lowercase().contains(query))
    }
}

/// Uma seção da coluna: o nome que o trilho mostra e as linhas na ordem.
#[derive(Debug, Clone)]
struct SettingsGroupSpec {
    section: SettingsSection,
    rows: Vec<SettingsRowSpec>,
}

/// Onde a linha começa dentro do painel rolável: a busca global rola até
/// aqui quando uma linha é escolhida nos resultados. Sai do mesmo modelo que
/// desenha a seção, então os dois nunca divergem.
pub(crate) fn settings_row_anchor(
    settings: &SettingsPanel,
    view_mode: Option<ViewMode>,
    t: Tokens,
    section: SettingsSection,
    row: usize,
) -> f32 {
    let groups = settings_groups(settings, view_mode, t);
    let Some(group) = groups.iter().find(|group| group.section == section) else {
        return 0.0;
    };
    let mut y = SETTINGS_MAIN_TOP + SETTINGS_TOPBAR_H + SETTINGS_TOPBAR_GAP + SETTINGS_SEC_H;
    for (i, spec) in group.rows.iter().enumerate() {
        if i == row {
            break;
        }
        y += spec.height() + 1.0;
    }
    y
}

/// Configurações (Ajuda → Configurações): a vista cobre o painel do documento
/// e deixa a barra da janela no lugar — o respiro de `top` é a altura do chrome
/// acima do painel, então abrir a vista não remonta a barra nem a faixa de abas.
fn settings_layer<'a>(
    settings: &'a SettingsPanel,
    view_mode: Option<ViewMode>,
    viewport: Option<Viewport>,
    top: f32,
    t: Tokens,
) -> Element<'a, Message> {
    let (t_side, t_main) = if settings.enter_frame == 0 {
        (t, t)
    } else {
        let faded = t.faded(settings.enter_progress());
        if settings.enter_all {
            (faded, faded)
        } else {
            (t, faded)
        }
    };
    let view = row![
        settings_sidebar(settings, t_side),
        settings_divider(t),
        settings_main(settings, view_mode, viewport, t_main),
    ]
    .width(Length::Fill)
    .height(Length::Fill);
    // `Idle` mantém a superfície opaca para o `Stack`: sem uma interação
    // própria, o cursor atravessa e hover/roda/tooltips chegam ao painel sob
    // a vista — no Início, os cartões de recentes abrem dica por cima dela.
    let surface = container(
        mouse_area(view)
            .interaction(mouse::Interaction::Idle)
            .on_press(Message::PrintNop),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .style(kiri::settings_view_style(t));
    column![Space::new().height(Length::Fixed(top)), surface]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

/// Fio vertical entre a sidebar e o painel de conteúdo.
fn settings_divider(t: Tokens) -> Element<'static, Message> {
    container(Space::new())
        .width(Length::Fixed(1.0))
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(t.hairline)),
            ..container::Style::default()
        })
        .into()
}

/// Sidebar da vista: título, busca e o índice de seções. Durante uma busca,
/// que cruza todas as seções, nenhum item fica marcado — não há posição.
fn settings_sidebar<'a>(settings: &'a SettingsPanel, t: Tokens) -> Element<'a, Message> {
    let title = container(styled(
        t.lang.pick("Ajustes", "Settings"),
        kiri::TextKind::Title3,
        true,
        t.ink,
    ))
    .padding(Padding {
        top: 0.0,
        right: 8.0,
        bottom: 10.0,
        left: 8.0,
    });

    let mut field = crate::ui::field::search_field(
        t,
        &settings.query,
        t.lang.pick("Buscar ajustes", "Search settings"),
    )
    .id(settings_search_id())
    .on_input(Message::SettingsQuery)
    .tone(crate::ui::button::Tone::Neutral)
    .width(Length::Fill);
    if !settings.query.is_empty() {
        field = field.trailing(
            crate::ui::button::icon(t, "x")
                .size(crate::ui::Size::Mini)
                .on_press(Message::SettingsQuery(String::new()))
                .view(),
        );
    }
    let search = container(field.view())
        .width(Length::Fill)
        .padding(Padding {
            top: 0.0,
            right: 0.0,
            bottom: 12.0,
            left: 0.0,
        });

    let mut items = column![].spacing(2).width(Length::Fill);
    let current = settings.active_section();
    for section in SettingsSection::all() {
        let active = current == Some(section);
        let color = if active { t.ink } else { t.muted };
        let line = row![
            kiri::ori_icon(settings_section_icon(section), SETTINGS_NAV_ICON, color),
            styled(
                settings_section_label(section, t.lang),
                kiri::TextKind::Body,
                active,
                color,
            ),
        ]
        .spacing(SETTINGS_NAV_ICON_GAP)
        .align_y(Alignment::Center);
        items = items.push(
            button(
                container(line)
                    .width(Length::Fill)
                    .height(Length::Fixed(SETTINGS_NAV_ITEM_H))
                    .align_y(Alignment::Center)
                    .padding(Padding {
                        top: 0.0,
                        right: SETTINGS_NAV_ITEM_PAD,
                        bottom: 0.0,
                        left: SETTINGS_NAV_ITEM_PAD,
                    }),
            )
            .width(Length::Fill)
            .padding(Padding::from(0))
            .style(kiri::settings_nav_style(t, active))
            .on_press(Message::SettingsSection(section)),
        );
    }

    // O índice rola sozinho: em janela baixa os últimos itens ficariam fora
    // da sidebar, e o painel só mostra a seção ativa.
    let items = scrollable(items)
        .direction(scrollable::Direction::Vertical(
            scrollable::Scrollbar::new()
                .width(SETTINGS_SCROLL_W)
                .scroller_width(SETTINGS_SCROLL_THUMB)
                .margin(2.0),
        ))
        .style(kiri::scroll_style(t))
        .height(Length::Fill);
    container(column![title, search, items])
        .width(Length::Fixed(SETTINGS_NAV_W))
        .height(Length::Fill)
        .padding(Padding {
            top: SETTINGS_MAIN_TOP,
            right: SETTINGS_NAV_PAD,
            bottom: 20.0,
            left: SETTINGS_NAV_PAD,
        })
        .style(kiri::settings_rail_style(t))
        .into()
}

/// Painel de conteúdo: o X no topo e a coluna centralizada de largura máxima
/// 620. Só a seção ativa aparece; a busca mostra resultados de todas.
fn settings_main<'a>(
    settings: &'a SettingsPanel,
    view_mode: Option<ViewMode>,
    viewport: Option<Viewport>,
    t: Tokens,
) -> Element<'a, Message> {
    let width = settings_column_width(viewport);
    let topbar = container(
        row![
            Space::new().width(Length::Fill),
            button(kiri::ori_icon("x", SETTINGS_NAV_ICON, t.muted))
                .padding(6)
                .style(kiri::bar_btn_style(t, false))
                .on_press(Message::ToggleSettings),
        ]
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .height(Length::Fixed(SETTINGS_TOPBAR_H))
    .align_y(Alignment::Center);

    let query = settings.query.trim().to_lowercase();
    let content = if query.is_empty() {
        settings_active_section(settings, view_mode, t)
    } else {
        settings_results(settings, view_mode, t, &query)
    };

    let inner = container(
        column![topbar, content]
            .spacing(SETTINGS_TOPBAR_GAP)
            .width(Length::Fill),
    )
    .width(Length::Fixed(width))
    .padding(Padding {
        top: SETTINGS_MAIN_TOP,
        right: 0.0,
        bottom: SETTINGS_MAIN_BOTTOM,
        left: 0.0,
    });
    let centered = container(inner)
        .width(Length::Fill)
        .align_x(Alignment::Center);
    scrollable(centered)
        .id(settings_scroll_id())
        .direction(scrollable::Direction::Vertical(
            scrollable::Scrollbar::new()
                .width(SETTINGS_SCROLL_W)
                .scroller_width(SETTINGS_SCROLL_THUMB)
                .margin(2.0),
        ))
        .style(kiri::scroll_style(t))
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

/// Largura da coluna de conteúdo: o que sobra da janela depois da sidebar,
/// dos dois respiros laterais e do trilho da barra de rolagem, presa ao teto
/// de 620 e ao piso de 320. Sem viewport conhecido (o Início não rastreia a
/// janela) vale o teto.
fn settings_column_width(viewport: Option<Viewport>) -> f32 {
    let Some(viewport) = viewport else {
        return SETTINGS_CONTENT_W;
    };
    (viewport.width - SETTINGS_NAV_W - 2.0 * SETTINGS_PAD - SETTINGS_SCROLL_W)
        .clamp(SETTINGS_CONTENT_MIN_W, SETTINGS_CONTENT_W)
}

/// Título de seção: 19/26 em Semibold, um degrau acima do título da vista.
fn settings_section_title(label: &str, t: Tokens) -> Element<'static, Message> {
    text(label.to_string())
        .size(19)
        .line_height(iced::Pixels(26.0))
        .font(crate::font::inter(font::Weight::Semibold))
        .color(t.ink)
        .into()
}

/// Descrição da seção: 13/18 em `label_2`.
fn settings_section_subtitle(desc: &str, t: Tokens) -> Element<'static, Message> {
    text(desc.to_string())
        .size(13)
        .line_height(iced::Pixels(18.0))
        .font(crate::font::inter(font::Weight::Normal))
        .color(t.muted)
        .into()
}

/// Seção ativa: cabeçalho com título e descrição e o cartão de linhas.
fn settings_active_section<'a>(
    settings: &'a SettingsPanel,
    view_mode: Option<ViewMode>,
    t: Tokens,
) -> Element<'a, Message> {
    let groups = settings_groups(settings, view_mode, t);
    let Some(group) = groups
        .iter()
        .find(|group| group.section == settings.section)
        .or_else(|| groups.first())
    else {
        return settings_empty(t);
    };
    let rows: Vec<(usize, &SettingsRowSpec)> = group.rows.iter().enumerate().collect();
    let flash = settings.flash.as_ref().and_then(|flash| {
        (flash.section == group.section).then(|| {
            (
                flash.row,
                flash.frame as f32 / crate::session::SETTINGS_FLASH_FRAMES as f32,
            )
        })
    });
    let head = column![
        settings_section_title(settings_section_label(group.section, t.lang), t),
        settings_section_subtitle(settings_section_desc(group.section, t.lang), t),
    ]
    .spacing(SETTINGS_DESC_GAP)
    .width(Length::Fill);
    column![head, settings_card(group.section, &rows, t, flash)]
        .spacing(SETTINGS_HEAD_GAP)
        .width(Length::Fill)
        .into()
}

/// Resultados da busca global: todos os ajustes que casam, agrupados por
/// seção. Clicar numa linha leva à seção certa e a destaca.
fn settings_results<'a>(
    settings: &'a SettingsPanel,
    view_mode: Option<ViewMode>,
    t: Tokens,
    query: &str,
) -> Element<'a, Message> {
    let mut col = column![settings_section_title(
        t.lang.pick("Resultados", "Results"),
        t
    )]
    .spacing(22)
    .width(Length::Fill);
    let mut shown = 0usize;
    for group in settings_groups(settings, view_mode, t) {
        let rows: Vec<(usize, &SettingsRowSpec)> = group
            .rows
            .iter()
            .enumerate()
            .filter(|(_, row)| row.matches(query))
            .collect();
        if rows.is_empty() {
            continue;
        }
        shown += 1;
        let head = row![
            kiri::ori_icon(settings_section_icon(group.section), 14.0, t.muted),
            text(settings_section_label(group.section, t.lang).to_string())
                .size(12)
                .line_height(iced::Pixels(16.0))
                .font(crate::font::inter(font::Weight::Semibold))
                .color(t.muted),
        ]
        .spacing(7)
        .align_y(Alignment::Center);
        let mut card = column![].width(Length::Fill);
        for (i, (row_idx, row)) in rows.iter().enumerate() {
            if i > 0 {
                card = card.push(settings_rule(t));
            }
            card = card.push(settings_result_row(group.section, *row_idx, row, t));
        }
        let card = container(card)
            .width(Length::Fill)
            .style(kiri::settings_group_style(t))
            .clip(true);
        col = col.push(column![head, card].spacing(8).width(Length::Fill));
    }
    if shown == 0 {
        return settings_empty(t);
    }
    col.into()
}

/// Linha de resultado: rótulo, dica opcional e chevron; o clique abre a seção
/// e destaca a linha original.
fn settings_result_row(
    section: SettingsSection,
    row_idx: usize,
    row: &SettingsRowSpec,
    t: Tokens,
) -> Element<'static, Message> {
    let mut text_col = column![settings_label(row.label.clone(), t)].spacing(SETTINGS_ROW_TEXT_GAP);
    if let Some(hint) = row.hint {
        text_col = text_col.push(styled(hint, kiri::TextKind::Callout, false, t.muted));
    }
    let line = row![
        text_col.width(Length::Fill),
        kiri::ori_icon("chevron-right", 14.0, t.muted),
    ]
    .spacing(SETTINGS_ROW_CONTROL_GAP)
    .align_y(Alignment::Center)
    .width(Length::Fill);
    button(
        container(line)
            .width(Length::Fill)
            .padding(Padding::from([14.0, SETTINGS_ROW_PAD])),
    )
    .width(Length::Fill)
    .padding(Padding::from(0))
    .style(kiri::settings_row_style(t, 0.0))
    .on_press(Message::SettingsOpenRow {
        section,
        row: row_idx,
    })
    .into()
}

/// Cartão da seção: linhas separadas por fio de largura total, cantos de 12.
fn settings_card(
    section: SettingsSection,
    rows: &[(usize, &SettingsRowSpec)],
    t: Tokens,
    flash: Option<(usize, f32)>,
) -> Element<'static, Message> {
    let mut card = column![].width(Length::Fill);
    for (i, (row_idx, row)) in rows.iter().enumerate() {
        if i > 0 {
            card = card.push(settings_rule(t));
        }
        let row_flash = flash
            .filter(|(idx, _)| idx == row_idx)
            .map_or(0.0, |(_, a)| a);
        let _ = section;
        card = card.push(settings_row(row, t, row_flash));
    }
    container(card)
        .width(Length::Fill)
        .style(kiri::settings_group_style(t))
        .clip(true)
        .into()
}

/// Fio entre duas linhas do cartão: 1 px de `hairline_soft`, de largura total.
fn settings_rule(t: Tokens) -> Element<'static, Message> {
    container(Space::new().width(Length::Fill))
        .width(Length::Fill)
        .height(Length::Fixed(1.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(t.hairline_soft)),
            ..container::Style::default()
        })
        .into()
}

/// Rótulo da linha: corpo 13 em Medium, um degrau acima da dica e um abaixo do
/// título da vista — a hierarquia fica no peso, sem inventar mais um tamanho.
fn settings_label<'a>(
    label: impl iced::widget::text::IntoFragment<'a>,
    t: Tokens,
) -> Element<'a, Message> {
    let style = kiri::text_style(kiri::TextKind::Body, false);
    text(label)
        .size(style.size)
        .line_height(style.line_height)
        .font(crate::font::inter(font::Weight::Medium))
        .color(t.ink)
        .into()
}

/// Linha da coluna: rótulo (e dica) à esquerda, valor ou controle à direita. A
/// altura é fixa pelo mesmo motivo do trilho — a rolagem conta com ela.
fn settings_row(spec: &SettingsRowSpec, t: Tokens, flash: f32) -> Element<'static, Message> {
    let mut text_col =
        column![settings_label(spec.label.clone(), t)].spacing(SETTINGS_ROW_TEXT_GAP);
    if let Some(hint) = spec.hint {
        text_col = text_col.push(styled(hint, kiri::TextKind::Callout, false, t.muted));
    }
    // O rótulo fica com a sobra da linha, não com a largura natural: o `row` do
    // iced mede primeiro quem não é `Fill`, então o controle entra com o tamanho
    // inteiro e a frase longa — a do "Esquecer diários" passa de 500 px — quebra
    // dentro da linha em vez de empurrar o controle para fora do recorte.
    //
    // O par de botões é a exceção e fica embaixo do texto: ao lado dele sobram
    // ~110 px para a frase na coluna mínima de 320, e o fim dela desaparece. Com
    // o par embaixo o rótulo recebe a linha inteira em qualquer largura.
    let content: Element<'static, Message> = match spec.control.as_ref() {
        Some(SettingsControl::Theme {
            selected,
            system_theme,
        }) => column![
            text_col.width(Length::Fill),
            settings_theme_cards(*selected, *system_theme, t),
        ]
        .spacing(SETTINGS_ROW_CONTROL_GAP)
        .width(Length::Fill)
        .into(),
        Some(SettingsControl::Buttons(buttons)) => column![
            text_col.width(Length::Fill),
            container(settings_buttons(buttons.clone(), t))
                .width(Length::Fill)
                .align_x(Alignment::End),
        ]
        .spacing(SETTINGS_ROW_CONTROL_GAP)
        .width(Length::Fill)
        .into(),
        control => {
            let mut line = row![text_col.width(Length::Fill)]
                .spacing(SETTINGS_ROW_CONTROL_GAP)
                .align_y(Alignment::Center)
                .width(Length::Fill);
            if let Some(control) = control {
                line = line.push(settings_control(control, t));
            }
            line.into()
        }
    };
    let inner = container(content)
        .width(Length::Fill)
        .height(Length::Fixed(spec.height()))
        .align_y(Alignment::Center)
        .padding(Padding::from([0.0, SETTINGS_ROW_PAD]))
        .style(move |_| container::Style {
            background: (flash > 0.01).then_some(Background::Color(Color {
                a: t.accent_bg.a * flash,
                ..t.accent_bg
            })),
            ..container::Style::default()
        });
    match &spec.press {
        Some(message) => button(inner)
            .width(Length::Fill)
            .padding(Padding::from(0))
            .style(kiri::settings_row_style(t, flash))
            .on_press(message.clone())
            .into(),
        None => inner.into(),
    }
}

/// Controle à direita da linha.
fn settings_control(control: &SettingsControl, t: Tokens) -> Element<'static, Message> {
    match control {
        SettingsControl::Segments(options) => settings_segments(t, options.clone()),
        SettingsControl::Theme {
            selected,
            system_theme,
        } => settings_theme_cards(*selected, *system_theme, t),
        SettingsControl::Language(lang) => settings_language_picker(*lang, t),
        SettingsControl::Switch(on) => settings_switch(t, *on),
        #[cfg(target_os = "macos")]
        SettingsControl::Dot(color) => status_dot(*color),
        SettingsControl::Value(value) => {
            styled(value.clone(), kiri::TextKind::Body, false, t.muted)
        }
        SettingsControl::Buttons(buttons) => settings_buttons(buttons.clone(), t),
    }
}

/// Seletor de tema: três cartões de mini janela do leitor na ordem Claro,
/// Escuro, Sistema (`ThemePref::ALL`). O cartão Sistema desenha o tema
/// resolvido para o SO e uma legenda discreta diz qual está valendo agora.
fn settings_theme_cards(
    selected: ThemePref,
    system_theme: Theme,
    t: Tokens,
) -> Element<'static, Message> {
    let mut cards = row![].spacing(12).width(Length::Fill);
    for pref in ThemePref::ALL {
        let (label, preview, note) = match pref {
            ThemePref::Light => (
                t.lang.pick("Claro", "Light").to_string(),
                Theme::Light,
                None,
            ),
            ThemePref::Dark => (t.lang.pick("Escuro", "Dark").to_string(), Theme::Dark, None),
            ThemePref::System => (
                t.lang.pick("Sistema", "System").to_string(),
                system_theme,
                Some(match system_theme {
                    Theme::Light => t.lang.pick("Agora: claro", "Now: light"),
                    Theme::Dark => t.lang.pick("Agora: escuro", "Now: dark"),
                }),
            ),
        };
        cards = cards.push(theme_card(pref, label, preview, note, pref == selected, t));
    }
    cards.into()
}

/// Um cartão do seletor: mini janela, rótulo e legenda ocupam a mesma altura
/// nos três, com ou sem legenda, para a fileira não dançar. O check repete a
/// seleção sem depender só da cor.
fn theme_card(
    pref: ThemePref,
    label: String,
    preview: Theme,
    note: Option<&'static str>,
    selected: bool,
    t: Tokens,
) -> Element<'static, Message> {
    let mut label_row = row![settings_label(label, t), Space::new().width(Length::Fill)]
        .spacing(6)
        .align_y(Alignment::Center)
        .height(Length::Fixed(SETTINGS_THEME_LABEL_H));
    if selected {
        label_row = label_row.push(kiri::ori_icon("check", 14.0, t.accent));
    }
    let caption: Element<'static, Message> = match note {
        Some(note) => styled(note, kiri::TextKind::Footnote, false, t.muted),
        None => Space::new().into(),
    };
    let caption = container(caption)
        .width(Length::Fill)
        .height(Length::Fixed(SETTINGS_THEME_CAPTION_H))
        .align_y(Alignment::Center);
    let foot = column![label_row, caption]
        .spacing(SETTINGS_THEME_CAPTION_GAP)
        .width(Length::Fill);
    let content = column![theme_preview(preview, t.lang, t.chrome.a), foot]
        .spacing(SETTINGS_THEME_GAP)
        .width(Length::Fill);
    button(
        container(content)
            .width(Length::Fill)
            .height(Length::Fixed(SETTINGS_THEME_CARD_H))
            .padding(Padding::from(SETTINGS_THEME_CARD_PAD)),
    )
    .width(Length::Fill)
    .padding(Padding::from(0))
    .style(kiri::theme_card_style(t, selected))
    .on_press(Message::SetTheme(pref))
    .into()
}

/// Mini janela do leitor: barra em `chrome`, mesa em `bg`, folha branca com
/// linhas de texto e um destaque amarelo. As cores saem dos tokens do tema
/// pré-visualizado; a folha e a tinta da página não seguem o tema escuro.
fn theme_preview(theme: Theme, lang: Lang, alpha: f32) -> Element<'static, Message> {
    let p = Tokens::for_theme(theme, lang).faded(alpha);
    let ink = Color {
        a: alpha,
        ..kiri::THEME_PAGE_INK
    };
    let ink_soft = Color {
        a: alpha,
        ..kiri::THEME_PAGE_INK_SOFT
    };
    let bar = container(
        row![
            theme_preview_dot(4.0, p.muted),
            Space::new().width(Length::Fill),
            container(Space::new())
                .width(Length::Fixed(18.0))
                .height(Length::Fixed(3.0))
                .style(move |_| container::Style {
                    background: Some(Background::Color(p.surface)),
                    border: Border {
                        radius: 99.0.into(),
                        ..Border::default()
                    },
                    ..container::Style::default()
                }),
            Space::new().width(Length::Fill),
            theme_preview_dot(4.0, p.muted),
        ]
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .height(Length::Fixed(13.0))
    .padding(Padding::from([0.0, 5.0]))
    .align_y(Alignment::Center)
    .style(kiri::theme_preview_bar_style(p));
    let rule = container(Space::new())
        .width(Length::Fill)
        .height(Length::Fixed(1.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(p.line)),
            ..container::Style::default()
        });
    let sheet = container(
        column![
            theme_preview_line(6, 2.5, ink),
            theme_preview_line(9, 2.0, ink_soft),
            theme_preview_line(7, 2.0, ink_soft),
            theme_preview_highlight(5, ink, p.mark),
            theme_preview_line(8, 2.0, ink_soft),
            theme_preview_line(6, 2.0, ink_soft),
        ]
        .spacing(3.0)
        .width(Length::Fill),
    )
    .width(Length::FillPortion(6))
    .height(Length::Fill)
    .padding(Padding::from([5.0, 5.0]))
    .style(kiri::theme_preview_page_style(p));
    let body = container(
        row![
            Space::new().width(Length::FillPortion(2)),
            sheet,
            Space::new().width(Length::FillPortion(2)),
        ]
        .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .padding(Padding {
        top: 6.0,
        right: 0.0,
        bottom: 5.0,
        left: 0.0,
    });
    container(
        column![bar, rule, body]
            .width(Length::Fill)
            .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fixed(SETTINGS_THEME_PREVIEW_H))
    .padding(1)
    .clip(true)
    .style(kiri::theme_preview_window_style(p))
    .into()
}

fn theme_preview_dot(size: f32, color: Color) -> Element<'static, Message> {
    container(Space::new())
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .style(move |_| container::Style {
            background: Some(Background::Color(color)),
            border: Border {
                radius: 99.0.into(),
                ..Border::default()
            },
            ..container::Style::default()
        })
        .into()
}

/// Linha de texto da folha, com largura em décimos da largura interna.
fn theme_preview_line(width: u16, height: f32, color: Color) -> Element<'static, Message> {
    let mut strip = row![container(Space::new())
        .width(Length::FillPortion(width))
        .height(Length::Fixed(height))
        .style(move |_| container::Style {
            background: Some(Background::Color(color)),
            border: Border {
                radius: 1.0.into(),
                ..Border::default()
            },
            ..container::Style::default()
        })]
    .width(Length::Fill);
    if width < 10 {
        strip = strip.push(Space::new().width(Length::FillPortion(10 - width)));
    }
    strip.into()
}

/// Destaque da folha: barra amarela com uma linha de tinta por dentro, como
/// o realce do leitor.
fn theme_preview_highlight(width: u16, ink: Color, mark: Color) -> Element<'static, Message> {
    let highlight = container(
        container(Space::new())
            .width(Length::Fill)
            .height(Length::Fixed(1.5))
            .style(move |_| container::Style {
                background: Some(Background::Color(ink)),
                border: Border {
                    radius: 1.0.into(),
                    ..Border::default()
                },
                ..container::Style::default()
            }),
    )
    .height(Length::Fixed(5.0))
    .padding(Padding::from([0.0, 1.0]))
    .align_y(Alignment::Center)
    .style(move |_| container::Style {
        background: Some(Background::Color(mark)),
        border: Border {
            radius: 1.0.into(),
            ..Border::default()
        },
        ..container::Style::default()
    });
    let mut strip = row![highlight.width(Length::FillPortion(width))].width(Length::Fill);
    if width < 10 {
        strip = strip.push(Space::new().width(Length::FillPortion(10 - width)));
    }
    strip.into()
}

/// Rótulo dentro de uma pílula de botão. O `button` do iced encosta o conteúdo
/// no topo do próprio corpo, não no centro: com altura fixa e padding vertical
/// zero, o rótulo de 16 dentro de um controle de 28 sai 5 px acima da linha
/// média. Quem centraliza é o contêiner, e a altura sai dele — por isso o botão
/// não leva `.height()`, que voltaria a esticar o conteúdo até o topo.
fn settings_pill<'a>(
    content: impl Into<Element<'a, Message>>,
    height: f32,
    h_pad: f32,
) -> iced::widget::button::Button<'a, Message> {
    button(
        container(content)
            .height(Length::Fixed(height))
            .align_y(Alignment::Center)
            .padding(Padding::from([0.0, h_pad])),
    )
    .padding(Padding::from(0))
}

/// Par de botões da linha (confirmar/cancelar o esquecimento dos diários). O
/// primário é o que age; o outro fica fantasma, como no cartão de recuperação.
fn settings_buttons(buttons: Vec<(String, Message, bool)>, t: Tokens) -> Element<'static, Message> {
    let mut row = row![].spacing(8).align_y(Alignment::Center);
    for (label, message, primary) in buttons {
        let btn = settings_pill(
            text(label).size(13),
            kiri::control_height(kiri::ControlHeight::Alert),
            12.0,
        )
        .on_press(message);
        row = row.push(if primary {
            btn.style(kiri::panel_primary_style(t, false))
        } else {
            btn.style(kiri::hud_ghost_style(t))
        });
    }
    row.into()
}

/// Segmentado do grupo: trilho `fill_1` do tamanho dos rótulos, porque um
/// segmentado de largura cheia lê como barra de abas.
fn settings_segments(
    t: Tokens,
    options: Vec<(String, bool, Message)>,
) -> Element<'static, Message> {
    let pills: Vec<Element<'static, Message>> = options
        .into_iter()
        .map(|(label, active, message)| {
            settings_pill(
                styled(label, kiri::TextKind::Body, active, t.ink),
                SETTINGS_SEG_H,
                10.0,
            )
            .style(kiri::settings_seg_style(t, active))
            .on_press(message)
            .into()
        })
        .collect();
    container(row(pills))
        .padding(Padding::from(SETTINGS_SEG_TRACK_PAD))
        .style(kiri::settings_seg_track_style(t))
        .into()
}

/// Seletor de idioma: lista suspensa com `Lang::ALL`. O nome aparece na
/// própria língua, então o seletor já é legível para quem não fala o idioma
/// atual; um idioma novo entra em `Lang::ALL` sem mexer aqui.
fn settings_language_picker(lang: Lang, t: Tokens) -> Element<'static, Message> {
    pick_list(Lang::ALL.to_vec(), Some(lang), Message::SetLang)
        .text_size(13)
        .padding(Padding::from([6.0, 10.0]))
        .width(Length::Fixed(184.0))
        .style(kiri::pick_list_style(t))
        .menu_style(kiri::pick_list_menu_style(t))
        .into()
}

/// Interruptor da linha: pista de 32×18, sem evento próprio — quem responde ao
/// clique é a linha inteira.
fn settings_switch(t: Tokens, on: bool) -> Element<'static, Message> {
    let knob = container(
        Space::new()
            .width(Length::Fixed(14.0))
            .height(Length::Fixed(14.0)),
    )
    .style(move |_| container::Style {
        background: Some(Background::Color(t.bg)),
        border: Border {
            color: t.hairline,
            width: 1.0,
            radius: 99.0.into(),
            ..Border::default()
        },
        ..container::Style::default()
    });
    container(
        row![
            Space::new().width(Length::Fixed(if on { 12.0 } else { 2.0 })),
            knob
        ]
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([SETTINGS_SWITCH_PAD, SETTINGS_SWITCH_PAD]))
    .width(Length::Fixed(SETTINGS_SWITCH_W))
    .height(Length::Fixed(SETTINGS_SWITCH_TRACK_H))
    .style(kiri::switch_style(t, on))
    .into()
}

/// Estado vazio da busca: a frase diz o que aconteceu, a dica diz o que fazer.
fn settings_empty(t: Tokens) -> Element<'static, Message> {
    column![
        styled(
            t.lang
                .pick("Nenhum ajuste encontrado.", "No setting found."),
            kiri::TextKind::Body,
            false,
            t.ink
        ),
        styled(
            t.lang.pick("Tente outro termo.", "Try another word."),
            kiri::TextKind::Callout,
            false,
            t.muted
        ),
    ]
    .spacing(2)
    .padding(Padding {
        top: 8.0,
        right: 0.0,
        bottom: 8.0,
        left: SETTINGS_ROW_PAD,
    })
    .into()
}

/// As seções da vista, na ordem do trilho. Tudo o que é texto sai de
/// `lang.pick` e todo controle entrega a mesma `Message` de antes: esta função
/// troca o desenho, não o comportamento.
#[allow(clippy::too_many_lines)]
fn settings_groups(
    settings: &SettingsPanel,
    view_mode: Option<ViewMode>,
    t: Tokens,
) -> Vec<SettingsGroupSpec> {
    let mut groups = Vec::new();

    groups.push(SettingsGroupSpec {
        section: SettingsSection::Appearance,
        rows: vec![SettingsRowSpec::new(
            t.lang.pick("Tema", "Theme"),
            Some(SettingsControl::Theme {
                selected: settings.theme_pref,
                system_theme: resolve_theme(ThemePref::System, settings.os_dark),
            }),
        )],
    });

    let mut reading = Vec::new();
    if let Some(mode) = view_mode {
        let continuous = mode == ViewMode::Continuous;
        reading.push(
            SettingsRowSpec::new(
                t.lang.pick("Rolagem contínua", "Continuous scroll"),
                Some(SettingsControl::Switch(continuous)),
            )
            .hint(t.lang.pick(
                "Páginas emendadas, uma após a outra.",
                "Pages stitched one after another.",
            ))
            .press(Message::SetViewMode(if continuous {
                ViewMode::Single
            } else {
                ViewMode::Continuous
            })),
        );
    }
    reading.push(
        SettingsRowSpec::new(
            t.lang
                .pick("Definir como leitor padrão…", "Set as default reader…"),
            None,
        )
        .press(Message::SetDefaultReader),
    );
    groups.push(SettingsGroupSpec {
        section: SettingsSection::Reading,
        rows: reading,
    });

    #[cfg(target_os = "macos")]
    {
        let (label, color) = match settings.permissions {
            PermissionsState::Checking => (
                t.lang.pick(
                    "Downloads: verificando acesso…",
                    "Downloads: checking access…",
                ),
                t.muted,
            ),
            PermissionsState::Accessible => (
                t.lang
                    .pick("Downloads: acesso liberado.", "Downloads: access granted."),
                t.ok,
            ),
            PermissionsState::Denied => (
                t.lang
                    .pick("Downloads: acesso negado.", "Downloads: access denied."),
                t.danger,
            ),
            PermissionsState::Unavailable => (
                t.lang.pick(
                    "Downloads: acesso não disponível.",
                    "Downloads: access unavailable.",
                ),
                t.muted,
            ),
        };
        let mut rows = vec![SettingsRowSpec::new(
            label,
            Some(SettingsControl::Dot(color)),
        )];
        if settings.permissions == PermissionsState::Denied {
            rows.push(
                SettingsRowSpec::new(t.lang.pick("Abrir Ajustes…", "Open Settings…"), None)
                    .press(Message::OpenPrivacySettings),
            );
        }
        groups.push(SettingsGroupSpec {
            section: SettingsSection::Permissions,
            rows,
        });
    }

    groups.push(SettingsGroupSpec {
        section: SettingsSection::Language,
        rows: vec![SettingsRowSpec::new(
            t.lang.pick("Interface", "Interface"),
            Some(SettingsControl::Language(t.lang)),
        )],
    });

    let mut recovery = Vec::new();
    if settings.forget_ask {
        recovery.push(SettingsRowSpec::new(
            t.lang.pick(
                "Apaga os diários sem sessão aberta. As marcações não salvas neles somem.",
                "Deletes journals with no open session. Their unsaved marks are lost.",
            ),
            Some(SettingsControl::Buttons(vec![
                (
                    t.lang.pick("Cancelar", "Cancel").to_string(),
                    Message::ForgetRecoveryAsk(false),
                    false,
                ),
                (
                    t.lang.pick("Esquecer", "Forget").to_string(),
                    Message::ForgetRecoveryConfirm,
                    true,
                ),
            ])),
        ));
    } else {
        recovery.push(
            SettingsRowSpec::new(
                t.lang.pick(
                    "Esquecer diários de recuperação…",
                    "Forget recovery journals…",
                ),
                None,
            )
            .press(Message::ForgetRecoveryAsk(true)),
        );
    }
    if let Some(status) = &settings.forget_status {
        recovery.push(SettingsRowSpec::new(status.clone(), None));
    }
    groups.push(SettingsGroupSpec {
        section: SettingsSection::Recovery,
        rows: recovery,
    });

    let mut updates = vec![
        SettingsRowSpec::new(
            t.lang.pick("Versão", "Version"),
            Some(SettingsControl::Value(
                env!("CARGO_PKG_VERSION").to_string(),
            )),
        ),
        SettingsRowSpec::new(
            t.lang.pick("Canal", "Channel"),
            Some(SettingsControl::Segments(vec![
                (
                    t.lang.pick("Estável", "Stable").to_string(),
                    settings.channel == Channel::Stable,
                    Message::SetChannel(Channel::Stable),
                ),
                (
                    "Nightly".to_string(),
                    settings.channel == Channel::Nightly,
                    Message::SetChannel(Channel::Nightly),
                ),
            ])),
        )
        .hint(channel_hint(t, settings.update.install_in_flight())),
    ];
    if let Some(ask) = &settings.downgrade_ask {
        updates.push(SettingsRowSpec::new(
            step_back_ask_text(t.lang, settings.channel, ask),
            Some(SettingsControl::Buttons(vec![
                (
                    t.lang.pick("Cancelar", "Cancel").to_string(),
                    Message::CancelDowngrade,
                    false,
                ),
                (
                    format!("{} {}", t.lang.pick("Instalar", "Install"), ask.tag),
                    Message::ConfirmDowngrade,
                    true,
                ),
            ])),
        ));
    }
    match &settings.update {
        // A pergunta de passo atrás já descreve o destino: repetir a linha da
        // oferta prometeria a mesma descida duas vezes, e "Você está
        // atualizado" ao lado dela diria o contrário do que a pergunta pede.
        UpdateState::Available(_) | UpdateState::Current if settings.downgrade_ask.is_some() => {}
        UpdateState::Checking => updates.push(SettingsRowSpec::new(
            t.lang
                .pick("Verificando atualização…", "Checking for updates…"),
            None,
        )),
        UpdateState::Current => updates.push(SettingsRowSpec::new(
            t.lang.pick("Você está atualizado.", "You're up to date."),
            None,
        )),
        UpdateState::Available(tag) => {
            updates.push(SettingsRowSpec::new(
                format!("{}: {tag}", offer_prefix(t, tag)),
                None,
            ));
            // O botão descreve a mesma direção da linha: um passo atrás instala
            // a versão de destino, não "atualiza".
            let (label, message): (String, Message) =
                if cfg!(any(target_os = "macos", target_os = "windows")) {
                    let label = if offer_is_step_back(tag) {
                        format!("{} {tag}", t.lang.pick("Instalar", "Install"))
                    } else {
                        t.lang.pick("Atualizar agora", "Update now").to_string()
                    };
                    (label, Message::InstallUpdate(tag.clone()))
                } else {
                    (
                        t.lang
                            .pick("Baixar na página da release", "Download from release page")
                            .to_string(),
                        Message::OpenReleasePage(tag.clone()),
                    )
                };
            updates.push(SettingsRowSpec::new(label, None).press(message));
        }
        UpdateState::Installing(tag) => updates.push(SettingsRowSpec::new(
            format!(
                "{} {tag}…",
                t.lang
                    .pick("Baixando e instalando", "Downloading and installing")
            ),
            None,
        )),
        UpdateState::Installed(tag) => {
            updates.push(SettingsRowSpec::new(
                format!(
                    "{tag} {}",
                    t.lang.pick(
                        "instalada. Reinicie para usar.",
                        "installed. Restart to use it."
                    )
                ),
                None,
            ));
            updates.push(
                SettingsRowSpec::new(t.lang.pick("Reiniciar agora", "Restart now"), None)
                    .press(Message::RestartToUpdate),
            );
        }
        UpdateState::InstallFailed(tag, error) => {
            updates.push(SettingsRowSpec::new(error.message(t.lang), None));
            updates.push(
                SettingsRowSpec::new(t.lang.pick("Tentar de novo", "Try again"), None)
                    .press(Message::InstallUpdate(tag.clone())),
            );
            updates.push(
                SettingsRowSpec::new(
                    t.lang.pick("Abrir página da release", "Open release page"),
                    None,
                )
                .press(Message::OpenReleasePage(tag.clone())),
            );
        }
        // Sem rede, ou canal nightly antes do primeiro build: o painel diz que
        // a checagem falhou e oferece repetir, em vez de ficar mudo.
        UpdateState::Failed => {
            updates.push(SettingsRowSpec::new(
                t.lang.pick(
                    "Não foi possível verificar a atualização.",
                    "Could not check for updates.",
                ),
                None,
            ));
            updates.push(
                SettingsRowSpec::new(t.lang.pick("Tentar de novo", "Try again"), None)
                    .press(Message::CheckUpdate),
            );
        }
        UpdateState::Idle => {}
    }
    groups.push(SettingsGroupSpec {
        section: SettingsSection::Updates,
        rows: updates,
    });

    groups
}

/// Fechar aba, Home ou a janela com marcações não salvas.
fn close_prompt_layer(t: Tokens) -> Element<'static, Message> {
    modal_centered(close_prompt_card(t), Message::CloseCancel)
}

fn close_prompt_card(t: Tokens) -> Element<'static, Message> {
    container(
        column![
            text(t.lang.pick("Marcações não salvas", "Unsaved marks")).size(16),
            text(t.lang.pick(
                "Fechar descarta as marcações desta sessão.",
                "Closing discards this session's marks."
            ))
            .size(13),
            row![
                Space::new().width(Length::Fill),
                crate::ui::action::ghost(t, text(t.lang.pick("Cancelar", "Cancel")).size(13))
                    .on_press(Message::CloseCancel)
                    .view(),
                crate::ui::action::ghost(t, text(t.lang.pick("Descartar", "Discard")).size(13))
                    .on_press(Message::CloseDiscard)
                    .view(),
                crate::ui::action::primary(
                    t,
                    text(t.lang.pick("Salvar cópia", "Save copy")).size(13)
                )
                .on_press(Message::CloseSave)
                .view(),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        ]
        .spacing(12),
    )
    .width(Length::Fixed(440.0))
    .padding(16)
    .style(crate::ui::card::style(t, crate::ui::card::Surface::Sheet))
    .into()
}

/// Só o estado da paleta — o overlay não pede Tabs/Ready.
fn palette_layer(palette: &PaletteState, t: Tokens) -> Element<'_, Message> {
    // Âncora no topo (Spotlight/VSCode), não no centro como os outros modais.
    modal_layer(
        palette_card(palette, t),
        Message::PaletteClose,
        (Alignment::Center, Alignment::Start),
        Padding {
            top: PALETTE_TOP,
            right: 0.0,
            bottom: 0.0,
            left: 0.0,
        },
    )
}

/// Título de 1 linha para a linha da paleta: outline e nota de marcador
/// truncam como no painel; o resto só colapsa whitespace (trechos já vêm
/// colapsados). A nota truncada é só o que a linha mostra — o texto gravado
/// continua inteiro no store.
fn palette_title(item: &PaletteItem) -> String {
    match item {
        PaletteItem::OutlineRow { title, .. } => outline_title(title),
        PaletteItem::BookmarkHit { note, label, .. } => match note {
            Some(note) => clip_one_line(note, ANNOT_ROW_CHARS),
            None => label.clone(),
        },
        _ => item
            .title()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" "),
    }
}

fn palette_card(palette: &PaletteState, t: Tokens) -> Element<'_, Message> {
    let placeholder = match palette.scope() {
        Some(AnnotScope::Page) => t.lang.pick("Buscar nesta página…", "Search on this page…"),
        Some(AnnotScope::Docs) => t
            .lang
            .pick("Buscar em todos os PDFs abertos…", "Search all open PDFs…"),
        None => t.lang.pick("Digite um comando…", "Type a command…"),
    };
    let query = text_input(placeholder, palette.query())
        .id(palette_input_id())
        .on_input(Message::PaletteQuery)
        .on_submit(Message::PaletteConfirm)
        .style(kiri::bar_input_style(t))
        .padding([8, 10])
        .size(14)
        .width(Length::Fill);
    let mut rows = column![].spacing(2);
    if palette.items().is_empty() {
        rows = rows.push(
            text(t.lang.pick("Nenhum resultado", "No results"))
                .size(13)
                .color(t.muted),
        );
    } else {
        for (i, item) in palette.items().iter().enumerate() {
            let selected = Some(i) == palette.selected();
            // Ação fora de contexto: o nome é conteúdo e continua legível em
            // `muted`; o glifo perde o acento e vai a `faint`, e o botão fica
            // sem `on_press` — clicar não despacha, só Enter revalida.
            let title_ink = if item.blocked() { t.muted } else { t.ink };
            let glyph_ink = if item.blocked() { t.faint } else { t.accent };
            let mut titlecol =
                column![text(palette_title(item)).size(13).color(title_ink)].spacing(1);
            // Segunda linha só com hint; sem isso a linha fica compacta.
            if let Some(sub) = item.subtitle() {
                let one_line = sub.split_whitespace().collect::<Vec<_>>().join(" ");
                if !one_line.is_empty() {
                    titlecol = titlecol.push(text(one_line).size(11).color(t.muted));
                }
            }
            let row = row![
                kiri::ori_icon(item.icon(), 16.0, glyph_ink),
                titlecol,
                Space::new().width(Length::Fill),
                text((i + 1).to_string()).size(11).color(title_ink),
            ]
            .spacing(8)
            .align_y(Alignment::Center)
            .width(Length::Fill);
            let entry = button(row)
                .width(Length::Fill)
                .padding(Padding::from([8, 10]))
                .style(kiri::panel_seg_style(t, selected));
            rows = rows.push(if item.blocked() {
                entry
            } else {
                entry.on_press(Message::PaletteSelect(i))
            });
        }
    }
    let list = container(
        scrollable(rows)
            .id(palette_scroll_id())
            .width(Length::Fill)
            .height(Length::Shrink),
    )
    .max_height(PALETTE_LIST_MAX_H)
    .width(Length::Fill);
    // O escopo fica visível acima do campo: sem ele, digitar esconde o recorte.
    let mut card = column![];
    if let Some(scope) = palette.scope() {
        card = card.push(text(scope.label(t.lang)).size(11).color(t.muted));
    }
    // O motivo das linhas bloqueadas vale para todas: uma linha, não doze.
    if let Some(note) = palette.blocked_note() {
        card = card.push(text(note).size(11).color(t.muted));
    }
    container(card.push(query).push(list).spacing(8))
        .width(Length::Fixed(560.0))
        .padding(12)
        .style(crate::ui::card::style(t, crate::ui::card::Surface::Popover))
        .into()
}

/// Texto do aviso de cópia: só a verificação lida afirma documento assinado;
/// indício pendente, verificação em curso ou ilegível fala em possibilidade e
/// verificação não concluída.
pub(crate) fn save_warning_copy(
    signatures: &Signatures,
    lang: crate::i18n::Lang,
) -> (&'static str, &'static str) {
    match signatures {
        Signatures::Read(analysis) if !analysis.signatures.is_empty() => (
            lang.pick("Documento assinado", "Signed document"),
            lang.pick(
                "Salvar marcações invalida a assinatura digital. Continuar?",
                "Saving marks invalidates the digital signature. Continue?",
            ),
        ),
        _ => (
            lang.pick("Possível assinatura, ainda não verificada", "Possible signature, not verified yet"),
            lang.pick(
                "A verificação de assinaturas não foi concluída. Salvar marcações pode invalidar uma assinatura digital. Continuar?",
                "Signature verification has not been completed. Saving marks may invalidate a digital signature. Continue?",
            ),
        ),
    }
}

/// Pergunta sim/não do aviso de assinatura; "Salvar mesmo assim" segue para o
/// diálogo de destino.
fn save_warning_card(ready: &Ready, t: Tokens) -> Element<'static, Message> {
    let (title, body) = save_warning_copy(&ready.signatures, t.lang);
    container(
        column![
            text(title).size(16),
            text(body).size(13),
            row![
                Space::new().width(Length::Fill),
                crate::ui::action::ghost(t, text(t.lang.pick("Voltar", "Back")).size(13))
                    .on_press(Message::SaveCopyCancelled)
                    .view(),
                crate::ui::action::primary(
                    t,
                    text(t.lang.pick("Salvar mesmo assim", "Save anyway")).size(13)
                )
                .on_press(Message::SaveCopyConfirmed)
                .view(),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        ]
        .spacing(12),
    )
    .width(Length::Fixed(440.0))
    .padding(16)
    .style(crate::ui::card::style(t, crate::ui::card::Surface::Sheet))
    .into()
}

/// Progresso Kiri: `PROGRESS_HEIGHT`, fill `accent` proporcional à página visível.
/// Tinta de marcações (F-MARC-04, issue #131): traço não-interativo de 3px em
/// 160 faixas, desenhado sobre a barra existente — sem clique, sem `Message` novo.
fn progress(ready: &Ready, t: Tokens) -> Element<'static, Message> {
    let n = ready.page_count().max(1);
    let done = (ready.visible.index() + 1).min(n);
    // Escala fixa em 1000 partes — sem overflow de `FillPortion` em docs grandes.
    let filled = ((done * 1000) / n).clamp(1, 1000) as u16;
    let mut bar = row![container(Space::new().width(Length::Fill))
        .width(Length::FillPortion(filled))
        .height(Length::Fixed(kiri::PROGRESS_HEIGHT))
        .style(move |_| container::Style {
            background: Some(Background::Color(t.accent)),
            ..container::Style::default()
        }),]
    .spacing(0);
    if filled < 1000 {
        bar = bar.push(
            Space::new()
                .width(Length::FillPortion(1000 - filled))
                .height(Length::Shrink),
        );
    }
    let base = container(bar)
        .width(Length::Fill)
        .height(Length::Fixed(kiri::PROGRESS_HEIGHT))
        .style(move |_| container::Style {
            background: Some(Background::Color(t.track)),
            ..container::Style::default()
        });
    let marks = ProgressMarks {
        annotations: ready.annotations.clone(),
        page_count: n,
        filled: filled as f32 / 1000.0,
        tokens: t,
    };
    stack![
        base,
        Canvas::new(marks)
            .width(Length::Fill)
            .height(Length::Fixed(kiri::PROGRESS_HEIGHT)),
    ]
    .into()
}

/// Tinta de presença das marcações na barra de progresso (CLA-57). Uma faixa
/// por fração de página; bucket com mais de uma marcação vira um traço único.
/// Marca sobre o preenchimento `accent` ganha borda de 1px `ink` (WCAG 1.4.11);
/// sobre o trilho, traço puro. Sem hit-test: `Program` não trata eventos.
struct ProgressMarks {
    annotations: Vec<crate::session::Annotation>,
    page_count: u32,
    filled: f32,
    tokens: Tokens,
}

impl Program<Message> for ProgressMarks {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &iced::Renderer,
        _theme: &iced::Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        const BUCKETS: u32 = 160;
        const TICK_W: f32 = 3.0;
        let y = (kiri::PROGRESS_HEIGHT - TICK_W) / 2.0;
        let mut frame = Frame::new(renderer, bounds.size());
        let mut occupied = [false; BUCKETS as usize];
        let mut colors = [None; BUCKETS as usize];
        for a in &self.annotations {
            let frac = (a.page.index() + 1) as f32 / self.page_count as f32;
            let bucket = ((frac * BUCKETS as f32).floor() as usize).min(BUCKETS as usize - 1);
            occupied[bucket] = true;
            colors[bucket] = Some(a.color);
        }
        let bucket_w = bounds.width / BUCKETS as f32;
        let accent_end = bounds.width * self.filled;
        for (i, on) in occupied.iter().enumerate() {
            if !on {
                continue;
            }
            let x = i as f32 * bucket_w;
            let color = kiri::annot_stroke(colors[i].unwrap_or(AnnotColor::Yellow));
            let on_accent = x + TICK_W <= accent_end;
            if on_accent {
                let border = Path::rectangle(
                    Point::new(x - 0.5, y - 0.5),
                    Size::new(TICK_W + 1.0, TICK_W + 1.0),
                );
                frame.fill(&border, self.tokens.ink);
            }
            let tick = Path::rectangle(Point::new(x, y), Size::new(TICK_W, TICK_W));
            frame.fill(&tick, color);
        }
        vec![frame.into_geometry()]
    }
}

/// Moldura tracejada da dropzone (Stitch). `Border` do iced não tem dash,
/// então o retângulo vem do canvas — 1px `line`, traço 6/4.
struct EmptyDash {
    color: Color,
}

impl Program<Message> for EmptyDash {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &iced::Renderer,
        _theme: &iced::Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        // Meio pixel para dentro: o traço de 1px cai na linha física.
        let rect = Path::rectangle(
            Point::new(0.5, 0.5),
            Size::new(bounds.width - 1.0, bounds.height - 1.0),
        );
        frame.stroke(
            &rect,
            Stroke {
                style: Style::Solid(self.color),
                width: 1.0,
                line_dash: LineDash {
                    segments: &[6.0, 4.0],
                    offset: 0,
                },
                ..Stroke::default()
            },
        );
        vec![frame.into_geometry()]
    }
}

/// Início em grade: barra de abrir (arrastar ou botão) e, abaixo, cartões —
/// recentes com a prévia do topo da 1ª página, pastas da pasta aberta e os
/// PDFs dela. A grade quebra conforme a largura; o conteúdo fica numa coluna
/// central com largura máxima.
/// `tabs_open`: Início por cima das abas — o título não diz "nenhum
/// documento" com documentos abertos na faixa acima.
/// Arte de tinta do Início (frame 03): sumi-e desfocado sob um véu da cor da
/// mesa, para o texto dos cartões seguir legível nos dois temas.
fn ink_backdrop(t: Tokens) -> Element<'static, Message> {
    let art = image(image::Handle::from_bytes(
        &include_bytes!("../assets/ink-home-blur.jpg")[..],
    ))
    .width(Length::Fill)
    .height(Length::Fill)
    .content_fit(iced::ContentFit::Cover);

    let veil = container(Space::new().width(Length::Fill).height(Length::Fill)).style(move |_| {
        container::Style {
            background: Some(Background::Color(Color {
                a: 0.88,
                ..t.sumi_2
            })),
            ..container::Style::default()
        }
    });

    stack![art, veil].into()
}

/// Rodapé do Início: os atalhos que valem antes de abrir qualquer coisa.
/// Rótulos do rodapé do Início. Sempre ASCII: o iced 0.13 não tem glifo
/// para ⌘ no bundle e desenha uma caixa; `Cmd`/`Ctrl` mudam com a
/// plataforma, como em `shortcut_hint`.
fn home_cap_keys() -> [&'static str; 3] {
    if cfg!(target_os = "macos") {
        ["Cmd+O", "Cmd+F", "Cmd+,"]
    } else {
        ["Ctrl+O", "Ctrl+F", "Ctrl+,"]
    }
}

fn home_footer(t: Tokens) -> Element<'static, Message> {
    let caps = home_cap_keys();
    let cap = move |keys: &'static str, label: &'static str| -> Element<'static, Message> {
        row![
            container(text(keys).size(10).color(t.faint))
                .padding(Padding::from([1, 5]))
                .style(kiri::key_cap_style(t)),
            text(label).size(11).color(t.muted),
        ]
        .spacing(6)
        .align_y(Alignment::Center)
        .into()
    };

    let rule = container(Space::new().width(Length::Fill).height(Length::Fixed(1.0)))
        .width(Length::Fill)
        .height(Length::Fixed(1.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(t.hairline_soft)),
            ..container::Style::default()
        });

    column![
        rule,
        container(
            row![
                cap(caps[0], t.lang.pick("Abrir", "Open")),
                cap(caps[1], t.lang.pick("Buscar", "Find")),
                cap(caps[2], t.lang.pick("Ajustes", "Settings")),
                Space::new().width(Length::Fill),
                // D4: "? Atalhos" prometia um painel e não reagia. O clique
                // abre a paleta de comandos, que já lista cada ação com o
                // seu atalho (`shortcut_hint` no subtítulo) — a lista real,
                // sem um painel novo só para o rodapé.
                mouse_area(cap("?", t.lang.pick("Atalhos", "Shortcuts")))
                    .on_press(Message::OpenPalette),
            ]
            .spacing(18)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .padding(Padding::from([8, 18])),
    ]
    .spacing(0)
    .width(Length::Fill)
    .into()
}

fn empty_browser(empty: &EmptyState, tabs_open: bool, t: Tokens) -> Element<'_, Message> {
    let mut content = column![open_bar(tabs_open, t)].spacing(14);
    // D2: sem backend de diálogo no Linux, o aviso da tentativa fica logo
    // abaixo da barra de abrir, onde o gesto aconteceu.
    if let Some(notice) = &empty.open_notice {
        content = content.push(text(notice).size(13).color(t.muted));
    }

    content = content.push(home_section(
        t,
        kiri::ori_icon("pages", 22.0, t.accent),
        t.lang.pick("Recentes", "Recent"),
        Some(empty.recents.len()),
    ));
    if empty.recents.is_empty() {
        content = content.push(
            text(t.lang.pick("Nenhum arquivo recente.", "No recent files."))
                .size(13)
                .color(t.muted),
        );
    } else {
        content = content.push(home_grid(
            empty
                .recents
                .iter()
                .map(|path| file_card(path, empty.thumbs.get(path), t)),
        ));
    }

    // Pastas: título, caminho atual e voltar na mesma linha.
    let mut folders_head = row![home_section(
        t,
        kiri::ori_icon("folder", 22.0, t.accent),
        t.lang.pick("Pastas", "Folders"),
        None,
    )]
    .spacing(10)
    .align_y(Alignment::Center);
    if let Some(parent) = empty.parent() {
        folders_head = folders_head.push(tip(
            t,
            crate::ui::button::icon(t, "chevron-left")
                .tone(Tone::Accent)
                .on_press(Message::BrowseTo(parent))
                .view(),
            t.lang.pick("Voltar", "Back"),
            Position::Bottom,
        ));
    }
    // Na raiz o título já diz tudo; dentro de uma pasta, o caminho (longo
    // perde o meio, o fim — a pasta atual — fica legível).
    if empty.cwd.is_some() {
        folders_head = folders_head.push(
            text(middle_truncate(&empty.path_label(), FOLDER_PATH_CHARS))
                .size(12)
                .color(t.muted)
                .wrapping(text::Wrapping::None),
        );
    }
    content = content.push(folders_head);
    let folders: Vec<&FsEntry> = empty.listing.iter().filter(|e| e.is_dir).collect();
    let pdfs: Vec<&FsEntry> = empty.listing.iter().filter(|e| !e.is_dir).collect();
    if let Some(err) = &empty.listing_error {
        content = content.push(text(err).size(13).color(t.muted));
    } else if empty.listing.is_empty() {
        content = content.push(
            text(
                t.lang
                    .pick("Nenhuma pasta ou PDF aqui.", "No folders or PDFs here."),
            )
            .size(13)
            .color(t.muted),
        );
    } else if !folders.is_empty() {
        content = content.push(home_grid(folders.iter().map(|entry| folder_card(entry, t))));
    }
    if !pdfs.is_empty() {
        content = content.push(home_section(
            t,
            kiri::ori_icon("file-text", 22.0, t.accent),
            t.lang.pick("PDFs nesta pasta", "PDFs in this folder"),
            Some(pdfs.len()),
        ));
        content = content
            .push(home_grid(pdfs.iter().map(|entry| {
                file_card(&entry.path, empty.thumbs.get(&entry.path), t)
            })));
    }

    let scroller = scrollable(
        container(
            content
                .max_width(HOME_MAX_W)
                .padding(Padding::from([12, 16])),
        )
        .width(Length::Fill)
        .center_x(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill);
    stack![
        ink_backdrop(t),
        column![scroller, home_footer(t)]
            .width(Length::Fill)
            .height(Length::Fill)
            .spacing(0),
    ]
    .into()
}

/// Largura máxima do conteúdo do Início (cabem 5 cartões por linha).
const HOME_MAX_W: f32 = 1000.0;
/// Cartão do Início e a área da página dentro da prévia (a prévia do motor
/// vem recortada nessa proporção — ver `Session::schedule_thumb`).
const HOME_CARD_W: f32 = 184.0;
const HOME_CARD_PAD: f32 = 6.0;
const HOME_CARD_BORDER: f32 = 1.0;
const HOME_FOOTER_PAD_X: f32 = 4.0;
const HOME_FOOTER_GLYPH: f32 = 16.0;
const HOME_FOOTER_GAP: f32 = 8.0;
/// Largura útil do nome e do detalhe: desconta padding e borda do cartão,
/// padding do rodapé, o glifo e o vão entre glifo e texto.
const HOME_TEXT_W: f32 = HOME_CARD_W
    - 2.0 * (HOME_CARD_PAD + HOME_CARD_BORDER + HOME_FOOTER_PAD_X)
    - HOME_FOOTER_GLYPH
    - HOME_FOOTER_GAP;
pub const HOME_PREVIEW_W: f32 = 144.0;
pub const HOME_PREVIEW_H: f32 = 108.0;
/// Respiro da página dentro da área de prévia (topo e laterais).
const HOME_PAGE_INSET_TOP: f32 = 12.0;
const HOME_PAGE_INSET_X: f32 = (HOME_CARD_W - 12.0 - HOME_PREVIEW_W) / 2.0;

/// Barra de abrir: soltar o PDF em qualquer lugar da janela abre; aqui fica o
/// convite e o botão, numa faixa baixa tracejada (a tela é dos cartões).
fn open_bar(tabs_open: bool, t: Tokens) -> Element<'static, Message> {
    let bar_h = 88.0;
    container(stack![
        Canvas::new(EmptyDash { color: t.line })
            .width(Length::Fill)
            .height(Length::Fixed(bar_h)),
        container(
            row![
                container(
                    image(image::Handle::from_bytes(
                        &include_bytes!("../../../public/tsuru-horizontal-pdf.png")[..],
                    ))
                    .width(Length::Fixed(120.0)),
                )
                .padding(6)
                .style(kiri::logo_stage_style()),
                column![
                    text(if tabs_open {
                        t.lang
                            .pick("Abrir outro documento", "Open another document")
                    } else {
                        t.lang.pick("Nenhum documento aberto", "No document open")
                    })
                    .size(16),
                    text(t.lang.pick(
                        "Arraste e solte um arquivo PDF aqui",
                        "Drag and drop a PDF file here"
                    ))
                    .size(12)
                    .color(t.muted),
                ]
                .spacing(4),
                Space::new().width(Length::Fill),
                crate::ui::action::primary(t, text(t.lang.pick("Abrir PDF", "Open PDF")).size(13))
                    .size(crate::ui::Size::Regular)
                    .on_press(Message::PickFile)
                    .view(),
            ]
            .spacing(16)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .height(Length::Fixed(bar_h))
        .center_y(Length::Fixed(bar_h))
        .padding(Padding::from([0, 18])),
    ])
    .width(Length::Fill)
    .style(kiri::empty_drop_style(t))
    .into()
}

const FOLDER_PATH_CHARS: usize = 40;

fn home_section(
    t: Tokens,
    icon: Element<'static, Message>,
    label: &'static str,
    count: Option<usize>,
) -> Element<'static, Message> {
    let mut head = row![
        icon,
        text(label)
            .size(15)
            .font(crate::font::inter(font::Weight::Semibold))
            .color(t.ink)
    ]
    .spacing(10)
    .align_y(Alignment::Center);
    if let Some(count) = count {
        head = head.push(
            container(text(count.to_string()).size(12).color(t.muted))
                .padding(Padding::from([1, 6]))
                .style(kiri::empty_badge_style(t)),
        );
    }
    head.push(
        container(Space::new().height(Length::Fixed(1.0)))
            .width(Length::Fill)
            .style(move |_| container::Style {
                background: Some(Background::Color(t.line)),
                ..container::Style::default()
            }),
    )
    .into()
}

fn home_grid<'a>(cards: impl Iterator<Item = Element<'a, Message>>) -> Element<'a, Message> {
    container(row(cards).spacing(14).wrap())
        .center_x(Length::Fill)
        .into()
}

/// Cartão de PDF: topo da 1ª página (papel em branco enquanto a prévia não
/// chega ou se o arquivo não abrir), nome e pasta.
fn file_card<'a>(path: &std::path::Path, thumb: Option<&Thumb>, t: Tokens) -> Element<'a, Message> {
    let page: Element<'a, Message> = match thumb {
        Some(Thumb::Ready(handle)) => image(handle.clone())
            .width(Length::Fixed(HOME_PREVIEW_W))
            .height(Length::Fixed(HOME_PREVIEW_H))
            .content_fit(iced::ContentFit::Cover)
            .into(),
        _ => container(
            Space::new()
                .width(Length::Fixed(HOME_PREVIEW_W))
                .height(Length::Fixed(HOME_PREVIEW_H)),
        )
        .style(kiri::home_page_style(t))
        .into(),
    };
    let preview = container(page).padding(Padding {
        top: HOME_PAGE_INSET_TOP,
        right: HOME_PAGE_INSET_X,
        bottom: 0.0,
        left: HOME_PAGE_INSET_X,
    });
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string());
    let parent = path
        .parent()
        .and_then(|p| p.file_name())
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    home_card(
        t,
        preview.into(),
        kiri::ori!("file-text", t.accent),
        name,
        parent,
        Message::OpenRecent(path.to_path_buf()),
    )
}

/// Cartão de pasta: ícone grande no lugar da prévia.
fn folder_card<'a>(entry: &FsEntry, t: Tokens) -> Element<'a, Message> {
    let preview = container(kiri::ori_icon("folder", 44.0, t.accent))
        .center_x(Length::Fill)
        .center_y(Length::Fill);
    home_card(
        t,
        preview.into(),
        kiri::ori!("folder", t.accent),
        entry.name.clone(),
        t.lang.pick("Pasta", "Folder").into(),
        Message::BrowseTo(Some(entry.path.clone())),
    )
}

/// Nome do cartão cortado pela largura real: cabe no miolo e fecha em
/// reticências + extensão. O título inteiro continua na dica (`tip`).
fn card_title(name: &str) -> String {
    crate::fit::fit_name_at(name, HOME_TEXT_W, 13.0, crate::fit::Weight::Regular)
}

/// Detalhe do cartão (pasta-mãe) medido na mesma largura útil, em 11 px.
fn card_detail(detail: &str) -> String {
    crate::fit::fit_at(detail, HOME_TEXT_W, 11.0, crate::fit::Weight::Regular)
}

/// Dica do cartão: título inteiro e, quando o detalhe foi cortado, o
/// detalhe inteiro também.
fn card_tip(title: &str, detail: &str) -> String {
    if card_detail(detail) == detail {
        title.to_string()
    } else {
        format!("{title} — {detail}")
    }
}

/// Moldura comum dos cartões: área de prévia em cima, ícone + nome + detalhe
/// embaixo; o cartão inteiro é o botão.
fn home_card<'a>(
    t: Tokens,
    preview: Element<'a, Message>,
    glyph: Element<'static, Message>,
    title: String,
    detail: String,
    message: Message,
) -> Element<'a, Message> {
    let preview = container(preview)
        .width(Length::Fill)
        .height(Length::Fixed(HOME_PAGE_INSET_TOP + HOME_PREVIEW_H))
        .clip(true)
        .style(kiri::home_preview_style(t));
    let tip_label = card_tip(&title, &detail);
    let name = card_title(&title);
    let detail = card_detail(&detail);
    let footer = row![
        glyph,
        column![
            text(name).size(13).wrapping(text::Wrapping::None),
            text(detail)
                .size(11)
                .color(t.muted)
                .wrapping(text::Wrapping::None),
        ]
        .spacing(2),
    ]
    .spacing(HOME_FOOTER_GAP)
    .align_y(Alignment::Center)
    .padding(Padding {
        top: 8.0,
        right: HOME_FOOTER_PAD_X,
        bottom: 8.0,
        left: HOME_FOOTER_PAD_X,
    });
    tip(
        t,
        button(column![preview, footer])
            .width(Length::Fixed(HOME_CARD_W))
            .padding(HOME_CARD_PAD)
            .style(kiri::home_card_style(t))
            .on_press(message),
        tip_label,
        Position::Bottom,
    )
}

fn ready_body(tabs: &Tabs, t: Tokens) -> Element<'_, Message> {
    if let Some(home) = tabs.home() {
        let browser = empty_browser(home, true, t);
        return match tabs.open_error() {
            Some(error) => column![text(error).size(13).color(t.muted), browser]
                .spacing(8)
                .height(Length::Fill)
                .into(),
            None => browser,
        };
    }
    let ready = tabs.active();
    let mut panes = row![].spacing(12).height(Length::Fill);
    if ready.pages_open {
        panes = panes.push(pages_panel(ready, t));
    }
    panes = panes.push(page_pane(ready, t));
    if ready.signatures_open {
        panes = panes.push(signatures_panel(ready, t));
    }
    // Status pós-ação ("Enviado para …", "Cópia salva em …", falha ao abrir
    // outra aba): 1 linha no topo. O aviso de disco é outra linha, com ação.
    let restored = matches!(ready.recovery, RecoveryState::Restaurando).then(|| {
        t.lang
            .pick("Marcações restauradas.", "Annotations restored.")
    });
    let status = ready
        .save_status
        .as_deref()
        .or(ready.print_status.as_deref())
        .or(tabs.open_error())
        .or(restored);
    let mut rows: Vec<Element<'_, Message>> = doc_warnings(ready)
        .into_iter()
        .map(|warning| match warning {
            DocWarning::DiskStale => disk_stale_row(ready, t),
            DocWarning::RecoveryFailed => recovery_failed_row(t),
        })
        .collect();
    if let Some(status) = status {
        rows.push(text(status).size(13).color(t.muted).into());
    }
    if rows.is_empty() {
        return panes.into();
    }
    rows.push(panes.into());
    column(rows).spacing(8).height(Length::Fill).into()
}

/// Avisos da faixa do documento, na ordem em que aparecem.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DocWarning {
    DiskStale,
    RecoveryFailed,
}

/// Avisos do documento. Disco e recuperação são independentes: cada um aparece
/// sozinho ou junto.
pub(crate) fn doc_warnings(ready: &Ready) -> Vec<DocWarning> {
    let mut warnings = Vec::new();
    if ready.disk_stale() {
        warnings.push(DocWarning::DiskStale);
    }
    if ready.journal_failed {
        warnings.push(DocWarning::RecoveryFailed);
    }
    warnings
}

fn disk_stale_row(ready: &Ready, t: Tokens) -> Element<'static, Message> {
    let mut row = row![text(
        t.lang
            .pick("O arquivo mudou no disco.", "The file changed on disk.")
    )
    .size(13)
    .color(t.muted)]
    .spacing(8)
    .align_y(Alignment::Center);
    if ready.marks_dirty() || ready.note_draft.is_some() {
        row = row.push(
            crate::ui::action::ghost(t, text(t.lang.pick("Salvar cópia", "Save copy")).size(13))
                .size(crate::ui::Size::Mini)
                .on_press(Message::SaveCopyRequested)
                .view(),
        );
    }
    row.push(
        crate::ui::action::primary(t, text(t.lang.pick("Recarregar", "Reload")).size(13))
            .size(crate::ui::Size::Mini)
            .on_press(Message::ReloadDisk)
            .view(),
    )
    .into()
}

/// Tira pura sobre a lista de abas: uma pílula por entrada, na mesma função
/// para documento e Ajustes.
fn tab_strip_of<'a>(
    entries: &[crate::tab_model::TabEntry],
    available: f32,
    offset: f32,
    t: Tokens,
) -> Element<'a, Message> {
    let mut line = crate::ui::tab_strip::strip(t).on_scroll(Message::TabsScrolled);
    for entry in entries {
        let (pill, width) = tab_pill(entry, t);
        line = line.push(pill, width);
    }
    line.view(available, offset)
}

/// Pílula de uma aba: conteúdo (glifo ou rótulo), × quando fechável e dica. O
/// clique e o fechar são a borda da `TabKey`, não estado da pílula.
fn tab_pill<'a>(entry: &crate::tab_model::TabEntry, t: Tokens) -> (Element<'a, Message>, f32) {
    let surface = surface_of(entry.active);
    let face: Element<'a, Message> =
        crate::ui::tab::label_button(t, &entry.label, surface, select_message(entry)).into();
    let mut content =
        row![tip(t, face, entry.tip.clone(), Position::Bottom)].align_y(Alignment::Center);
    if let Some(message) = close_message(entry.key) {
        content = content.push(tip(
            t,
            tab_close_button(t, entry.active, message),
            close_tip(t),
            Position::Bottom,
        ));
    }
    let pill = crate::ui::tab::tab(t, content).active(entry.active).view();
    (pill, tab_entry_width(entry))
}

/// Ação de selecionar uma aba: a borda da `TabKey`.
fn select_message(entry: &crate::tab_model::TabEntry) -> Message {
    match entry.key {
        crate::tab_model::TabKey::Document(index) => Message::SelectTab(index),
        crate::tab_model::TabKey::Settings => Message::SelectSettingsTab,
    }
}

/// Ação de fechar a aba, quando ela fecha: documentos e Ajustes têm ×.
fn close_message(key: crate::tab_model::TabKey) -> Option<Message> {
    match key {
        crate::tab_model::TabKey::Document(index) => Some(Message::CloseTab(index)),
        crate::tab_model::TabKey::Settings => Some(Message::ToggleSettings),
    }
}

fn close_tip(t: Tokens) -> String {
    if cfg!(target_os = "macos") {
        t.lang.pick("Fechar aba (Cmd+W)", "Close tab (Cmd+W)")
    } else {
        t.lang.pick("Fechar aba (Ctrl+W)", "Close tab (Ctrl+W)")
    }
    .into()
}

/// × de uma pílula da faixa: o mesmo botão para documento e Ajustes.
fn tab_close_button<'a>(t: Tokens, active: bool, message: Message) -> Element<'a, Message> {
    button(
        text("×")
            .size(kiri::text_style(kiri::TextKind::Body, false).size)
            .line_height(kiri::text_style(kiri::TextKind::Body, false).line_height)
            .color(if active { t.muted } else { t.faint }),
    )
    .padding(CLOSE_PAD)
    .style(kiri::ibtn_style(t, false))
    .on_press(message)
    .into()
}

/// Papel da pílula: a aba ativa (e só ela) leva a superfície e o peso 600.
fn surface_of(active: bool) -> crate::ui::tab::Surface {
    if active {
        crate::ui::tab::Surface::Active
    } else {
        crate::ui::tab::Surface::Rest
    }
}

/// Padding do × da aba, o mesmo do `button` que a faixa monta.
const CLOSE_PAD: Padding = Padding {
    top: 4.0,
    right: 6.0,
    bottom: 4.0,
    left: 6.0,
};

/// Largura em que a pílula da faixa é desenhada: conteúdo (rótulo cortado no
/// peso do papel), o × quando há e o inset da pílula, lido do mesmo
/// `spec` que a desenha. É o número que a faixa soma para centrar e para saber
/// onde cada aba começa — medir diferente do que se desenha desalinha clique e
/// rolagem (TSUR-138/T1).
fn tab_entry_width(entry: &crate::tab_model::TabEntry) -> f32 {
    let surface = surface_of(entry.active);
    let label =
        crate::ui::tab::label_width(&crate::ui::tab::fit_label(&entry.label, surface), surface);
    let content = label + crate::ui::tab::LABEL_PAD.left + crate::ui::tab::LABEL_PAD.right;
    let close = if entry.closable {
        let glyph = kiri::text_style(kiri::TextKind::Body, false).size;
        crate::fit::width_px_at("×", glyph, crate::fit::Weight::Regular)
            + CLOSE_PAD.left
            + CLOSE_PAD.right
    } else {
        0.0
    };
    let inset = crate::ui::tab::spec(crate::ui::tab::Placement::Strip).pad;
    content + close + inset.left + inset.right
}

/// Larguras das pílulas da faixa na ordem das abas: a mesma conta do desenho,
/// sem passar pela vista (a rolagem da aba ativa é decidida no `session`).
pub(crate) fn tab_widths(tabs: &Tabs) -> Vec<f32> {
    crate::tab_model::ready_entries(tabs)
        .iter()
        .map(tab_entry_width)
        .collect()
}

/// Largura interna da faixa: a janela menos as margens da raiz e o respiro das
/// pontas. Janela ainda sem tamanho vira zero, e a faixa não rola.
pub(crate) fn strip_available(window_width: f32) -> f32 {
    let side_pad = crate::ui::tab_strip::spec(kiri::Metrics::current()).side_pad;
    (window_width - 2.0 * (ROOT_PAD + side_pad)).max(0.0)
}

/// Nome na aba, sem o corte: o corte é do `ui::tab::fit_label`, que mede no
/// peso em que o nome vai ser desenhado (o orçamento é o mesmo `TAB_NAME_MAX`
/// da pílula, então uma aba de glifas largas não estica a faixa). O fim — onde
/// moram o `.pdf` e a versão — continua legível pela elipse no meio (CLA-73).
fn short_name(path: &std::path::Path) -> String {
    crate::tab_model::doc_name(path)
}

/// Painel de navegação (spec §5): cabeçalho de seção 11/14 w700 `label_3`,
/// controle segmentado de 24 px e a lista da aba escolhida. Largura 256 e
/// padding 14/16 do kit; o cartão flutuante fica (decisão D-6).
fn pages_panel(ready: &Ready, t: Tokens) -> Element<'_, Message> {
    let mut col = column![styled(
        t.lang.pick("Navegação", "Navigation"),
        kiri::TextKind::Section,
        false,
        t.faint,
    )]
    .spacing(crate::session::OUTLINE_GAP);
    col = col.push(panel_tabs(ready, t));
    col = match ready.panel {
        Some(PanelTab::Outline) if ready.outline.is_some() => col.push(outline_tab(ready, t)),
        Some(PanelTab::Annotations) => col.push(annotations_tab(ready, t)),
        _ => col.push(thumbs_tab(ready, t)),
    };
    let body: Element<'_, Message> = stack![
        col.width(Length::Fill).height(Length::Fill),
        column![Space::new().height(Length::Fill), rail_fade(t),],
    ]
    .into();
    container(body)
        .width(Length::Fixed(PAGES_PANEL_W))
        .height(Length::Fill)
        .padding(Padding {
            top: 14.0,
            right: 16.0,
            bottom: 14.0,
            left: 16.0,
        })
        .style(kiri::panel_bg_style(t))
        .into()
}

/// Controle segmentado do painel. Sumário só aparece com outline no PDF;
/// Marcações existe sempre, inclusive sem sumário.
fn panel_tabs(ready: &Ready, t: Tokens) -> Element<'_, Message> {
    // Três abas em partes iguais cortavam "Marcações"/"Annotations" (~45px de
    // texto por aba). Cada aba recebe partes pelo tamanho do rótulo: no painel
    // de 256px sobram 224px úteis, ~8,7px por caractere.
    let seg = |label: &'static str, active: bool, tab: Option<PanelTab>| {
        button(
            container(styled(label, kiri::TextKind::Body, active, t.ink))
                .width(Length::Fill)
                .align_x(Alignment::Center),
        )
        .width(Length::FillPortion(label.chars().count() as u16))
        .height(Length::Fixed(kiri::control_height(
            kiri::ControlHeight::Regular,
        )))
        .padding(Padding::from([0, 4]))
        .style(kiri::panel_seg_style(t, active))
        .on_press(Message::SetPanelTab(tab))
    };
    // Separador de 1×14 entre segmentos (spec §5).
    let sep = || -> Element<'static, Message> {
        container(
            Space::new()
                .width(Length::Fixed(1.0))
                .height(Length::Fixed(14.0)),
        )
        .width(Length::Fixed(1.0))
        .height(Length::Fixed(14.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(t.line)),
            ..container::Style::default()
        })
        .into()
    };
    let mut tabs = row![seg(
        t.lang.pick("Páginas", "Pages"),
        ready.panel.is_none(),
        None
    )];
    if ready.outline.is_some() {
        tabs = tabs.push(sep()).push(seg(
            t.lang.pick("Sumário", "Outline"),
            ready.panel == Some(PanelTab::Outline),
            Some(PanelTab::Outline),
        ));
    }
    tabs = tabs.push(sep()).push(seg(
        t.lang.pick("Marcações", "Annotations"),
        ready.panel == Some(PanelTab::Annotations),
        Some(PanelTab::Annotations),
    ));
    container(tabs)
        .padding(Padding::from(2))
        .style(kiri::panel_seg_track_style(t))
        .into()
}

/// Aba Sumário: árvore clicável com expandir/colapsar (body-md + indent) e
/// destaque da ativa.
fn outline_tab(ready: &Ready, t: Tokens) -> Element<'_, Message> {
    let active = ready.outline_active();
    let focus = ready.outline_focus();
    let mut col = column![].spacing(crate::session::OUTLINE_GAP);
    for (path, depth, title, page, has_children) in ready.outline_rows() {
        let is_active = active.as_ref() == Some(&path);
        // O cursor do teclado é a pílula; a página ativa, o texto em accent.
        let is_focus = focus.as_ref() == Some(&path);
        let fold: Element<'_, Message> = if has_children {
            let collapsed = ready.outline_collapsed.contains(&path);
            button(text(if collapsed { "▶" } else { "▼" }).size(11))
                .padding(Padding::from([3, 5]))
                .style(kiri::panel_fold_style(t))
                .on_press(Message::OutlineFold(path.clone()))
                .into()
        } else {
            Space::new().width(Length::Fixed(24.0)).into()
        };
        let label = format!("{} · {}", outline_title(title), page.index() + 1);
        let body = kiri::text_style(kiri::TextKind::Body, false);
        let entry = button(
            text(label)
                .size(body.size)
                .line_height(body.line_height)
                .wrapping(text::Wrapping::None)
                .color(if is_active { t.accent } else { t.ink }),
        )
        .width(Length::Fill)
        .padding(Padding::from([8, 8]))
        .style(kiri::ibtn_style(t, is_focus))
        .on_press(Message::OutlineJump(page));
        col = col.push(
            row![
                Space::new().width(Length::Fixed(depth as f32 * 12.0)),
                fold,
                entry,
            ]
            .spacing(2)
            .align_y(Alignment::Center)
            .height(Length::Fixed(kiri::SIDEBAR_ITEM_HEIGHT)),
        );
    }
    scrollable(col)
        .id(pages_scroll_id())
        .on_scroll(|viewport| Message::PagesScrolled(viewport.absolute_offset().y))
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

/// Título colapsado em 1 linha e truncado em 24 caracteres: título de
/// PDF com quebra de linha não quebra a linha do painel nem da paleta.
fn outline_title(title: &str) -> String {
    const MAX: usize = 24;
    let one_line = title.split_whitespace().collect::<Vec<_>>().join(" ");
    let end = one_line
        .char_indices()
        .nth(MAX)
        .map(|(i, _)| i)
        .unwrap_or(one_line.len());
    if end < one_line.len() {
        format!("{}…", &one_line[..end])
    } else {
        one_line
    }
}

/// Largura útil de uma linha da lista de marcações, em caracteres (painel de
/// 240px, texto 12). Linha de altura fixa: texto que quebra estouraria o
/// cálculo de rolagem do cursor.
const ANNOT_ROW_CHARS: usize = 36;

/// Aba Marcações: as marcações desta sessão como linhas (página, tipo, trecho,
/// nota), com busca por trecho e nota. Sem marcações, diz como criar uma; não
/// promete anotações externas, que a v1 não importa.
fn annotations_tab(ready: &Ready, t: Tokens) -> Element<'_, Message> {
    let body = kiri::text_style(kiri::TextKind::Body, false);
    let small = kiri::text_style(kiri::TextKind::Subheadline, false);
    let search = text_input(
        t.lang
            .pick("Buscar em trechos e notas", "Search excerpts and notes"),
        ready.annot_query(),
    )
    .on_input(Message::AnnotQuery)
    // iced captura o Enter num text_input focado: sem isto, ↓ + Enter não salta.
    .on_submit(Message::PanelKey(PanelKey::Activate))
    .style(kiri::bar_input_style(t))
    .padding([4, 8])
    .size(body.size)
    .line_height(body.line_height)
    .width(Length::Fill);
    let mut col = column![
        text(
            t.lang
                .pick("Marcações desta sessão", "Marks from this session")
        )
        .size(small.size)
        .line_height(small.line_height)
        .color(t.faint),
        search
    ]
    .spacing(8);
    if ready.annotations.is_empty() {
        col = col.push(
            text(t.lang.pick(
                "Nenhuma marcação nesta sessão. Selecione um texto e use H, U, S ou N.",
                "No marks in this session. Select text and press H, U, S or N.",
            ))
            .size(12)
            .color(t.muted),
        );
    } else {
        let rows = ready.annotation_rows();
        if rows.is_empty() {
            col = col.push(
                row![
                    text(t.lang.pick(
                        "Nenhum resultado para a busca.",
                        "No results for this search.",
                    ))
                    .size(12)
                    .color(t.muted),
                    button(text(t.lang.pick("Limpar (Esc)", "Clear (Esc)")).size(11))
                        .on_press(Message::AnnotQuery(String::new()))
                        .padding(Padding::from([3, 9]))
                        .style(kiri::sheet_action_style(t)),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            );
        } else {
            let focus = ready.annot_focus();
            let mut list = column![].spacing(2);
            for row in &rows {
                list = list.push(annotation_row(t, row, focus == Some(row.id)));
            }
            col = col.push(
                scrollable(list)
                    .id(annotations_scroll_id())
                    .width(Length::Fill)
                    .height(Length::Fill),
            );
        }
    }
    col.width(Length::Fill).height(Length::Fill).into()
}

/// Uma linha da lista: página e tipo, trecho e nota, cada um numa linha de
/// texto. Altura fixa (`ANNOT_ROW`), que a rolagem do cursor conta.
fn annotation_row(t: Tokens, row: &AnnotationRow, focus: bool) -> Element<'static, Message> {
    let excerpt: String = match &row.excerpt {
        Some(excerpt) => clip_one_line(excerpt, ANNOT_ROW_CHARS),
        None => t
            .lang
            .pick("trecho indisponível", "excerpt unavailable")
            .into(),
    };
    let mut lines = column![
        text(format!(
            "{} · {}",
            annot_kind_label(row.kind, t.lang),
            row.page.index() + 1
        ))
        .size(12)
        .color(if focus { t.accent } else { t.muted })
        .wrapping(text::Wrapping::None),
        text(excerpt)
            .size(12)
            .color(t.ink)
            .wrapping(text::Wrapping::None),
    ]
    .width(Length::Fill);
    if let Some(note) = &row.note {
        lines = lines.push(
            text(clip_one_line(note, ANNOT_ROW_CHARS))
                .size(12)
                .color(t.muted)
                .wrapping(text::Wrapping::None),
        );
    }
    button(lines)
        .width(Length::Fill)
        .height(Length::Fixed(ANNOT_ROW - 2.0))
        .padding(Padding::from([4, 6]))
        .style(kiri::panel_toc_item_style(t, focus))
        .on_press(Message::AnnotActivate(row.id))
        .into()
}

/// Ícone da marcação por tipo, para a paleta e o painel.
pub(crate) fn annot_kind_icon(kind: AnnotKind) -> &'static str {
    match kind {
        AnnotKind::Highlight => "highlighter",
        AnnotKind::Underline => "underline",
        AnnotKind::Strikeout => "strike",
        AnnotKind::Note => "note",
    }
}

pub(crate) fn annot_kind_label(kind: AnnotKind, lang: Lang) -> &'static str {
    match kind {
        AnnotKind::Highlight => lang.pick("Destaque", "Highlight"),
        AnnotKind::Underline => lang.pick("Sublinhado", "Underline"),
        AnnotKind::Strikeout => lang.pick("Riscado", "Strikeout"),
        AnnotKind::Note => lang.pick("Nota", "Note"),
    }
}

/// Uma linha, no máximo `max` caracteres, com "…" quando corta.
fn clip_one_line(text: &str, max: usize) -> String {
    let one_line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match one_line.char_indices().nth(max) {
        Some((end, _)) => format!("{}…", &one_line[..end]),
        None => one_line,
    }
}
/// Miniaturas do rail (frame 06): 64 de largura é o que cabe nos 132 do
/// painel sem apertar o número da página.
const RAIL_THUMB_W: f32 = 64.0;
const RAIL_THUMB_H: f32 = 88.0;

/// Véu no pé do rail: faixas de alfa crescente fazem a coluna de miniaturas
/// sumir suave no fundo, em vez de cortar num degrau.
fn rail_fade(t: Tokens) -> Element<'static, Message> {
    const STEPS: [(f32, f32); 6] = [
        (16.0, 0.12),
        (13.0, 0.28),
        (10.0, 0.48),
        (8.0, 0.68),
        (6.0, 0.85),
        (5.0, 0.97),
    ];
    let mut col = column![].spacing(0);
    for (h, a) in STEPS {
        col = col.push(
            container(Space::new().width(Length::Fill).height(Length::Fixed(h)))
                .width(Length::Fill)
                .height(Length::Fixed(h))
                .style(move |_| container::Style {
                    background: Some(Background::Color(Color { a, ..t.panel })),
                    ..container::Style::default()
                }),
        );
    }
    col.into()
}

fn thumbs_tab(ready: &Ready, t: Tokens) -> Element<'_, Message> {
    // Janela virtualizada do remoto: só monta as miniaturas visíveis.
    let window = ready.thumb_page_window();
    let start = window.first().map(|page| page.index()).unwrap_or(0);
    let end = window.last().map(|page| page.index() + 1).unwrap_or(0);
    let mut col = column![].spacing(8);
    if start > 0 {
        col = col.push(Space::new().height(Length::Fixed(start as f32 * THUMB_ROW)));
    }
    for i in start..end {
        let page = PageNo::from_index(i);
        let preview: Element<'_, Message> = match ready.thumb_surface(page) {
            Some(surface) => image(surface.image.clone())
                // Caixa exata 64x88: a foto da página entra em `contain`, então
                // página fora do A4 não muda a altura da linha do rail.
                .width(Length::Fixed(RAIL_THUMB_W))
                .height(Length::Fixed(RAIL_THUMB_H))
                .content_fit(iced::ContentFit::Contain)
                .into(),
            None => container(
                Space::new()
                    .width(Length::Fixed(RAIL_THUMB_W))
                    .height(Length::Fixed(RAIL_THUMB_H)),
            )
            .style(kiri::panel_thumb_frame_style(t))
            .into(),
        };
        let active = ready.visible == page;
        col = col.push(
            control_active(
                t,
                button(
                    column![
                        // Halo 2px `accent` na ativa (transparente fora) + gap 2px —
                        // borda sempre ocupando o mesmo espaço, sem shift de layout.
                        container(container(preview).style(kiri::panel_thumb_frame_style(t)),)
                            .padding(2)
                            .style(kiri::panel_thumb_style(t, active)),
                        text(ready.page_title(page))
                            .size(10)
                            .font(crate::font::inter(font::Weight::Normal))
                            .color(if active { t.accent } else { t.muted }),
                    ]
                    .spacing(4)
                    .align_x(Alignment::Center),
                )
                .on_press(Message::Nav(NavCmd::GoTo(page))),
                active,
            )
            .width(Length::Fill),
        );
    }
    let remaining = ready.page_count().saturating_sub(end);
    if remaining > 0 {
        col = col.push(Space::new().height(Length::Fixed(remaining as f32 * THUMB_ROW)));
    }
    scrollable(col)
        .id(pages_scroll_id())
        .on_scroll(|viewport| Message::PagesScrolled(viewport.absolute_offset().y))
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn page_pane(ready: &Ready, t: Tokens) -> Element<'_, Message> {
    match ready.view_mode {
        ViewMode::Single => single_pane(ready, t),
        ViewMode::Continuous => continuous_pane(ready, t),
    }
}

fn single_pane(ready: &Ready, t: Tokens) -> Element<'_, Message> {
    let sw = ready.sheet_width(ready.visible);
    let stage_w = ready.doc_stage_width(ready.visible);
    let rotated = ready.rotated_media(ready.visible);
    let sh = sw * rotated.height.max(1.0) / rotated.width.max(1.0);
    let page_view: Element<'_, Message> = match ready.visible_surface() {
        Some(surface) => with_marks(
            ready,
            ready.visible,
            sw,
            page_bitmap(ready, ready.visible, surface, sw, sh, rotated),
        ),
        // Sem bitmap: caixa do tamanho da folha (mesma geometria do
        // placeholder do contínuo) — sem salto de layout quando chega.
        None => {
            let msg = if ready.visible_render_failed() {
                t.lang.pick(
                    "Não foi possível renderizar esta página.",
                    "Could not render this page.",
                )
            } else {
                t.lang.pick("Renderizando página…", "Rendering page…")
            };
            container(text(msg).size(13).color(t.muted))
                .width(Length::Fixed(sw))
                .height(Length::Fixed(sh))
                .center_x(Length::Fixed(sw))
                .align_y(Alignment::Center)
                .into()
        }
    };

    scrollable(
        container(
            // A moldura abraça a folha: só ela escala com o zoom, o palco
            // fora segue estável.
            container(page_view)
                .center_x(Length::Shrink)
                .padding(0)
                .style(kiri::page_frame(&t)),
        )
        .center_x(Length::Fixed(stage_w))
        .padding(Padding {
            top: DOC_PAD_TOP,
            right: DOC_PAD_X,
            bottom: DOC_PAD_BOTTOM,
            left: DOC_PAD_X,
        })
        .style(move |_| container::Style {
            // Canvas do documento: mesmo fundo da janela (Stitch Layer 0).
            background: Some(Background::Color(t.bg)),
            ..container::Style::default()
        }),
    )
    .id(doc_scroll_id())
    .direction(scrollable::Direction::Both {
        vertical: scrollable::Scrollbar::default(),
        horizontal: scrollable::Scrollbar::default(),
    })
    // A rolagem do modo página também entra no estado: o post-it aberto segue
    // a folha (a âncora é janela, a rolagem é o delta).
    .on_scroll(|viewport| {
        let offset = viewport.absolute_offset();
        Message::DocScrolled {
            x: offset.x,
            y: offset.y,
        }
    })
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

/// Rolagem contínua: coluna de células com a mesma estrutura da página única;
/// fora da janela, placeholders de altura exata (sem montar bitmaps).
fn continuous_pane(ready: &Ready, t: Tokens) -> Element<'_, Message> {
    let total = ready.page_count();
    let (start, end) = ready.doc_window();
    let mut col = column![].width(Length::Fixed(ready.doc_stage_max_width()));
    if start > 0 {
        // O offset já é o topo da célula: o respiro dela não é spacing.
        let h = ready.page_offset(PageNo::from_index(start)).max(0.0);
        col = col.push(Space::new().height(Length::Fixed(h)));
    }
    for i in start..end {
        col = col.push(doc_cell(ready, PageNo::from_index(i), t));
    }
    if end < total {
        let h = (ready.doc_total_height() - ready.page_offset(PageNo::from_index(end))).max(0.0);
        col = col.push(Space::new().height(Length::Fixed(h)));
    }
    scrollable(col)
        .id(doc_scroll_id())
        .direction(scrollable::Direction::Both {
            vertical: scrollable::Scrollbar::default(),
            horizontal: scrollable::Scrollbar::default(),
        })
        .on_scroll(|viewport| {
            let offset = viewport.absolute_offset();
            Message::DocScrolled {
                x: offset.x,
                y: offset.y,
            }
        })
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn doc_cell(ready: &Ready, page: PageNo, t: Tokens) -> Element<'_, Message> {
    let sw = ready.sheet_width(page);
    let rotated = ready.rotated_media(page);
    let sh = sw * rotated.height.max(1.0) / rotated.width.max(1.0);
    let inner: Element<'_, Message> = match ready.page_surface(page) {
        Some(surface) => with_marks(
            ready,
            page,
            sw,
            page_bitmap(ready, page, surface, sw, sh, rotated),
        ),
        None => {
            let h = sh.max(1.0);
            container(
                text(t.lang.pick("Renderizando página…", "Rendering page…"))
                    .size(13)
                    .color(t.muted),
            )
            .width(Length::Fixed(sw))
            .height(Length::Fixed(h))
            .center_x(Length::Fixed(sw))
            .align_y(Alignment::Center)
            .into()
        }
    };
    container(
        // A moldura abraça a folha: só ela escala com o zoom, o palco fora
        // segue estável.
        container(inner)
            .center_x(Length::Shrink)
            .padding(0)
            .style(kiri::page_frame(&t)),
    )
    .width(Length::Fill)
    .center_x(Length::Fill)
    .padding(Padding {
        top: ready.doc_cell_pad_top(page),
        right: DOC_PAD_X,
        bottom: ready.doc_cell_pad_bottom(page),
        left: DOC_PAD_X,
    })
    .style(move |_| container::Style {
        // Canvas do documento: mesmo fundo da janela (Stitch Layer 0).
        background: Some(Background::Color(t.bg)),
        ..container::Style::default()
    })
    .into()
}

/// Retângulo desenhável (px CSS, espaço exibido); `kind: None` = seleção ativa.
/// `marker: true` = quadrado compacto de nota (não segue o traço do kind).
struct DrawMark {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    kind: Option<AnnotKind>,
    /// Cor nomeada da marcação (#132); `None` = seleção (sem cor própria).
    color: Option<crate::session::AnnotColor>,
    marker: bool,
    /// Candidato do arrasto de nota: contorno claro pontilhado (o original
    /// segue sólido até o soltar).
    ghost: bool,
    selected: bool,
}

/// Camada transparente sobre a folha (issue #30): desenha marcações/seleção
/// e traduz o arrasto em PointerDown/Move/Up (a seleção não tinha emissor).
struct MarkLayer {
    page: PageNo,
    media: MediaBox,
    rotation: u8,
    size: Size,
    marks: Vec<DrawMark>,
}

#[derive(Default)]
struct MarkDrag {
    pressing: bool,
}

impl Program<Message> for MarkLayer {
    type State = MarkDrag;

    fn update(
        &self,
        state: &mut Self::State,
        event: &CanvasEvent,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<CanvasAction<Message>> {
        let page_pt = |p: Point| {
            page_pt_at(
                [p.x, p.y],
                self.media,
                self.rotation,
                self.size.width,
                self.size.height,
            )
        };
        match event {
            CanvasEvent::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                match cursor.position_in(bounds) {
                    Some(at) => {
                        state.pressing = true;
                        // Captura para o arrasto não borbulhar.
                        Some(
                            CanvasAction::publish(Message::PointerDown {
                                page: self.page,
                                page_pt: page_pt(at),
                                // Canto da folha na janela: a sessão não vê o
                                // layout, e o post-it nasce ancorado nele.
                                sheet: [bounds.x, bounds.y],
                            })
                            .and_capture(),
                        )
                    }
                    None => None,
                }
            }
            CanvasEvent::Mouse(mouse::Event::CursorMoved { .. }) => {
                if !state.pressing {
                    return None;
                }
                // Fora da folha, fixa na borda (o arrasto continua valendo).
                let at = cursor.position_in(bounds).unwrap_or_else(|| {
                    let p = cursor.position().unwrap_or(Point::new(0.0, 0.0));
                    Point::new(
                        (p.x - bounds.x).clamp(0.0, bounds.width),
                        (p.y - bounds.y).clamp(0.0, bounds.height),
                    )
                });
                Some(CanvasAction::publish(Message::PointerMove {
                    page: self.page,
                    page_pt: page_pt(at),
                }))
            }
            CanvasEvent::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                if !state.pressing {
                    return None;
                }
                state.pressing = false;
                match cursor.position_in(bounds) {
                    Some(at) => Some(CanvasAction::publish(Message::PointerUp {
                        page: self.page,
                        page_pt: page_pt(at),
                    })),
                    // Solta fora da folha: cancela (sem Up, a âncora do press
                    // e o arrasto de nota ficariam presos).
                    None => Some(CanvasAction::publish(Message::DragCancelled)),
                }
            }
            _ => None,
        }
    }

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &iced::Renderer,
        _theme: &iced::Theme,
        _bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, self.size);
        // Traço do ghost: o mesmo para todos (fatia estática).
        const GHOST_DASH: [f32; 2] = [6.0, 4.0];
        for m in &self.marks {
            let rect = Path::rectangle(Point::new(m.x, m.y), Size::new(m.w, m.h));
            // Ghost do arrasto de nota: contorno claro pontilhado — a nota
            // fica onde está até o soltar.
            if m.ghost {
                frame.fill(&rect, Color::from_rgba(0.99, 0.80, 0.20, 0.25));
                frame.stroke(
                    &rect,
                    Stroke {
                        style: Style::Solid(STICKY),
                        width: 1.5,
                        line_dash: LineDash {
                            segments: &GHOST_DASH,
                            offset: 0,
                        },
                        ..Stroke::default()
                    },
                );
                continue;
            }
            // Nota: o papel continua amarelo — a folha é sempre branca e o
            // texto do post-it precisa de tinta escura sobre fundo claro — mas
            // a borda assume a cor nomeada da nota (#132), para o marcador
            // acompanhar o sublinhado de ancoragem em vez de ficar de fora.
            if m.marker {
                frame.fill(&rect, STICKY);
                let ink = m.color.map_or_else(
                    || kiri::annot_stroke(AnnotColor::Yellow),
                    kiri::annot_stroke,
                );
                frame.stroke(
                    &rect,
                    Stroke {
                        style: Style::Solid(ink),
                        width: 1.5,
                        ..Stroke::default()
                    },
                );
                if m.selected {
                    stroke_selected(&mut frame, &rect);
                }
                continue;
            }
            // Cor da marcação: usa a cor nomeada (#132) quando disponível;
            // a seleção mantém a cor histórica (sem AnnotColor).
            let annot_color = m.color;
            match m.kind {
                None => frame.fill(&rect, Color::from_rgba(0.25, 0.45, 1.0, 0.30)),
                // O highlight não é desenhado aqui: ele é multiplicado no
                // bitmap da página (CLA-64), senão o alpha clarearia a glifa.
                Some(AnnotKind::Highlight) => {}
                Some(AnnotKind::Underline) => {
                    let stroke = annot_color
                        .map_or_else(|| kiri::annot_stroke(AnnotColor::Blue), kiri::annot_stroke);
                    frame.stroke(
                        &Path::line(
                            Point::new(m.x, m.y + m.h - 1.0),
                            Point::new(m.x + m.w, m.y + m.h - 1.0),
                        ),
                        Stroke {
                            style: Style::Solid(stroke),
                            width: 2.0,
                            ..Stroke::default()
                        },
                    )
                }
                // Nota: sublinhado sutil só para ancorar o trecho na folha.
                Some(AnnotKind::Note) if !m.marker => {
                    let stroke = annot_color.map_or_else(
                        || kiri::annot_stroke(AnnotColor::Yellow),
                        kiri::annot_stroke,
                    );
                    frame.stroke(
                        &Path::line(
                            Point::new(m.x, m.y + m.h - 1.0),
                            Point::new(m.x + m.w, m.y + m.h - 1.0),
                        ),
                        Stroke {
                            style: Style::Solid(stroke),
                            width: 1.5,
                            ..Stroke::default()
                        },
                    )
                }
                Some(AnnotKind::Strikeout) => {
                    let stroke = annot_color
                        .map_or_else(|| kiri::annot_stroke(AnnotColor::Red), kiri::annot_stroke);
                    frame.stroke(
                        &Path::line(
                            Point::new(m.x, m.y + m.h * 0.5),
                            Point::new(m.x + m.w, m.y + m.h * 0.5),
                        ),
                        Stroke {
                            style: Style::Solid(stroke),
                            width: 2.0,
                            ..Stroke::default()
                        },
                    )
                }
                // Nota marker: renderizado separadamente abaixo.
                _ => {}
            }
            if m.selected {
                stroke_selected(&mut frame, &rect);
            }
        }
        vec![frame.into_geometry()]
    }

    fn mouse_interaction(
        &self,
        _state: &Self::State,
        _bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        mouse::Interaction::Text
    }
}

/// Foca o editor do post-it recém-aberto (autofocus): o `text_editor` do iced
/// não expõe `Id`, então `operation::focus` não o alcança — aqui o alvo é o
/// único campo focável sem id (e os demais perdem o foco, como no `focus`).
/// A operação roda no quadro seguinte, sobre a árvore que já tem o post-it.
pub fn focus_postit() -> Task<Message> {
    struct FocusEditor;

    impl Operation<Message> for FocusEditor {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<Message>)) {
            operate(self);
        }

        fn focusable(
            &mut self,
            id: Option<&WidgetId>,
            _bounds: Rectangle,
            state: &mut dyn Focusable,
        ) {
            if id.is_none() {
                state.focus();
            } else {
                state.unfocus();
            }
        }
    }

    operate(FocusEditor)
}

/// Tira o foco de todo campo da árvore. O cartão de impressão não tem campo
/// em "Todas" (só em "De–Até"), então sem isto o texto digitado continua indo
/// para a busca atrás do modal; `operation::focus` desfoca tudo que não é o
/// alvo, e aqui o alvo não existe (#288).
pub fn clear_focus() -> Task<Message> {
    struct ClearFocus;

    impl Operation<Message> for ClearFocus {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<Message>)) {
            operate(self);
        }

        fn focusable(
            &mut self,
            _id: Option<&WidgetId>,
            _bounds: Rectangle,
            state: &mut dyn Focusable,
        ) {
            state.unfocus();
        }
    }

    operate(ClearFocus)
}

/// Espaço entre a escala da superfície e a escala física da folha ainda lido
/// como "1:1". `Scale` guarda o fator quantizado em 1/1000, então o pior desvio
/// é 0,0005 e este limiar é o dobro dele.
const SCALE_EPSILON: f32 = 0.001;

/// Amostragem da folha desenhada: compara a escala física da folha (zoom CSS ×
/// DPR, `Ready::page_scale`) com a escala em que o bitmap em cache foi
/// rasterizado. Todo o cálculo do `device` mora aqui para o teste poder
/// observá-lo — se o DPR sair dele, o Retina cai em `Linear` e volta o borrão
/// (CLA-102).
fn page_filter_for(
    ready: &Ready,
    page: PageNo,
    surface_scale: Scale,
) -> iced::widget::image::FilterMethod {
    page_filter(ready.page_scale(page).factor(), surface_scale.factor())
}

/// Amostragem da folha: vizinho mais próximo quando o bitmap tem exatamente os
/// pixels físicos da folha — o texel vai à tela sem reamostrar. O linear do
/// iced amostra com deslocamento de subpixel e engorda a borda do glifo
/// (CLA-102); ele fica para bitmap de outra escala, enquanto o render novo não
/// chega, onde o vizinho mais próximo ampliaria degraus de 1 px.
fn page_filter(device: f32, surface: f32) -> iced::widget::image::FilterMethod {
    if (surface - device).abs() < SCALE_EPSILON {
        iced::widget::image::FilterMethod::Nearest
    } else {
        iced::widget::image::FilterMethod::Linear
    }
}

/// Folha com overlay: imagem em tamanho fixo + canvas transparente da mesma
/// medida (view e canvas dividem `cw`/`ch`, então o mapeamento alinha).
/// Folha desenhada: bitmap da página inteira preenche a caixa; recorte ocupa
/// só o pedaço que lhe toca, deslocado pela origem e cortado na borda da folha.
fn page_bitmap<'a>(
    ready: &Ready,
    page: PageNo,
    surface: &CachedSurface,
    sw: f32,
    sh: f32,
    rotated: MediaBox,
) -> Element<'a, Message> {
    let image =
        image(surface.image.clone()).filter_method(page_filter_for(ready, page, surface.scale));
    let Some(region) = surface.region else {
        return image
            .width(Length::Fixed(sw))
            .height(Length::Fixed(sh))
            .into();
    };
    // Proporção tirada da escala do próprio bitmap: uma folha de outra escala
    // (fallback) estica igual, e o recorte segue colado nela.
    let px_per_pt = surface.scale.factor();
    let full_w = (rotated.width * px_per_pt).max(1.0);
    let full_h = (rotated.height * px_per_pt).max(1.0);
    let fx = sw / full_w;
    let fy = sh / full_h;
    container(
        image
            .width(Length::Fixed(region.width as f32 * fx))
            .height(Length::Fixed(region.height as f32 * fy)),
    )
    .width(Length::Fixed(sw))
    .height(Length::Fixed(sh))
    .padding(Padding {
        top: (region.top as f32 * fy).max(0.0),
        right: 0.0,
        bottom: 0.0,
        left: (region.left as f32 * fx).max(0.0),
    })
    .clip(true)
    .into()
}

fn with_marks<'a>(
    ready: &Ready,
    page: PageNo,
    cw: f32,
    sheet: Element<'a, Message>,
) -> Element<'a, Message> {
    let media = ready.media(page);
    let rotated = ready.rotated_media(page);
    let ch = cw * rotated.height.max(1.0) / rotated.width.max(1.0);
    let size = Size::new(cw, ch);
    let mut marks = Vec::new();
    if let Some((sel_page, quads)) = ready.selection_quads() {
        if sel_page == page {
            for quad in &quads {
                let [x, y, w, h] = display_rect(*quad, media, ready.view_rotation, cw, ch);
                marks.push(DrawMark {
                    x,
                    y,
                    w,
                    h,
                    kind: None,
                    color: None,
                    marker: false,
                    ghost: false,
                    selected: false,
                });
            }
        }
    }
    for a in ready.annotations.iter().filter(|a| a.page == page) {
        let selected = ready.selected_annot() == Some(a.id);
        for (i, quad) in a.quads.iter().enumerate() {
            let [x, y, w, h] = display_rect(*quad, media, ready.view_rotation, cw, ch);
            marks.push(DrawMark {
                x,
                y,
                w,
                h,
                kind: Some(a.kind),
                color: Some(a.color),
                marker: false,
                ghost: false,
                selected,
            });
            // Nota: marcador compacto — na origem do primeiro quad ou onde o
            // arrasto o deixou (`Annotation::marker`); o trecho não se move.
            if a.kind == AnnotKind::Note && i == 0 {
                let side = marker_side(&a.quads, media, ready.view_rotation, cw, ch);
                let [mx, my] = display_pt(a.marker_pt(), media, ready.view_rotation, cw, ch);
                marks.push(DrawMark {
                    x: mx,
                    y: my,
                    w: side,
                    h: side,
                    kind: Some(AnnotKind::Note),
                    color: Some(a.color),
                    marker: true,
                    ghost: false,
                    selected,
                });
            }
        }
    }
    // Marcador arrastado: ghost = só o ícone, em contorno pontilhado claro, na
    // posição candidata (o marcador sólido fica onde está até o soltar).
    if let Some((id, marker_pt)) = ready.note_drag_ghost(page) {
        if let Some(note) = ready.annotations.iter().find(|a| a.id == id) {
            let side = marker_side(&note.quads, media, ready.view_rotation, cw, ch);
            let [x, y] = display_pt(marker_pt, media, ready.view_rotation, cw, ch);
            marks.push(DrawMark {
                x,
                y,
                w: side,
                h: side,
                kind: Some(AnnotKind::Note),
                color: Some(note.color),
                marker: true,
                ghost: true,
                selected: false,
            });
        }
    }
    let layer = MarkLayer {
        page,
        media,
        rotation: ready.view_rotation,
        size,
        marks,
    };
    stack![
        sheet,
        Canvas::new(layer)
            .width(Length::Fixed(cw))
            .height(Length::Fixed(ch)),
    ]
    .into()
}

fn stroke_selected(frame: &mut Frame, rect: &Path) {
    frame.stroke(
        rect,
        Stroke {
            style: Style::Solid(Color::from_rgb(0.15, 0.45, 0.95)),
            width: 1.5,
            ..Stroke::default()
        },
    );
}

/// Escopo do veredito: bytes como abertos, não o disco atual nem as marcações
/// desta sessão.
pub(crate) fn signature_scope_note(lang: crate::i18n::Lang) -> &'static str {
    lang.pick(
        "Vale para o arquivo como foi aberto, sem as marcações da sessão.",
        "Applies to the file as it was opened, without this session's marks.",
    )
}

fn signatures_panel(ready: &Ready, t: Tokens) -> Element<'_, Message> {
    let lang = t.lang;
    let mut col = column![section_title(lang.pick("Assinaturas", "Signatures"), t)].spacing(8);
    match &ready.signatures {
        Signatures::Pending(presence) => {
            let message = match presence {
                SignaturePresence::Indicated => lang.pick(
                    "Assinatura detectada. Ainda não verificada.",
                    "Signature detected. Not verified yet.",
                ),
                SignaturePresence::NoneDetected => {
                    lang.pick("Nenhuma assinatura detectada.", "No signatures detected.")
                }
                SignaturePresence::Unavailable => lang.pick(
                    "Não foi possível detectar assinaturas neste arquivo.",
                    "Could not detect signatures in this file.",
                ),
            };
            col = col
                .push(text(message).size(12).color(t.ink))
                .push(
                    crate::ui::action::primary(
                        t,
                        text(lang.pick("Verificar assinaturas", "Verify signatures")).size(12),
                    )
                    .size(crate::ui::Size::Regular)
                    .width(Length::Fill)
                    .on_press(Message::VerifySignatures)
                    .view(),
                )
                .push(text(signature_scope_note(lang)).size(10).color(t.muted));
        }
        Signatures::Verifying(_) => {
            col = col.push(
                crate::ui::action::primary(
                    t,
                    text(lang.pick("Verificando assinaturas…", "Verifying signatures…")).size(12),
                )
                .size(crate::ui::Size::Regular)
                .width(Length::Fill)
                .busy(true)
                .view(),
            );
        }
        Signatures::Unreadable { reason, .. } => {
            col = col
                .push(
                    text(t.lang.pick(
                        "As assinaturas não puderam ser lidas neste arquivo.",
                        "Signatures could not be read in this file.",
                    ))
                    .size(12)
                    .color(t.ink),
                )
                .push(text(reason).size(10).color(t.muted));
        }
        Signatures::Read(analysis) if analysis.signatures.is_empty() => {
            col = col
                .push(
                    text(t.lang.pick(
                        "Nenhuma assinatura neste arquivo.",
                        "No signatures in this file.",
                    ))
                    .size(12)
                    .color(t.muted),
                )
                .push(text(signature_scope_note(t.lang)).size(10).color(t.muted));
        }
        Signatures::Read(analysis) => {
            for sig in &analysis.signatures {
                let name = signer_title(sig, t.lang);
                let mut card = column![text(name).size(13).color(t.ink)].spacing(8);
                for check in sig_rows(sig, t.lang) {
                    card = card.push(
                        column![
                            text(check.title).size(10).color(t.muted),
                            row![
                                status_dot(kiri::check_color(t, check.severity)),
                                text(check.text).size(12).color(t.ink).width(Length::Fill),
                            ]
                            .spacing(8)
                            .align_y(Alignment::Start),
                        ]
                        .spacing(2),
                    );
                }
                for fact in sig_facts(sig, t.lang) {
                    card = card.push(text(fact).size(11).color(t.muted));
                }
                col = col.push(
                    container(card)
                        .width(Length::Fill)
                        .padding(12)
                        .style(kiri::panel_card_style(t)),
                );
            }
            col = col.push(text(signature_scope_note(t.lang)).size(10).color(t.muted));
        }
    }
    container(scrollable(col).height(Length::Fill))
        .width(Length::Fixed(SIG_PANEL_W))
        .height(Length::Fill)
        .padding(6)
        .style(kiri::panel_bg_style(t))
        .into()
}

/// Título de seção de painel: label-caps 10px, maiúsculas, `muted`.
fn section_title(label: &'static str, t: Tokens) -> Element<'static, Message> {
    text(label.to_uppercase()).size(10).color(t.muted).into()
}

/// Dot 8px de status (cartões de assinatura).
fn status_dot(color: Color) -> Element<'static, Message> {
    container(Space::new().width(Length::Fixed(8.0)))
        .width(Length::Fixed(8.0))
        .height(Length::Fixed(8.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(color)),
            border: Border {
                radius: 99.0.into(),
                ..Border::default()
            },
            ..container::Style::default()
        })
        .into()
}

/// Dimensões independentes de uma assinatura. Cada uma sai de um check que o
/// `tsuro-sign` executou; sem resultado, fica "não verificada".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ContentCheck {
    Matches,
    /// `DocumentModified` com cobertura total: o digest não confere.
    Altered,
    /// `DocumentModified` com cobertura parcial: o engine não separa alteração
    /// de bytes posteriores, então o rótulo não afirma nenhum dos dois.
    AlteredOrAppended,
    NotVerified,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CoverageCheck {
    WholeFile,
    PartialFile,
    NotVerified,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CryptoCheck {
    Passed,
    UnsupportedDigest,
    /// tsuro-sign sobrescreve o status ao achar bytes fora do intervalo, então o
    /// resultado RSA original some: não dá para afirmar nem aprovação nem falha.
    UnavailablePartialCoverage,
    NotVerified,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ClockCheck {
    WithinValidity,
    Expired,
    NotYetValid,
    NotVerified,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SigChecks {
    content: ContentCheck,
    coverage: CoverageCheck,
    crypto: CryptoCheck,
    clock: ClockCheck,
}

/// Dimensões a partir dos campos de `SignatureInfo`, na ordem de `verify_cms`.
/// `status` mistura etapas, então cada dimensão lê só o que a etapa garante.
fn sig_checks(sig: &SignatureInfo) -> SigChecks {
    use SignatureStatus as S;
    let digest = sig.digest_algorithm.as_deref();
    // Estes status só existem depois de o digest SHA-256 e a RSA baterem.
    let sha256_passed = digest == Some("SHA-256")
        && matches!(
            sig.status,
            S::Valid | S::IntactButUntrusted | S::CertificateExpired | S::CertificateNotYetValid
        );
    let sha1_matched =
        sig.status == S::Unsupported && digest == Some("SHA-1") && sig.covers_whole_document;
    let content = if sig.byte_range.is_none() {
        ContentCheck::NotVerified
    } else if sig.status == S::DocumentModified {
        if sig.covers_whole_document {
            ContentCheck::Altered
        } else {
            ContentCheck::AlteredOrAppended
        }
    } else if sha256_passed || sha1_matched {
        ContentCheck::Matches
    } else {
        ContentCheck::NotVerified
    };
    let coverage = match (sig.byte_range, sig.covers_whole_document) {
        (None, _) => CoverageCheck::NotVerified,
        (Some(_), true) => CoverageCheck::WholeFile,
        (Some(_), false) => CoverageCheck::PartialFile,
    };
    let crypto = if sha256_passed {
        CryptoCheck::Passed
    } else if sig.status == S::DocumentModified
        && sig.byte_range.is_some()
        && !sig.covers_whole_document
    {
        // Sem ByteRange a RSA nunca roda. Com ele, pode ter rodado e tsuro-sign
        // sobrescreveu o status com bytes fora do intervalo.
        CryptoCheck::UnavailablePartialCoverage
    } else if matches!(sig.status, S::Unsupported | S::IntactButUntrusted)
        && digest.is_some_and(|alg| alg != "SHA-256")
    {
        CryptoCheck::UnsupportedDigest
    } else {
        CryptoCheck::NotVerified
    };
    let clock = match sig.status {
        S::CertificateExpired => ClockCheck::Expired,
        S::CertificateNotYetValid => ClockCheck::NotYetValid,
        S::Valid | S::IntactButUntrusted if sha256_passed && sig.certificate.is_some() => {
            ClockCheck::WithinValidity
        }
        _ => ClockCheck::NotVerified,
    };
    SigChecks {
        content,
        coverage,
        crypto,
        clock,
    }
}

impl ContentCheck {
    fn label(self, lang: Lang) -> &'static str {
        match self {
            Self::Matches => {
                lang.pick("Confere com o resumo assinado", "Matches the signed digest")
            }
            Self::Altered => lang.pick(
                "Não confere com o resumo assinado, ou o resumo não pôde ser lido",
                "Does not match the signed digest, or the digest could not be read",
            ),
            Self::AlteredOrAppended => lang.pick(
                "Alterado, ou com bytes depois da assinatura: não dá para separar",
                "Changed, or bytes added after signing: cannot tell apart",
            ),
            Self::NotVerified => lang.pick("Não verificado", "Not verified"),
        }
    }

    fn severity(self) -> CheckSeverity {
        match self {
            Self::Matches => CheckSeverity::Passed,
            Self::Altered => CheckSeverity::Failure,
            Self::AlteredOrAppended | Self::NotVerified => CheckSeverity::Attention,
        }
    }
}

impl CoverageCheck {
    fn label(self, lang: Lang) -> &'static str {
        match self {
            Self::WholeFile => lang.pick(
                "O intervalo assinado cobre o arquivo inteiro",
                "The signed range covers the whole file",
            ),
            Self::PartialFile => lang.pick(
                "O intervalo assinado não cobre o arquivo inteiro",
                "The signed range does not cover the whole file",
            ),
            Self::NotVerified => lang.pick(
                "Não verificado: intervalo de bytes ausente",
                "Not verified: byte range missing",
            ),
        }
    }

    fn severity(self) -> CheckSeverity {
        match self {
            Self::WholeFile => CheckSeverity::Passed,
            Self::PartialFile | Self::NotVerified => CheckSeverity::Attention,
        }
    }
}

impl CryptoCheck {
    fn label(self, lang: Lang) -> &'static str {
        match self {
            Self::Passed => lang.pick(
                "Confere com a chave pública do certificado no PDF",
                "Matches the public key of the certificate in the PDF",
            ),
            Self::UnsupportedDigest => lang.pick(
                "Não verificada: algoritmo de resumo sem suporte",
                "Not verified: digest algorithm not supported",
            ),
            Self::UnavailablePartialCoverage => lang.pick(
                "Não verificada: resultado indisponível quando o intervalo não cobre o arquivo inteiro",
                "Not verified: result unavailable when the signed range does not cover the whole file",
            ),
            Self::NotVerified => lang.pick(
                "Não verificada: a checagem não passou ou não pôde ser feita",
                "Not verified: the check did not pass or could not run",
            ),
        }
    }

    fn severity(self) -> CheckSeverity {
        match self {
            Self::Passed => CheckSeverity::Passed,
            Self::UnsupportedDigest | Self::UnavailablePartialCoverage | Self::NotVerified => {
                CheckSeverity::Attention
            }
        }
    }
}

impl ClockCheck {
    fn label(self, lang: Lang) -> &'static str {
        match self {
            Self::WithinValidity => lang.pick(
                "Dentro do prazo; não prova a data da assinatura",
                "Within validity; does not prove the signing date",
            ),
            Self::Expired => lang.pick(
                "Vencido neste relógio; não mostra se valia na assinatura",
                "Expired on this clock; does not show whether it was valid when signed",
            ),
            Self::NotYetValid => lang.pick(
                "Ainda não válido neste relógio",
                "Not yet valid on this clock",
            ),
            Self::NotVerified => lang.pick("Não verificado", "Not verified"),
        }
    }

    fn severity(self) -> CheckSeverity {
        match self {
            Self::WithinValidity => CheckSeverity::Passed,
            Self::Expired | Self::NotYetValid | Self::NotVerified => CheckSeverity::Attention,
        }
    }
}

/// Linha da ficha: título da dimensão, rótulo do estado e gravidade (cor).
struct CheckRow {
    title: &'static str,
    text: &'static str,
    severity: CheckSeverity,
}

/// Cinco linhas fixas, sem Vec: o dot do escudo consome isto a cada frame.
fn sig_rows(sig: &SignatureInfo, lang: Lang) -> [CheckRow; 5] {
    let checks = sig_checks(sig);
    [
        CheckRow {
            title: lang.pick("Conteúdo assinado", "Signed content"),
            text: checks.content.label(lang),
            severity: checks.content.severity(),
        },
        CheckRow {
            title: lang.pick("Cobertura do arquivo", "File coverage"),
            text: checks.coverage.label(lang),
            severity: checks.coverage.severity(),
        },
        CheckRow {
            title: lang.pick("Assinatura criptográfica", "Cryptographic signature"),
            text: checks.crypto.label(lang),
            severity: checks.crypto.severity(),
        },
        CheckRow {
            title: lang.pick(
                "Certificado no relógio deste computador",
                "Certificate on this computer's clock",
            ),
            text: checks.clock.label(lang),
            severity: checks.clock.severity(),
        },
        // tsuro-sign não confere cadeia nem âncora: a linha é fixa até existir essa checagem.
        CheckRow {
            title: lang.pick("Cadeia de confiança", "Trust chain"),
            text: lang.pick(
                "Não verificada. Sem âncoras de confiança neste app; isso não é confiança pública.",
                "Not verified. No trust anchors in this app; this is not public trust.",
            ),
            severity: CheckSeverity::Attention,
        },
    ]
}

/// De onde vem o nome exibido. Só `Certificate` foi conferido com o certificado;
/// `Declared` é o /Name escrito no PDF, que qualquer um pode preencher.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SignerSource<'a> {
    Certificate(&'a str),
    Declared(&'a str),
    Unknown,
}

fn signer_source(sig: &SignatureInfo) -> SignerSource<'_> {
    if let Some(cn) = sig
        .certificate
        .as_ref()
        .and_then(|c| c.common_name.as_deref())
    {
        SignerSource::Certificate(cn)
    } else if let Some(name) = sig.signer_name.as_deref() {
        SignerSource::Declared(name)
    } else {
        SignerSource::Unknown
    }
}

/// Nome do cartão: o do certificado, senão o declarado no PDF, senão genérico.
fn signer_title(sig: &SignatureInfo, lang: Lang) -> &str {
    match signer_source(sig) {
        SignerSource::Certificate(name) | SignerSource::Declared(name) => name,
        SignerSource::Unknown => lang.pick("Assinante", "Signer"),
    }
}

/// Fatos do certificado e do PDF, mostrados sem o rótulo de verificação.
fn sig_facts(sig: &SignatureInfo, lang: Lang) -> Vec<String> {
    let mut facts = Vec::new();
    if matches!(signer_source(sig), SignerSource::Declared(_)) {
        facts.push(
            lang.pick(
                "Nome declarado no PDF, não conferido com o certificado",
                "Name declared in the PDF, not checked against the certificate",
            )
            .to_string(),
        );
    }
    if sig.certificate.as_ref().is_some_and(|c| c.is_self_signed) {
        facts.push(
            lang.pick(
                "Titular e emissor têm o mesmo nome",
                "Subject and issuer have the same name",
            )
            .to_string(),
        );
    }
    if let Some(time) = &sig.signing_time {
        facts.push(format!(
            "{} {time}",
            lang.pick(
                "Data declarada no PDF, não verificada:",
                "Date declared in the PDF, not verified:",
            )
        ));
    }
    facts
}

/// Trilho da barra indeterminada de abertura (issue #41): 2px, como o
/// progresso de página (`progress`), mas com um segmento que desliza.
const LOADING_BAR_W: f32 = 220.0;
const LOADING_SEG_W: f32 = 72.0;
/// Passos do ciclo do segmento. `Session::Loading.phase` só conta tiques
/// (não é porcentagem — o restante é fechado aqui no `%`).
pub(crate) const LOADING_STEPS: u16 = 12;

/// X do segmento dentro do trilho: 0 → direita, e volta ao início no ciclo
/// seguinte. Sem porcentagem falsa: a fase dá a posição, nunca a fração
/// carregada. `track` é a largura do trilho — o fluxo de abertura usa
/// `LOADING_BAR_W`; o rodapé de impressão usa a largura interna do cartão.
fn sweep_x(phase: u16, track: f32) -> f32 {
    let step = f32::from(phase % LOADING_STEPS);
    (track - LOADING_SEG_W).max(0.0) * step / f32::from(LOADING_STEPS - 1)
}

/// Barra indeterminada: trilho `surface` 2px com segmento `accent` deslizando.
fn loading_bar(phase: u16, track: f32, t: Tokens) -> Element<'static, Message> {
    loading_bar_x(sweep_x(phase, track), track, t)
}

/// A mesma barra com o segmento já posicionado — o rodapé de impressão passa
/// o X do passo com `ease-in-out` (`sweep_x_eased`), a abertura usa o linear.
fn loading_bar_x(x: f32, track: f32, t: Tokens) -> Element<'static, Message> {
    let segment = container(Space::new().width(Length::Fill))
        .width(Length::Fixed(LOADING_SEG_W))
        .height(Length::Fixed(2.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(t.accent)),
            ..container::Style::default()
        });
    container(row![Space::new().width(Length::Fixed(x)), segment])
        .width(Length::Fixed(track))
        .height(Length::Fixed(2.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(t.surface)),
            ..container::Style::default()
        })
        .into()
}

/// Varredura com `ease-in-out` (cosseno): parte e chega devagar, sem os degraus
/// de 47 px que o passo linear do #41 deixa no trilho de 588 px.
fn sweep_x_eased(phase: u16, track: f32) -> f32 {
    let step = f32::from(phase % LOADING_STEPS) / f32::from(LOADING_STEPS - 1);
    let eased = 0.5 - 0.5 * (std::f32::consts::PI * step).cos();
    (track - LOADING_SEG_W).max(0.0) * eased
}

/// Ciclo dos pontos do rótulo de envio, em tiques de 90 ms: 12 ≈ 1,1 s, com 4
/// de atraso (0,36 s) entre um ponto e o seguinte. Atraso de um terço do ciclo
/// mantém os três exatamente fora de fase: sempre um aceso, os outros dois
/// apagados — o "um por vez" do `text-dots` do loading-ui, sem os três
/// brilhando junto.
const SENDING_DOT_CYCLE: u16 = 12;
const SENDING_DOT_DELAY: u16 = 4;
const SENDING_DOTS: u16 = 3;

/// Alpha do ponto `index` na fase: 0 no início do ciclo, 1 na metade, 0 no fim.
/// A curva é o cosseno do `text-dots` (`opacity 0 → 1 → 0`, `ease-in-out`).
fn dot_alpha(phase: u16, index: u16) -> f32 {
    let at = (phase + SENDING_DOT_CYCLE - index * SENDING_DOT_DELAY) % SENDING_DOT_CYCLE;
    let turn = std::f32::consts::TAU * f32::from(at) / f32::from(SENDING_DOT_CYCLE);
    0.5 - 0.5 * turn.cos()
}

/// Pontos do rótulo "Enviando" (issue #204): três pontos no mesmo lugar da
/// reticência — a fase acende um por vez, sem mexer na largura do botão.
fn sending_dots(phase: u16, color: Color) -> Element<'static, Message> {
    let mut dots = row![].spacing(1.0).align_y(Alignment::Center);
    for index in 0..SENDING_DOTS {
        dots = dots.push(text(".").size(13).color(Color {
            a: dot_alpha(phase, index),
            ..color
        }));
    }
    dots.into()
}

/// Nome do arquivo no chrome de abertura/falha (o caminho completo não cabe).
fn source_name(source: &OpenSource) -> String {
    let path = source.path();
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

/// Tela de abertura (issue #41): a folha entra em esqueleto — a silhueta da
/// página no lugar do documento (spec v0.9, estado A) — com o nome do
/// arquivo, "Abrindo…" e a barra indeterminada logo abaixo.
fn opening(source: &OpenSource, phase: u16, t: Tokens) -> Element<'_, Message> {
    let mut lines = column![].spacing(14).padding(Padding::from([56, 52]));
    for i in 0..9 {
        let w = match i % 4 {
            0 => 380.0,
            1 => 300.0,
            2 => 350.0,
            _ => 240.0,
        };
        lines = lines.push(skeleton_line(w, t.track));
    }

    let sheet = container(lines)
        .width(Length::Fixed(484.0))
        .height(Length::Fill)
        .max_height(600.0)
        .style(move |_| container::Style {
            background: Some(Background::Color(t.page)),
            border: Border {
                width: 1.0,
                color: t.hairline,
                radius: 3.0.into(),
            },
            ..container::Style::default()
        });

    container(
        column![
            row![
                text(source_name(source)).size(13).color(t.muted),
                text(t.lang.pick("Abrindo…", "Opening…"))
                    .size(13)
                    .color(t.faint),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
            sheet,
            container(loading_bar(phase, LOADING_BAR_W, t)).width(Length::Fixed(484.0)),
        ]
        .spacing(14)
        .align_x(Alignment::Center),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .center_x(Length::Fill)
    .center_y(Length::Fill)
    .into()
}

/// Barra do esqueleto: bloco arredondado onde o texto da página vai entrar.
fn skeleton_line(width: f32, color: Color) -> Element<'static, Message> {
    container(
        Space::new()
            .width(Length::Fixed(width))
            .height(Length::Fixed(9.0)),
    )
    .width(Length::Fixed(width))
    .height(Length::Fixed(9.0))
    .style(move |_| container::Style {
        background: Some(Background::Color(color)),
        border: Border {
            radius: 4.0.into(),
            ..Border::default()
        },
        ..container::Style::default()
    })
    .into()
}

/// Falha ao abrir (issue #41): o erro toma o lugar da barra — nunca spinner
/// preso. A ação fica na própria tela (spec v0.9, estado B): tentar o mesmo
/// arquivo de novo ou abrir outro.
fn failed<'a>(
    source: &'a OpenSource,
    message: &'a str,
    warning: Option<&'a str>,
    t: Tokens,
) -> Element<'a, Message> {
    let mut lines = column![
        text(t.lang.pick(
            "Não foi possível abrir o documento",
            "Could not open the document"
        ))
        .size(16),
        text(source_name(source)).size(13).color(t.muted),
        text(message).size(13).color(t.danger),
    ];
    // Aviso do gesto que não deu em nada (seletor que não abriu): fica na
    // tela de erro, onde o botão "Abrir outro" vive (L34).
    if let Some(warning) = warning {
        lines = lines.push(text(warning).size(13).color(t.warn));
    }
    container(
        column![
            lines,
            row![
                button(text(t.lang.pick("Tentar novamente", "Try again")).size(13))
                    .on_press(Message::RetryOpen)
                    .padding(Padding::from([7, 14]))
                    .style(kiri::sheet_action_style(t)),
                button(text(t.lang.pick("Abrir outro", "Open another")).size(13))
                    .on_press(Message::PickFile)
                    .padding(Padding::from([7, 14]))
                    .style(kiri::sheet_action_style(t)),
            ]
            .spacing(8),
        ]
        .spacing(12)
        .align_x(Alignment::Center),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .center_x(Length::Fill)
    .center_y(Length::Fill)
    .into()
}

#[cfg(test)]
mod tests {
    use super::{
        annot_row_visible, annot_swatch_target, chrome_rows, command_row_height, dot_alpha,
        offer_is_step_back, outline_title, page_filter, page_filter_for, print_layout,
        selection_count_text, settings_column_width, settings_groups, settings_row_anchor,
        swatch_spec, sweep_x, sweep_x_eased, tool_group_width, update_badge, update_badge_parts,
        update_badge_width, SettingsControl, SettingsRowSpec, SwatchInherit, ANNOT_CHIP,
        ANNOT_CHIP_PAD, ANNOT_ROW_MIN_WIDTH, INHERIT_DIAGONAL, INHERIT_OUTLINE, LOADING_BAR_W,
        LOADING_SEG_W, LOADING_STEPS, MIN_WINDOW_WIDTH, PRINT_BANNER_H, PRINT_CARD_MIN_W,
        PRINT_CARD_PAD, PRINT_CARD_W, PRINT_CHROME_H, PRINT_CONTROLS_H, PRINT_CONTROLS_MIN_W,
        PRINT_GAP, PRINT_MARGIN, PRINT_PAGER_H, PRINT_PAGE_MAX_H, PRINT_PREVIEW_INSET,
        PRINT_PREVIEW_MIN_W, PRINT_TEMP_ROW_H, SENDING_DOT_CYCLE, SETTINGS_CONTENT_MIN_W,
        SETTINGS_CONTENT_W, SETTINGS_MAIN_TOP, SETTINGS_ROW_CONFIRM_H, SETTINGS_ROW_CONTROL_GAP,
        SETTINGS_ROW_H, SETTINGS_ROW_HINT_H, SETTINGS_ROW_PAD, SETTINGS_ROW_TALL_H,
        SETTINGS_ROW_THEME_H, SETTINGS_SEC_H, SETTINGS_SEG_TRACK_PAD, SETTINGS_TOPBAR_GAP,
        SETTINGS_TOPBAR_H,
    };
    use crate::i18n::Lang;
    use crate::kiri::{Theme, Tokens};
    use crate::page::Viewport;
    use crate::prefs::{Channel, ThemePref};
    use crate::session::{
        Message, SettingsPanel, SettingsSection, StepBackAsk, UpdateState, ViewMode,
    };

    fn settings_tokens() -> Tokens {
        Tokens::for_theme(Theme::Dark, Lang::Pt)
    }

    #[test]
    fn selection_count_is_singular_only_for_one() {
        assert_eq!(selection_count_text(0, Lang::Pt), "Seleção: 0 caracteres");
        assert_eq!(selection_count_text(1, Lang::Pt), "Seleção: 1 caractere");
        assert_eq!(selection_count_text(2, Lang::Pt), "Seleção: 2 caracteres");
        assert_eq!(selection_count_text(0, Lang::En), "Selection: 0 characters");
        assert_eq!(selection_count_text(1, Lang::En), "Selection: 1 character");
        assert_eq!(selection_count_text(2, Lang::En), "Selection: 2 characters");
    }

    /// O contrato de altura das faixas novas, por plataforma: a faixa de
    /// comandos é o controle mais 8 (32/40/42) e a barra de estado é 24 nas
    /// três. Um leitor com documento desconta as duas, mais o progresso; a
    /// tela inicial e o Início por cima não descontam nada disso.
    #[test]
    fn the_reader_rows_are_the_ones_the_window_discounts() {
        // A faixa de comandos é o controle da plataforma mais 8 (32/40/42).
        // A métrica vem de `Metrics`, não de um literal do macOS: o mesmo
        // teste tem que passar no Windows e no Linux.
        let metrics = crate::kiri::Metrics::for_platform(crate::kiri::Metrics::current().platform);
        assert_eq!(
            command_row_height(),
            metrics.command_row_height(),
            "{:?}",
            metrics.platform
        );
        assert_eq!(
            metrics.command_row_height(),
            metrics.control + 8.0,
            "{:?}: controle + 8",
            metrics.platform
        );
        assert_eq!(crate::kiri::STATUS_HEIGHT, 24.0);
        let reader = chrome_rows(true);
        assert_eq!(
            reader.above,
            command_row_height() + crate::kiri::PROGRESS_HEIGHT
        );
        assert_eq!(reader.below, crate::kiri::STATUS_HEIGHT);
        assert_eq!(
            reader.height(),
            command_row_height() + crate::kiri::PROGRESS_HEIGHT + crate::kiri::STATUS_HEIGHT
        );
        // Sem documento (Início, carregando, erro) nenhuma das duas aparece;
        // a faixa de abas mora na barra e não soma linha nenhuma.
        let bare = chrome_rows(false);
        assert_eq!((bare.above, bare.below), (0.0, 0.0));
        assert_eq!(bare.height(), 0.0);
    }

    #[test]
    fn page_filter_snaps_only_when_the_bitmap_is_one_to_one() {
        use iced::widget::image::FilterMethod;
        // Retina a 100%: bitmap de 2× cai nos mesmos px físicos da folha.
        assert_eq!(page_filter(2.0, 2.0), FilterMethod::Nearest);
        // O arredondamento do alvo (1191 px para 1190,6) não muda a decisão.
        assert_eq!(page_filter(2.0, 2.001), FilterMethod::Nearest);
        // Bitmap da escala anterior (stale-while-revalidate): linear.
        assert_eq!(page_filter(2.0, 1.0), FilterMethod::Linear);
        assert_eq!(page_filter(0.5, 1.0), FilterMethod::Linear);
    }

    fn sample_ready() -> Option<crate::session::Ready> {
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../public/samples/sumario-folio.pdf");
        let bytes = std::fs::read(&path).ok()?;
        crate::session::Document::from_bytes(
            crate::session::OpenSource::Path(path),
            std::sync::Arc::<[u8]>::from(bytes),
        )
        .ok()
    }

    #[test]
    fn page_filter_snaps_at_the_scale_the_sheet_is_rendered() {
        use iced::widget::image::FilterMethod;
        let Some(mut ready) = sample_ready() else {
            return;
        };
        let page = ready.visible;
        ready.render_scale = 1.0;
        let one_x = ready.page_scale(page);
        // Tela sem DPR: o bitmap sai na escala CSS e casa com o device.
        assert_eq!(page_filter_for(&ready, page, one_x), FilterMethod::Nearest);
        ready.render_scale = 2.0;
        let two_x = ready.page_scale(page);
        // Retina: o bitmap sai em 2× e só casa se o device carregar o DPR.
        assert_eq!(page_filter_for(&ready, page, two_x), FilterMethod::Nearest);
        // Bitmap 1× na tela 2× (stale-while-revalidate): linear, não degraus.
        assert_eq!(page_filter_for(&ready, page, one_x), FilterMethod::Linear);
        // O device sem o DPR é o que devolveria o borrão do CLA-102 no Retina.
        assert_eq!(
            page_filter(ready.sheet_css(page), two_x.factor()),
            FilterMethod::Linear
        );
    }

    /// O grupo de ferramenta (issue #274) mora no mesmo bloco que escoa:
    /// sua largura sai do `Spec` do segmentado, a mesma fonte que o
    /// `view()` pinta, por plataforma — 52/68/72 px (macOS/Windows/Linux),
    /// dois segmentos de `control` mais o padding do trilho. A dobra é a
    /// mesma de antes: abaixo de 880 o grupo inteiro sai com o segmento de
    /// anotar, o piso de 700 não muda e nenhuma regra nova nasce.
    #[test]
    fn tool_group_width_comes_from_the_segment_spec_and_folds_with_annotation() {
        use crate::kiri::Platform;
        let expected = [
            (Platform::MacOs, 52.0),
            (Platform::Windows, 68.0),
            (Platform::Linux, 72.0),
        ];
        for (platform, width) in expected {
            assert_eq!(
                tool_group_width(crate::kiri::Metrics::for_platform(platform)),
                width,
                "{platform:?}: dois segmentos de control mais o trilho"
            );
        }
        // O custo cabe dentro do bloco que já escoa: em 880 o grupo
        // inteiro entra, em 879 ele sai junto com o anotar.
        assert!(annot_row_visible(ANNOT_ROW_MIN_WIDTH));
        assert!(!annot_row_visible(ANNOT_ROW_MIN_WIDTH - 1.0));
        assert_eq!(MIN_WINDOW_WIDTH, 700.0);
    }

    /// Largura da pílula da aba medida no render macOS de 1024 com o nome em
    /// 400, mais o que a fonte cresce quando a ativa vira 600 — o mesmo delta
    /// que o orçamento já paga (`ui::tab::label_width`), então os dois lados da
    /// conta continuam falando da mesma pílula.
    fn drawn_pill() -> f32 {
        const MEASURED_REGULAR: f32 = 118.0;
        let active = crate::ui::tab::Surface::Active;
        let label = crate::ui::tab::fit_label("guia-folio.pdf", active);
        MEASURED_REGULAR + crate::ui::tab::label_width(&label, active)
            - crate::ui::tab::label_width(&label, crate::ui::tab::Surface::Rest)
    }

    /// O eixo do chrome é o da **janela**, nas três plataformas: com folga, o
    /// centro do grupo cai no meio da janela — no macOS também, embora a margem
    /// esquerda reserve os 68 px dos semáforos nativos e a direita 8, o que põe
    /// o eixo do conteúdo 34 px à direita do eixo da janela. Ao apertar, o vão
    /// recua sem degrau (1 px de janela move o grupo no máximo 1 px), o grupo
    /// nunca passa do eixo para a direita e nunca sai pela margem esquerda.
    ///
    /// As larguras do grupo são as medidas no render macOS de 1024 (a pílula
    /// sai de `drawn_pill`, a faixa de comandos é 477): com o orçamento igual ao
    /// desenho, o centro tem de cair no eixo — era 550,5 a pílula e 503 a faixa
    /// antes desta conta.
    ///
    /// O vão vem do orçamento do desenho, `tab_pill_budget` e
    /// `command_group_budget`, lendo um documento de verdade: reservar demais
    /// (o trilho contado duas vezes) ou de menos move *este* centro para fora
    /// por metade do erro.
    #[test]
    fn centered_lead_puts_the_group_on_the_window_axis() {
        use crate::kiri::{Metrics, Platform};
        let mac = Metrics::for_platform(Platform::MacOs);
        let win = Metrics::for_platform(Platform::Windows);
        let linux = Metrics::for_platform(Platform::Linux);
        // A largura que o render mediu para a pílula, já no peso da ativa: o
        // mesmo número dos vizinhos, não um literal solto.
        let pill = drawn_pill();
        const DRAWN_COMMAND: f32 = 477.0;
        // A folga da asserção é a do orçamento contra o pixel: a tabela de
        // avanços estima o texto que o iced compõe, ~1 px por lado. Um erro de
        // reserva de 3 px ou mais move o centro 1,5 e cai fora.
        const AXIS_SLACK: f32 = 1.5;
        // A margem da barra é a do desenho, mais a moldura da raiz: no macOS a
        // faixa dos semáforos entra, nas outras plataformas não.
        assert_eq!(super::bar_pad(mac), (76.0, 8.0));
        assert_eq!(super::bar_pad(win), (8.0, 8.0));
        assert_eq!(super::bar_pad(linux), (8.0, 8.0));
        assert_eq!(super::ROOT_PAD, 4.0);

        // (centro do grupo, borda esquerda, folga com o vizinho da frente, vão)
        // no referencial da janela, para um grupo que começa em `before` depois
        // da margem da faixa.
        let place =
            |metrics: Metrics, window: f32, before: f32, group: f32, after: f32, gap: f32| {
                let (left, right) = super::bar_pad(metrics);
                let frame = (super::ROOT_PAD + left, super::ROOT_PAD + right);
                let shift = super::centered_lead(window, frame, before, group, after, gap);
                let left_edge = frame.0 + before + shift;
                let room = window - frame.1 - after - (left_edge + group);
                (left_edge + group / 2.0, left_edge, room, shift)
            };
        let tab = |m: Metrics, window: f32, group: f32| {
            let lead = 2.0 * m.button + 1.0 + 2.0 * 6.0;
            place(
                m,
                window,
                lead + super::TAB_CENTER_GAP,
                group,
                247.0,
                super::TAB_CENTER_GAP,
            )
        };
        let command = |m: Metrics, window: f32, group: f32| {
            place(
                m,
                window,
                0.0,
                group,
                3.0 * m.button + 8.0,
                super::COMMAND_CENTER_GAP,
            )
        };

        // 1024 é a largura em que o Claudio viu o defeito: os dois grupos no
        // eixo, sem a sobra dos semáforos empurrando a pílula para a direita.
        for metrics in [mac, win, linux] {
            for window in [880.0, 1024.0, 1200.0, 1600.0] {
                for (name, (center, left_edge, room, _)) in [
                    ("aba", tab(metrics, window, pill)),
                    ("comandos", command(metrics, window, DRAWN_COMMAND)),
                ] {
                    assert!(
                        (center - window / 2.0).abs() < 0.01,
                        "{name} {:?} em {window}: centro {center}",
                        metrics.platform
                    );
                    assert!(room > 0.0, "{name} em {window} encosta no vizinho");
                    assert!(left_edge > super::ROOT_PAD, "{name} na margem em {window}");
                }
            }
        }
        assert!((tab(mac, 1024.0, pill).0 - 512.0).abs() < 0.01);
        assert!((command(mac, 1024.0, DRAWN_COMMAND).0 - 512.0).abs() < 0.01);
        assert!((tab(linux, 1024.0, pill).0 - 512.0).abs() < 0.01);

        // Contínuo e nunca para a direita do eixo: um pixel de janela move o
        // grupo no máximo um pixel, do piso da janela até a largura larga, sem
        // troca de regime em largura nenhuma.
        for metrics in [mac, win, linux] {
            for row in 0..2 {
                let at = |window: f32| {
                    let (center, left_edge, _, shift) = if row == 0 {
                        tab(metrics, window, pill)
                    } else {
                        command(metrics, window, DRAWN_COMMAND)
                    };
                    assert!(shift >= 0.0);
                    assert!(
                        center <= window / 2.0 + 0.01,
                        "{:?} {window}",
                        metrics.platform
                    );
                    assert!(left_edge >= super::ROOT_PAD);
                    shift
                };
                let mut previous = at(MIN_WINDOW_WIDTH - 1.0);
                for step in 0..900 {
                    let window = MIN_WINDOW_WIDTH + step as f32;
                    let shift = at(window);
                    assert!(
                        (shift - previous).abs() <= 1.0,
                        "{:?} fileira {row}: {window} move {} px",
                        metrics.platform,
                        (shift - previous).abs()
                    );
                    previous = shift;
                }
            }
        }
        // Sem folga nenhuma o vão é zero e o grupo encosta na margem.
        assert_eq!(tab(mac, 300.0, pill).3, 0.0);
        assert_eq!(command(mac, 300.0, DRAWN_COMMAND).3, 0.0);

        // O vão que o desenho usa vem do documento de verdade: os orçamentos
        // leem o guia-folio a 1024, os mesmos que `topbar` e `command_row`
        // chamam no frame. Com eles, a largura que o render mediu tem de cair
        // no eixo — reservar o trilho duas vezes empurra o centro 12 px.
        let fixture = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../public/samples/guia-folio.pdf");
        let viewport = crate::page::Viewport {
            width: 1024.0,
            height: 768.0,
        };
        let Some(ready) = crate::session::bench::layout_ready(&fixture, viewport) else {
            return;
        };
        let pill_budget = super::tab_pill_budget(&ready, mac);
        let command_budget = super::command_group_budget(&ready, settings_tokens(), mac);
        for window in [1024.0, 1600.0] {
            let (_, pill_left, pill_room, _) = tab(mac, window, pill_budget);
            let (_, command_left, command_room, _) = command(mac, window, command_budget);
            for (name, left, room, drawn) in [
                ("aba", pill_left, pill_room, drawn_pill()),
                ("comandos", command_left, command_room, DRAWN_COMMAND),
            ] {
                let center = left + drawn / 2.0;
                assert!(
                    (center - window / 2.0).abs() < AXIS_SLACK,
                    "{name} em {window}: o desenho cai em {center}, fora da folga de {AXIS_SLACK}"
                );
                assert!(room > 0.0, "{name} em {window} encosta no vizinho");
            }
        }
    }

    /// Com hits a busca alarga para a esquerda: contador e dois chevrons.
    /// O orçamento da faixa tinha um número fixo e deixava o strip cobrir a
    /// lupa, o foco e as primeiras letras da consulta. A largura derivada do
    /// desenho mantém o strip sempre antes do campo nas três plataformas, do
    /// piso da janela para cima, mesmo com 40 abas de título longo e a
    /// contagem no teto.
    #[test]
    fn the_strip_never_reaches_the_search_field_when_hits_widen_it() {
        use super::{
            bar_pad, bar_trail_width, centered_lead, doc_pill_budget, search_field_width,
            search_nav_width, single_doc_pill, strip_ends, strip_placement, TAB_CENTER_GAP,
        };
        use crate::kiri::{Metrics, Platform};
        use crate::session::Tabs;
        let t = settings_tokens();
        let fixture = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../public/samples/guia-folio.pdf");
        let viewport = crate::page::Viewport {
            width: 700.0,
            height: 768.0,
        };
        let Some(mut ready) = crate::session::bench::ready_with_text(
            &fixture,
            viewport,
            &"a ".repeat(crate::search::MAX_SEARCH_HITS + 1),
        ) else {
            return;
        };
        let linux = Metrics::for_platform(Platform::Linux);
        let empty = search_field_width(&ready, t, linux);
        ready.set_query("a".into());
        assert!(!ready.search.hits().is_empty());
        assert!(ready.search.truncated(), "a camada satura o teto de hits");
        let hits = search_field_width(&ready, t, linux);
        ready.search.step(1);
        let selected = search_field_width(&ready, t, linux);
        assert!(
            empty < hits && hits < selected,
            "campo vazio {empty}, com hits {hits}, com hit atual {selected}"
        );
        let nav = search_nav_width(Some("1 de 2000+…"), true, linux);
        let zero = search_nav_width(Some("0"), false, linux);
        assert_eq!(search_nav_width(None, true, linux), 0.0);
        assert!(
            nav > zero + 50.0,
            "chevrons e contador: {nav} contra {zero}"
        );

        let host = Metrics::current();
        let tabs = Tabs::single(ready.clone());
        let trail = strip_ends(&tabs, t).2;
        assert!(
            (trail - bar_trail_width(&ready, 0.0, t, host)).abs() < 0.01,
            "o strip não reserva o que a busca desenha"
        );
        assert!(
            trail > 300.0,
            "a consulta com hits tem de custar mais que o campo vazio: {trail}"
        );

        let widths = vec![236.0; 40];
        for platform in [Platform::MacOs, Platform::Windows, Platform::Linux] {
            let metrics = Metrics::for_platform(platform);
            let (bar_left, bar_right) = bar_pad(metrics);
            let frame = (super::ROOT_PAD + bar_left, super::ROOT_PAD + bar_right);
            let lead_w = 2.0 * metrics.button + 1.0 + 2.0 * 6.0;
            let trail_w = bar_trail_width(&ready, 0.0, t, metrics);
            for window in [MIN_WINDOW_WIDTH, 880.0, 1024.0, 1440.0] {
                let p = strip_placement(window, frame, lead_w, trail_w, &widths, TAB_CENTER_GAP);
                let left = frame.0 + lead_w + TAB_CENTER_GAP + p.shift;
                let right = left + p.outer;
                let search_left = window - frame.1 - trail_w;
                assert!(
                    right <= search_left - TAB_CENTER_GAP + 0.01,
                    "{platform:?} em {window}: strip termina em {right} e a busca começa em {search_left}"
                );
                assert!(
                    left >= frame.0 + lead_w + TAB_CENTER_GAP - 0.01,
                    "{platform:?} em {window}: strip sai pela esquerda em {left}"
                );
                assert!(p.inner >= 0.0);

                let long_name = "10-Termo de Referência para Aquisição de \
                    Equipamentos de Tecnologia da Informação e Comunicação (cópia 40).pdf";
                let available =
                    (window - frame.0 - frame.1 - lead_w - trail_w - 2.0 * TAB_CENTER_GAP).max(0.0);
                let full_label =
                    crate::ui::tab::fit_label(long_name, crate::ui::tab::Surface::Active);
                if window == MIN_WINDOW_WIDTH {
                    assert!(
                        doc_pill_budget(&ready, &full_label) > available,
                        "{platform:?} em {window}: o caso precisa apertar a pílula"
                    );
                }
                let (_, pill) = single_doc_pill(&ready, long_name, available);
                assert!(
                    pill <= available + 0.01,
                    "{platform:?} em {window}: pílula {pill} > vão {available}"
                );
                let shift = centered_lead(
                    window,
                    frame,
                    lead_w + TAB_CENTER_GAP,
                    pill,
                    trail_w,
                    TAB_CENTER_GAP,
                );
                let pill_left = frame.0 + lead_w + TAB_CENTER_GAP + shift;
                let pill_right = pill_left + pill;
                assert!(
                    pill_right <= search_left - TAB_CENTER_GAP + 0.01,
                    "{platform:?} em {window}: pílula termina em {pill_right}, busca em {search_left}"
                );
            }
        }
    }

    /// A pílula cobra o que a linha desenha: com marcas sujas a linha ganha o
    /// dot e mais um vão entre os itens, então o grupo cresce 10 e o vão inicial
    /// recua 5 — o centro desenhado não sai do eixo. Se o orçamento esquecer o
    /// `DOC_ROW_GAP`, ele recua 3 e a pílula cai 2 px à direita do eixo.
    #[test]
    fn the_pill_budget_charges_the_dot_and_the_gap_it_draws() {
        use crate::kiri::{Metrics, Platform};
        let mac = Metrics::for_platform(Platform::MacOs);
        let fixture = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../public/samples/guia-folio.pdf");
        let viewport = crate::page::Viewport {
            width: 1024.0,
            height: 768.0,
        };
        let Some(clean) = crate::session::bench::layout_ready(&fixture, viewport) else {
            return;
        };
        let mut dirty = clean.clone();
        dirty.annotations.push(crate::session::Annotation {
            id: 1,
            page: crate::page::PageNo::first(),
            range: crate::session::TextRange { start: 0, end: 4 },
            quads: vec![crate::page::Quad::from_rect(10.0, 20.0, 110.0, 32.5)],
            kind: crate::session::AnnotKind::Highlight,
            color: crate::session::AnnotColor::Yellow,
            text: String::new(),
            marker: None,
        });
        assert!(dirty.marks_dirty(), "a marcação deixa a pílula suja");

        // Onde o centro da pílula desenhada cai com o vão que o orçamento pede.
        let measured = drawn_pill();
        let center = |group: f32, drawn: f32| {
            let (left, right) = super::bar_pad(mac);
            let frame = (super::ROOT_PAD + left, super::ROOT_PAD + right);
            let before = 2.0 * mac.button + 1.0 + 2.0 * 6.0 + super::TAB_CENTER_GAP;
            let shift =
                super::centered_lead(1024.0, frame, before, group, 247.0, super::TAB_CENTER_GAP);
            frame.0 + before + shift + drawn / 2.0
        };
        let clean_center = center(super::tab_pill_budget(&clean, mac), measured);
        // Com o dot, a linha desenha o dot e um vão a mais entre os itens.
        let grown = measured + super::TAB_DOT + super::DOC_ROW_GAP;
        let dirty_center = center(super::tab_pill_budget(&dirty, mac), grown);
        assert!(
            (dirty_center - clean_center).abs() < 0.01,
            "o dot e o vão moveram a pílula {:.2} px fora do eixo",
            dirty_center - clean_center
        );
        assert!(
            (clean_center - 512.0).abs() < 1.5,
            "a pílula desenhada cai em {clean_center}"
        );
    }

    /// A janela tem piso e a faixa de comandos escoa antes de cortar a ponta
    /// direita (imprimir, páginas, escudo). A largura é em pontos lógicos, a
    /// mesma nas três plataformas: quem muda com o sistema é a altura.
    #[test]
    fn the_window_floor_folds_annotation_before_the_row_can_clip() {
        assert_eq!(MIN_WINDOW_WIDTH, 700.0);
        assert!(
            !annot_row_visible(MIN_WINDOW_WIDTH),
            "no piso o segmento de anotar já saiu"
        );
        assert!(!annot_row_visible(ANNOT_ROW_MIN_WIDTH - 1.0));
        assert!(annot_row_visible(ANNOT_ROW_MIN_WIDTH));
        assert!(annot_row_visible(ANNOT_ROW_MIN_WIDTH + 1.0));
    }

    /// A coluna de leitura encolhe com a janela e para no piso: sem isso ela
    /// esticava até a borda e a linha ficava larga demais para ler.
    #[test]
    fn settings_column_stops_at_the_ceiling() {
        let w = |width: f32| {
            settings_column_width(Some(Viewport {
                width,
                height: 768.0,
            }))
        };
        assert_eq!(w(1008.0), SETTINGS_CONTENT_W);
        assert_eq!(w(700.0), 388.0);
        assert_eq!(w(400.0), SETTINGS_CONTENT_MIN_W);
        assert_eq!(settings_column_width(None), SETTINGS_CONTENT_W);
    }

    /// O seletor de resultados alcança toda linha: a âncora sai do mesmo modelo
    /// que desenha a seção e cresce linha a linha, sem pular o fio.
    #[test]
    fn settings_row_anchor_points_at_every_row() {
        let t = settings_tokens();
        let settings = SettingsPanel::default();
        let mode = Some(ViewMode::Continuous);
        let groups = settings_groups(&settings, mode, t);
        let order: Vec<SettingsSection> = groups.iter().map(|group| group.section).collect();
        assert_eq!(order, SettingsSection::all());
        let updates = groups
            .iter()
            .find(|group| group.section == SettingsSection::Updates)
            .expect("grupo Atualizações");
        let mut expected =
            SETTINGS_MAIN_TOP + SETTINGS_TOPBAR_H + SETTINGS_TOPBAR_GAP + SETTINGS_SEC_H;
        for (i, row) in updates.rows.iter().enumerate() {
            assert_eq!(
                settings_row_anchor(&settings, mode, t, SettingsSection::Updates, i),
                expected
            );
            expected += row.height() + 1.0;
        }
        assert!(groups.len() >= 5, "{}", groups.len());
    }

    /// A busca casa no rótulo e na dica, sem diferenciar maiúsculas; termo sem
    /// casamento não encontra linha nenhuma (o estado vazio da vista).
    #[test]
    fn settings_search_matches_label_and_hint() {
        let t = settings_tokens();
        let settings = SettingsPanel::default();
        let groups = settings_groups(&settings, Some(ViewMode::Continuous), t);
        let rows: Vec<_> = groups.iter().flat_map(|group| &group.rows).collect();
        let hits = |query: &str| {
            rows.iter()
                .filter(|row| row.matches(query))
                .map(|row| row.label.as_str())
                .collect::<Vec<_>>()
        };
        assert_eq!(hits("rolagem"), vec!["Rolagem contínua"]);
        // Dica: "Páginas emendadas, uma após a outra."
        assert_eq!(hits("emendadas"), vec!["Rolagem contínua"]);
        assert!(hits("nao existe").is_empty());
    }

    #[test]
    fn settings_updates_channel_selector_reports_channel_in_both_languages() {
        for (lang, label, hint, wait_hint, stable_label) in [
            (
                Lang::Pt,
                "Canal",
                "Estável: releases; trocar instala.",
                "Aguarde a instalação terminar.",
                "Estável",
            ),
            (
                Lang::En,
                "Channel",
                "Stable: releases; switching installs.",
                "Wait for the install to finish.",
                "Stable",
            ),
        ] {
            for channel in [Channel::Stable, Channel::Nightly] {
                let t = Tokens::for_theme(Theme::Dark, lang);
                let settings = SettingsPanel {
                    channel,
                    ..SettingsPanel::default()
                };
                let groups = settings_groups(&settings, Some(ViewMode::Continuous), t);
                let updates = groups
                    .iter()
                    .find(|group| group.section == SettingsSection::Updates)
                    .expect("grupo Atualização");
                let row = updates
                    .rows
                    .iter()
                    .find(|row| row.label == label)
                    .expect("linha Canal");
                assert_eq!(row.hint, Some(hint));
                assert_eq!(row.height(), SETTINGS_ROW_HINT_H);
                let Some(SettingsControl::Segments(options)) = &row.control else {
                    panic!("Canal deve ser segmentado");
                };
                assert_eq!(options.len(), 2);
                assert_eq!(options[0].0, stable_label);
                assert_eq!(options[1].0, "Nightly");
                assert_eq!(options[0].1, channel == Channel::Stable);
                assert_eq!(options[1].1, channel == Channel::Nightly);
                assert!(matches!(options[0].2, Message::SetChannel(Channel::Stable)));
                assert!(matches!(
                    options[1].2,
                    Message::SetChannel(Channel::Nightly)
                ));
            }

            // Instalação em curso ou reinício pendente: o segmentado é desenhado
            // igual e o clique é ignorado, então a dica é quem avisa.
            for update in [
                UpdateState::Installing("v1.2.3".into()),
                UpdateState::Installed("v1.2.3".into()),
            ] {
                let t = Tokens::for_theme(Theme::Dark, lang);
                let settings = SettingsPanel {
                    update,
                    ..SettingsPanel::default()
                };
                let groups = settings_groups(&settings, Some(ViewMode::Continuous), t);
                let row = groups
                    .iter()
                    .flat_map(|group| &group.rows)
                    .find(|row| row.label == label)
                    .expect("linha Canal");
                assert_eq!(row.hint, Some(wait_hint));
            }
        }
    }

    /// O orçamento da barra e o desenho da pílula saem do mesmo lugar: o que
    /// `topbar` reserva é a largura que `ui::badge::width` mede, não uma conta
    /// paralela que envelhece sozinha.
    #[test]
    fn the_bar_reserves_the_width_the_badge_draws() {
        let t = settings_tokens();
        let tag = "v0.9.2-nightly.20261217.43";
        let available = UpdateState::Available(tag.into());
        let reserved = update_badge_width(t, &available);
        assert!(reserved > 0.0);
        assert!(
            (reserved - crate::ui::badge::width("Nova versão", Some(tag))).abs() < 0.01,
            "{reserved}"
        );
        let installed = UpdateState::Installed("v1.2.3".into());
        assert!(
            (update_badge_width(t, &installed)
                - crate::ui::badge::width("Reiniciar para atualizar", None))
            .abs()
                < 0.01
        );
        assert_eq!(update_badge_width(t, &UpdateState::Current), 0.0);
    }

    #[test]
    fn the_nightly_badge_keeps_the_document_pill_on_axis_and_clear_of_search() {
        use crate::kiri::{Metrics, Platform};
        let t = settings_tokens();
        let tag = "v0.9.2-nightly.20261224.187";
        let reserved = update_badge_width(t, &UpdateState::Available(tag.into()));
        assert!(
            (150.0..=167.0).contains(&reserved),
            "a nightly longa cabe no orçamento de 700 px no macOS: {reserved}"
        );
        let pill = drawn_pill();
        let field = crate::ui::field::spec();
        let search_w = field.frame_padding.left
            + field.frame_padding.right
            + field.icon
            + 2.0 * field.gap
            + super::SEARCH_INPUT_W;
        assert_eq!(
            search_w, 194.0,
            "moldura 20 + ícone 16 + vãos 8 + input 150"
        );
        for metrics in [
            Metrics::for_platform(Platform::MacOs),
            Metrics::for_platform(Platform::Windows),
            Metrics::for_platform(Platform::Linux),
        ] {
            let (left, right) = super::bar_pad(metrics);
            let frame = (super::ROOT_PAD + left, super::ROOT_PAD + right);
            let lead = 2.0 * metrics.button + 1.0 + 2.0 * 6.0;
            let before = lead + super::TAB_CENTER_GAP;
            let trail = search_w + 1.0 + metrics.button + reserved + 2.0 * 6.0 + 4.0;
            for window in [1024.0, 1600.0] {
                let shift =
                    super::centered_lead(window, frame, before, pill, trail, super::TAB_CENTER_GAP);
                let center = frame.0 + before + shift + pill / 2.0;
                assert!(
                    (center - window / 2.0).abs() < 0.01,
                    "{:?} em {window}: centro {center}",
                    metrics.platform
                );
            }
            let shift = super::centered_lead(
                MIN_WINDOW_WIDTH,
                frame,
                before,
                pill,
                trail,
                super::TAB_CENTER_GAP,
            );
            let pill_right = frame.0 + before + shift + pill;
            let trail_left = MIN_WINDOW_WIDTH - frame.1 - trail;
            assert!(
                pill_right + super::TAB_CENTER_GAP <= trail_left + 0.01,
                "{:?} em 700: pílula até {pill_right}, busca em {trail_left}",
                metrics.platform
            );
        }
    }

    #[test]
    fn update_badge_follows_the_channel_check_result() {
        let t = settings_tokens();
        assert!(update_badge(
            t,
            &UpdateState::Available("v0.9.2-nightly.20261214.1".into())
        )
        .is_some());
        assert!(update_badge(t, &UpdateState::Current).is_none());
        assert!(update_badge(t, &UpdateState::Checking).is_none());
    }

    /// Trocar de canal para uma estável mais antiga anuncia o destino, não uma
    /// versão nova: o mesmo rótulo vale na barra e na linha de Atualização.
    #[test]
    fn update_offer_says_where_a_step_back_goes() {
        let t = settings_tokens();
        let back_state = UpdateState::Available("v0.1.0".into());
        let (rail_pt, rail_tag, _) = update_badge_parts(t, &back_state).unwrap();
        assert_eq!((rail_pt, rail_tag), ("Voltar para", Some("v0.1.0")));
        let ahead_state = UpdateState::Available("v99.0.0".into());
        let (ahead, ahead_tag, _) = update_badge_parts(t, &ahead_state).unwrap();
        assert_eq!((ahead, ahead_tag), ("Nova versão", Some("v99.0.0")));
        let en = Tokens::for_theme(Theme::Dark, Lang::En);
        let (back, back_tag, _) = update_badge_parts(en, &back_state).unwrap();
        assert_eq!((back, back_tag), ("Switch to", Some("v0.1.0")));
        let settings = SettingsPanel {
            update: UpdateState::Available("v0.1.0".into()),
            ..SettingsPanel::default()
        };
        let groups = settings_groups(&settings, Some(ViewMode::Continuous), t);
        let row = groups
            .iter()
            .flat_map(|group| &group.rows)
            .find(|row| row.label == "Voltar para: v0.1.0")
            .expect("linha de Atualização com o destino");
        assert!(row.press.is_none(), "instalar é o botão abaixo");
        // O botão abaixo diz a mesma coisa que a linha: instala o destino em
        // vez de prometer uma atualização para a frente.
        let button = groups
            .iter()
            .filter(|group| group.section == SettingsSection::Updates)
            .flat_map(|group| &group.rows)
            .find_map(|row| {
                row.press
                    .as_ref()
                    .map(|press| (row.label.clone(), press.clone()))
            })
            .expect("botão da oferta");
        if cfg!(any(target_os = "macos", target_os = "windows")) {
            assert_eq!(button.0, "Instalar v0.1.0");
            assert!(matches!(button.1, Message::InstallUpdate(ref tag) if tag == "v0.1.0"));
        } else {
            assert_eq!(button.0, "Baixar na página da release");
        }
        let forward = SettingsPanel {
            update: UpdateState::Available("v99.0.0".into()),
            ..SettingsPanel::default()
        };
        let groups = settings_groups(&forward, Some(ViewMode::Continuous), t);
        let button = groups
            .iter()
            .filter(|group| group.section == SettingsSection::Updates)
            .flat_map(|group| &group.rows)
            .find_map(|row| {
                row.press
                    .as_ref()
                    .map(|press| (row.label.clone(), press.clone()))
            })
            .expect("botão da oferta");
        if cfg!(any(target_os = "macos", target_os = "windows")) {
            assert_eq!(
                button.0, "Atualizar agora",
                "para a frente continua atualização"
            );
        }
    }

    /// Checagem que falhou não deixa o painel mudo: a linha diz isso e a
    /// seguinte repete a checagem sem fechar e reabrir Configurações.
    #[test]
    fn failed_check_says_so_and_offers_a_retry() {
        for (lang, status, retry) in [
            (
                Lang::Pt,
                "Não foi possível verificar a atualização.",
                "Tentar de novo",
            ),
            (Lang::En, "Could not check for updates.", "Try again"),
        ] {
            let t = Tokens::for_theme(Theme::Dark, lang);
            let settings = SettingsPanel {
                update: UpdateState::Failed,
                ..SettingsPanel::default()
            };
            let groups = settings_groups(&settings, Some(ViewMode::Continuous), t);
            let updates = groups
                .iter()
                .find(|group| group.section == SettingsSection::Updates)
                .expect("grupo Atualização");
            let labels: Vec<&str> = updates.rows.iter().map(|row| row.label.as_str()).collect();
            assert!(labels.contains(&status), "{lang:?}: {labels:?}");
            let retry_row = updates
                .rows
                .iter()
                .find(|row| row.label == retry)
                .expect("linha de nova tentativa");
            assert!(
                matches!(retry_row.press, Some(Message::CheckUpdate)),
                "{lang:?}: a linha repete a checagem"
            );
        }
    }

    /// A dica do Canal cabe numa linha na coluna da janela mínima: a linha
    /// tem altura fixa (49), então quebrar em duas estouraria o poço.
    #[test]
    fn channel_hint_fits_the_minimum_window_column() {
        let column = settings_column_width(Some(Viewport {
            width: MIN_WINDOW_WIDTH,
            height: 768.0,
        }));
        let body_size = crate::kiri::text_style(crate::kiri::TextKind::Body, false).size;
        let callout_size = crate::kiri::text_style(crate::kiri::TextKind::Callout, false).size;
        for lang in [Lang::Pt, Lang::En] {
            let t = Tokens::for_theme(Theme::Dark, lang);
            let stable = lang.pick("Estável", "Stable");
            let control_w = crate::fit::width_px(stable, body_size)
                + crate::fit::width_px("Nightly", body_size)
                + 2.0 * 10.0 * 2.0
                + 2.0 * SETTINGS_SEG_TRACK_PAD;
            let text_w = column - 2.0 * SETTINGS_ROW_PAD - control_w - SETTINGS_ROW_CONTROL_GAP;
            // As duas dicas: a normal e a de espera, que aparece durante a
            // instalação ou com o reinício pendente.
            for update in [
                UpdateState::Current,
                UpdateState::Installing("v1.2.3".into()),
            ] {
                let settings = SettingsPanel {
                    update,
                    ..SettingsPanel::default()
                };
                let groups = settings_groups(&settings, Some(ViewMode::Continuous), t);
                let row = groups
                    .iter()
                    .flat_map(|group| &group.rows)
                    .find(|row| row.label == lang.pick("Canal", "Channel"))
                    .expect("linha Canal");
                let hint = row.hint.expect("dica");
                let hint_w = crate::fit::width_px(hint, callout_size);
                assert!(
                    hint_w <= text_w,
                    "{lang:?}: dica \"{hint}\" {hint_w:.1}px > texto {text_w:.1}px (coluna {column}px)"
                );
            }
        }
    }

    /// A altura declarada de cada linha é a que a coluna desenha: com dica 49,
    /// com interruptor 38, com segmentado 44, sem controle 32 e com par de
    /// botões 84.
    /// A pergunta de passo atrás tem a forma do "Esquecer diários": texto que
    /// diz o destino e a versão que será substituída, Cancelar / Instalar
    /// <tag>, e nenhuma linha de oferta duplicada por cima.
    #[test]
    fn step_back_ask_renders_cancel_and_install_and_hides_the_offer() {
        let installed = env!("CARGO_PKG_VERSION");
        for (lang, cancel, install, switch_copy, offer_copy) in [
            (
                Lang::Pt,
                "Cancelar",
                "Instalar v0.1.0",
                "Trocar para Estável e instalar v0.1.0?",
                "Voltar para",
            ),
            (
                Lang::En,
                "Cancel",
                "Install v0.1.0",
                "Switch to Stable and install v0.1.0?",
                "Switch to v0.1.0",
            ),
        ] {
            let t = Tokens::for_theme(Theme::Dark, lang);
            let settings = SettingsPanel {
                channel: Channel::Stable,
                update: UpdateState::Idle,
                downgrade_ask: Some(StepBackAsk {
                    tag: "v0.1.0".into(),
                    revert_to: Some(Channel::Nightly),
                }),
                ..SettingsPanel::default()
            };
            let rows = settings_groups(&settings, Some(ViewMode::Continuous), t)
                .into_iter()
                .flat_map(|group| group.rows)
                .collect::<Vec<_>>();
            let row = rows
                .iter()
                .find(|row| matches!(row.control, Some(SettingsControl::Buttons(_))))
                .expect("linha de confirmação");
            assert!(
                row.label.starts_with(switch_copy),
                "a pergunta diz a troca e o destino: {:?}",
                row.label
            );
            assert!(
                row.label.contains(installed),
                "a versão instalada que será substituída aparece: {:?}",
                row.label
            );
            let Some(SettingsControl::Buttons(buttons)) = &row.control else {
                unreachable!()
            };
            assert_eq!(buttons[0].0, cancel);
            assert!(matches!(buttons[0].1, Message::CancelDowngrade));
            assert!(!buttons[0].2, "cancelar não é o primário");
            assert_eq!(buttons[1].0, install);
            assert!(matches!(buttons[1].1, Message::ConfirmDowngrade));
            assert!(buttons[1].2, "instalar é o primário");
            assert!(
                !rows.iter().any(|row| row.label.starts_with(offer_copy)),
                "a oferta não se repete acima da pergunta: {:?}",
                rows.iter()
                    .map(|row| row.label.as_str())
                    .collect::<Vec<_>>()
            );
        }

        // Pergunta vinda da oferta: o canal não muda, e o texto não promete
        // uma troca que não acontece.
        let t = settings_tokens();
        let settings = SettingsPanel {
            update: UpdateState::Available("v0.1.0".into()),
            downgrade_ask: Some(StepBackAsk {
                tag: "v0.1.0".into(),
                revert_to: None,
            }),
            ..SettingsPanel::default()
        };
        let rows = settings_groups(&settings, Some(ViewMode::Continuous), t)
            .into_iter()
            .flat_map(|group| group.rows)
            .collect::<Vec<_>>();
        let ask = rows
            .iter()
            .find(|row| matches!(row.control, Some(SettingsControl::Buttons(_))))
            .expect("linha de confirmação");
        assert!(ask.label.starts_with("Instalar v0.1.0?"), "{:?}", ask.label);
        assert!(
            !ask.label.contains("Trocar para"),
            "sem troca de canal não há troca no texto: {:?}",
            ask.label
        );
        assert!(
            rows.iter().all(|row| !row.label.starts_with("Voltar para")),
            "a oferta some enquanto a pergunta está aberta"
        );

        // Com a pergunta aberta, "Você está atualizado" não aparece ao lado
        // dela: a linha afirmaria que não há nada a fazer.
        let current = SettingsPanel {
            update: UpdateState::Current,
            downgrade_ask: Some(StepBackAsk {
                tag: "v0.1.0".into(),
                revert_to: None,
            }),
            ..SettingsPanel::default()
        };
        let rows = settings_groups(&current, Some(ViewMode::Continuous), t)
            .into_iter()
            .flat_map(|group| group.rows)
            .collect::<Vec<_>>();
        assert!(
            rows.iter()
                .all(|row| !row.label.starts_with("Você está atualizado")),
            "sem status contraditório ao lado da pergunta: {:?}",
            rows.iter()
                .map(|row| row.label.as_str())
                .collect::<Vec<_>>()
        );

        // O canal do texto vem do painel, não do estado da pergunta: trocar
        // para Nightly não fala em Estável em nenhum dos idiomas.
        for (lang, copy) in [
            (
                Lang::Pt,
                "Trocar para Nightly e instalar v0.9.1-nightly.20261213.2?",
            ),
            (
                Lang::En,
                "Switch to Nightly and install v0.9.1-nightly.20261213.2?",
            ),
        ] {
            let t = Tokens::for_theme(Theme::Dark, lang);
            let settings = SettingsPanel {
                channel: Channel::Nightly,
                update: UpdateState::Idle,
                downgrade_ask: Some(StepBackAsk {
                    tag: "v0.9.1-nightly.20261213.2".into(),
                    revert_to: Some(Channel::Stable),
                }),
                ..SettingsPanel::default()
            };
            let ask = settings_groups(&settings, Some(ViewMode::Continuous), t)
                .into_iter()
                .flat_map(|group| group.rows)
                .find(|row| matches!(row.control, Some(SettingsControl::Buttons(_))))
                .expect("linha de confirmação");
            assert!(ask.label.starts_with(copy), "{:?}", ask.label);
        }
    }

    /// Num canal nightly a checagem oferece a próxima nightly — o rótulo é o de
    /// versão nova, nunca o "Voltar para" de um passo atrás.
    #[test]
    fn a_nightly_channel_offers_the_next_nightly_not_a_step_back() {
        let t = settings_tokens();
        let tag = "v0.9.9-nightly.20261214.1";
        let offer = UpdateState::Available(tag.into());
        let (label, shown, _) = update_badge_parts(t, &offer).unwrap();
        assert_eq!(
            (label, shown),
            ("Nova versão", Some(tag)),
            "a tag inteira vai junto"
        );
        assert!(!offer_is_step_back(tag));
        let settings = SettingsPanel {
            channel: Channel::Nightly,
            update: UpdateState::Available(tag.into()),
            ..SettingsPanel::default()
        };
        let rows = settings_groups(&settings, Some(ViewMode::Continuous), t);
        assert!(
            rows.iter()
                .flat_map(|group| &group.rows)
                .all(|row| !row.label.starts_with("Voltar para")),
            "canal nightly não anuncia volta para uma estável"
        );
    }

    #[test]
    fn settings_rows_keep_their_heights() {
        let t = settings_tokens();
        let settings = SettingsPanel::default();
        let groups = settings_groups(&settings, Some(ViewMode::Continuous), t);
        let rows: Vec<_> = groups.iter().flat_map(|group| &group.rows).collect();
        let height = |label: &str| {
            rows.iter()
                .find(|row| row.label == label)
                .map(|row| row.height())
                .unwrap()
        };
        assert_eq!(height("Rolagem contínua"), SETTINGS_ROW_HINT_H);
        assert_eq!(height("Definir como leitor padrão…"), SETTINGS_ROW_H);
        assert_eq!(height("Tema"), SETTINGS_ROW_THEME_H);
        assert_eq!(height("Interface"), SETTINGS_ROW_TALL_H);

        let asking = SettingsPanel {
            forget_ask: true,
            ..SettingsPanel::default()
        };
        let confirm = settings_groups(&asking, Some(ViewMode::Continuous), t)
            .iter()
            .flat_map(|group| &group.rows)
            .find(|row| matches!(row.control, Some(SettingsControl::Buttons(_))))
            .map(SettingsRowSpec::height)
            .expect("linha de confirmação");
        assert_eq!(confirm, SETTINGS_ROW_CONFIRM_H);
        assert_eq!(confirm, 100.0, "duas linhas de rótulo e os botões embaixo");
    }

    /// A linha Tema vira três cartões: a seleção é a preferência e o cartão
    /// Sistema carrega o tema resolvido pelo SO, mesmo com a preferência fixa.
    #[test]
    fn theme_row_previews_three_cards_with_resolved_system() {
        let t = settings_tokens();
        for (pref, os_dark, expected_system) in [
            (ThemePref::Light, Some(true), Theme::Dark),
            (ThemePref::Light, Some(false), Theme::Light),
            (ThemePref::Dark, Some(false), Theme::Light),
            (ThemePref::System, Some(false), Theme::Light),
            (ThemePref::System, Some(true), Theme::Dark),
            (ThemePref::System, None, Theme::Dark),
        ] {
            let settings = SettingsPanel {
                theme_pref: pref,
                os_dark,
                ..SettingsPanel::default()
            };
            let groups = settings_groups(&settings, Some(ViewMode::Continuous), t);
            let row = groups
                .iter()
                .find(|group| group.section == SettingsSection::Appearance)
                .expect("grupo Aparência")
                .rows
                .iter()
                .find(|row| row.label == "Tema")
                .expect("linha Tema");
            assert_eq!(row.height(), SETTINGS_ROW_THEME_H);
            let Some(SettingsControl::Theme {
                selected,
                system_theme,
            }) = &row.control
            else {
                panic!("Tema deve ser o seletor de cartões");
            };
            assert_eq!(*selected, pref);
            assert_eq!(*system_theme, expected_system);
        }
    }

    /// O painel de impressão nunca cresce além da janela: o rodapé e o banner
    /// de erro ficam dentro da tela em qualquer tamanho razoável.
    #[test]
    fn print_layout_fits_the_window() {
        let a4 = 0.707;
        let wide = print_layout(
            Viewport {
                width: 1440.0,
                height: 900.0,
            },
            a4,
            0.0,
        );
        assert_eq!(wide.card_w, PRINT_CARD_W);
        assert!(wide.preview);
        assert!(wide.page_w >= 280.0, "prévia grande: {wide:?}");
        assert!((wide.page_w / wide.page_h - a4).abs() < 0.01);

        for (width, height) in [
            (1440.0, 900.0),
            (1040.0, 800.0),
            (900.0, 620.0),
            (760.0, 560.0),
        ] {
            let layout = print_layout(Viewport { width, height }, a4, 0.0);
            assert!(
                layout.card_w <= width - 2.0 * PRINT_MARGIN,
                "{width}x{height}: cartão {layout:?}"
            );
            // O corpo é o que sobra da janela descontado o chrome do cartão.
            assert!(
                PRINT_CHROME_H + layout.body_h <= height - 2.0 * PRINT_MARGIN + 0.01,
                "{width}x{height}: corpo {layout:?}"
            );
            // A prévia cabe no corpo, com o pager.
            if layout.preview {
                assert!(layout.page_h + PRINT_PAGER_H <= layout.body_h + 0.01);
                let inner = layout.card_w - 2.0 * PRINT_CARD_PAD;
                let preview_w = layout.page_w + 2.0 * PRINT_PREVIEW_INSET;
                assert!(preview_w + PRINT_GAP + PRINT_CONTROLS_MIN_W <= inner + 0.01);
            }
        }

        // Janela estreita: a prévia cede espaço antes do formulário.
        let narrow = print_layout(
            Viewport {
                width: 620.0,
                height: 600.0,
            },
            a4,
            0.0,
        );
        assert!(narrow.card_w >= PRINT_CARD_MIN_W);
        assert!(narrow.preview, "prévia sobrevive a 620: {narrow:?}");
        assert!(narrow.page_w < wide.page_w);

        // Janela baixa: os controles rolam dentro do corpo orçado.
        let short = print_layout(
            Viewport {
                width: 1024.0,
                height: 500.0,
            },
            a4,
            0.0,
        );
        assert!(short.body_h < PRINT_CONTROLS_H, "{short:?}");
        assert!(PRINT_CHROME_H + short.body_h <= 500.0 - 2.0 * PRINT_MARGIN + 0.01);
    }

    /// Banner de erro e linha do caminho cabem no cartão até em janela baixa:
    /// os dois aparecem juntos quando o envio falha depois de «Abrir PDF».
    #[test]
    fn print_layout_saves_room_for_banner_and_path() {
        let a4 = 0.707;
        let extra = PRINT_BANNER_H + PRINT_TEMP_ROW_H;
        for (width, height) in [(1024.0, 500.0), (900.0, 560.0), (780.0, 620.0)] {
            let plain = print_layout(Viewport { width, height }, a4, 0.0);
            let busy = print_layout(Viewport { width, height }, a4, extra);
            assert!(
                busy.body_h <= plain.body_h,
                "{width}x{height}: {busy:?} vs {plain:?}"
            );
            assert!(
                PRINT_CHROME_H + extra + busy.body_h <= height - 2.0 * PRINT_MARGIN + 0.01,
                "{width}x{height}: {busy:?}"
            );
        }
    }

    /// Janela alta não estica o cartão: o corpo para na coluna mais alta.
    #[test]
    fn print_layout_stops_growing_past_the_content() {
        let a4 = 0.707;
        let tall = print_layout(
            Viewport {
                width: 1440.0,
                height: 1400.0,
            },
            a4,
            0.0,
        );
        let normal = print_layout(
            Viewport {
                width: 1440.0,
                height: 900.0,
            },
            a4,
            0.0,
        );
        assert_eq!(tall.body_h, normal.body_h, "{tall:?} vs {normal:?}");
        assert!(tall.page_h <= PRINT_PAGE_MAX_H + 0.01, "{tall:?}");
        // O corpo é a prévia com o pager, que aqui é a coluna mais alta.
        assert_eq!(
            tall.body_h,
            (tall.page_h + PRINT_PAGER_H).max(PRINT_CONTROLS_H)
        );
        assert!(PRINT_CHROME_H + tall.body_h <= 1400.0 - 2.0 * PRINT_MARGIN);
    }

    /// O piso útil da prévia é o breakpoint: acima dele a folha fica e nunca
    /// desce do mínimo; abaixo, a coluna sai e a largura vai para o formulário.
    #[test]
    fn print_layout_drops_the_preview_below_the_useful_floor() {
        let a4 = 0.707;
        for (width, height) in [(1040.0, 807.0), (900.0, 620.0), (780.0, 600.0)] {
            let layout = print_layout(Viewport { width, height }, a4, 0.0);
            assert!(layout.preview, "{width}x{height}: {layout:?}");
            assert!(
                layout.page_w >= PRINT_PREVIEW_MIN_W,
                "{width}x{height}: {layout:?}"
            );
        }
        for (width, height) in [(1024.0, 500.0), (1040.0, 540.0)] {
            let layout = print_layout(Viewport { width, height }, a4, 0.0);
            assert!(!layout.preview, "{width}x{height}: {layout:?}");
            assert_eq!(layout.page_w, 0.0, "{width}x{height}: {layout:?}");
            assert!(
                layout.body_h < PRINT_CONTROLS_H,
                "{width}x{height}: {layout:?}"
            );
        }
    }

    /// O swatch herdado se distingue do escolhido **pelo desenho**, e o teste
    /// O swatch herdado se distingue do escolhido **pelo desenho**, e o teste
    /// pergunta ao próprio canvas o que ele vai pintar (`strokes()`), não a um
    /// campo paralelo. Tirar o tracejado ou a diagonal do desenho deixa o
    /// teste vermelho — são duas mutações independentes. Sem matiz: anel de
    /// 2 px contra fio de 1 px é peso; tracejado e diagonal são forma.
    #[test]
    fn the_inherited_swatch_is_told_apart_by_shape_not_hue() {
        let black = iced::Color::BLACK;
        let drawn = |layers: u8| {
            SwatchInherit {
                color: black,
                side: ANNOT_CHIP,
                layers,
            }
            .strokes()
            .len()
        };

        // O spec do herdado é o que chega ao canvas, e o canvas desenha duas
        // camadas: o contorno tracejado e a diagonal.
        let inherit = swatch_spec(None, true);
        assert_eq!(
            inherit.layers,
            INHERIT_OUTLINE | INHERIT_DIAGONAL,
            "herdado pede as duas camadas"
        );
        assert_eq!(drawn(inherit.layers), 2, "canvas desenha as duas camadas");
        // Cada camada isolada continua saindo sozinha: o teste cobra as duas
        // separadamente, não só o par.
        assert_eq!(drawn(INHERIT_OUTLINE), 1, "só o tracejado");
        assert_eq!(drawn(INHERIT_DIAGONAL), 1, "só a diagonal");
        assert_eq!(inherit.border, 2.0, "escolhido acende o anel");

        let chosen = swatch_spec(Some(iced::Color::WHITE), true);
        assert_eq!(chosen.layers, 0, "colorido não desenha camada nenhuma");
        assert_eq!(drawn(chosen.layers), 0);
        assert_eq!(chosen.border, 2.0);

        let plain = swatch_spec(Some(iced::Color::WHITE), false);
        assert_eq!(plain.layers, 0);
        assert_eq!(plain.border, 1.0, "vizinho fica no fio de 1 px");

        // O alvo fecha o piso de conforto de 24 px de lado, e o chip cabe nele.
        assert!(annot_swatch_target() >= 24.0);
        assert_eq!(annot_swatch_target(), ANNOT_CHIP + 2.0 * ANNOT_CHIP_PAD);
        assert!(inherit.chip + 2.0 * ANNOT_CHIP_PAD <= annot_swatch_target());
    }

    #[test]
    fn sending_dots_light_one_at_a_time() {
        // Cada ponto acende no seu tique do ciclo: fase 6, 10 e 2 em ordem.
        assert!(dot_alpha(0, 0) < 0.01);
        assert!((dot_alpha(6, 0) - 1.0).abs() < 0.01);
        assert!((dot_alpha(10, 1) - 1.0).abs() < 0.01);
        assert!((dot_alpha(2, 2) - 1.0).abs() < 0.01);
        // No pico de um, os vizinhos estão apagados: um por vez, não três.
        assert!(dot_alpha(6, 1) < 0.5);
        assert!(dot_alpha(6, 2) < 0.5);
        // O ciclo fecha: a fase seguinte ao último tique é o início.
        assert!((dot_alpha(SENDING_DOT_CYCLE, 0) - dot_alpha(0, 0)).abs() < 0.01);
    }

    #[test]
    fn eased_sweep_stays_inside_the_print_track() {
        let track = PRINT_CARD_W - 2.0 * PRINT_CARD_PAD;
        assert_eq!(sweep_x_eased(0, track), 0.0);
        let last = sweep_x_eased(LOADING_STEPS - 1, track);
        assert!((last - (track - LOADING_SEG_W)).abs() < 0.01);
        // Ease-in-out: o primeiro passo anda menos que um passo do meio.
        let first = sweep_x_eased(1, track);
        let mid = sweep_x_eased(7, track) - sweep_x_eased(6, track);
        assert!(first < mid, "ease should start slow");
        for phase in 0..LOADING_STEPS {
            assert!(sweep_x_eased(phase, track) <= track - LOADING_SEG_W);
        }
    }

    #[test]
    fn sending_sweep_fits_the_print_footer_track() {
        // Trilho do rodapé de impressão: largura interna do cartão.
        let track = PRINT_CARD_W - 2.0 * PRINT_CARD_PAD;
        assert_eq!(sweep_x(0, track), 0.0);
        assert_eq!(sweep_x(LOADING_STEPS - 1, track), track - LOADING_SEG_W);
        for phase in 0..LOADING_STEPS {
            assert!(sweep_x(phase, track) <= track - LOADING_SEG_W);
        }
    }

    #[test]
    fn opening_sweep_stays_inside_the_track() {
        let travel = LOADING_BAR_W - LOADING_SEG_W;
        assert_eq!(sweep_x(0, LOADING_BAR_W), 0.0);
        assert_eq!(sweep_x(LOADING_STEPS - 1, LOADING_BAR_W), travel);
        let mut last = -1.0;
        for phase in 0..LOADING_STEPS {
            let x = sweep_x(phase, LOADING_BAR_W);
            assert!(x >= last, "phase {phase} went backwards");
            assert!(x <= travel, "phase {phase} left the track");
            last = x;
        }
        // Vários ciclos: a fase só conta, o `%` fecha o ciclo.
        assert_eq!(
            sweep_x(LOADING_STEPS, LOADING_BAR_W),
            sweep_x(0, LOADING_BAR_W)
        );
        assert_eq!(
            sweep_x(u16::MAX, LOADING_BAR_W),
            sweep_x(u16::MAX % LOADING_STEPS, LOADING_BAR_W)
        );
    }

    /// Regressão do transbordo horizontal dos cartões do Início: o corte por
    /// 22 caracteres deixava `GABARITO Q… ESTUDO.pdf` com 172,8 px num miolo
    /// de 138 px. O corte medido cabe no cartão, termina em reticências +
    /// extensão e preserva nome curto, sem extensão e Unicode.
    #[test]
    fn home_card_names_fit_the_miolo_with_ellipsis_and_extension() {
        use super::{card_detail, card_tip, card_title, HOME_TEXT_W};
        assert_eq!(HOME_TEXT_W, 138.0);
        let old = super::middle_truncate("GABARITO Q... ESTUDO.pdf", 22);
        assert!(
            crate::fit::width_px(&old, 13.0) > HOME_TEXT_W,
            "a sonda antiga tem de transbordar: {old}"
        );
        let names = [
            "GABARITO Q... ESTUDO.pdf",
            "RELAÇÃO_DE_ÇÕES_ÓRGÃOS.pdf",
            "Relatorio_de_Atividades_2024_final_v3.pdf",
            "\u{6771}\u{4eac}\u{306e}\u{6587}\u{66f8}\u{306e}\u{66f8}\u{304d}\u{65b9}_2024_11_capitulo_final_revisado.pdf",
            "Relatório_\u{1f600}_2024_versao_final.pdf",
        ];
        for name in names {
            let out = card_title(name);
            let width = crate::fit::width_px(&out, 13.0);
            assert!(width <= HOME_TEXT_W + 0.01, "{out} mede {width} px");
            assert!(out.contains('…'), "{out} devia ter reticências");
            assert!(out.ends_with("….pdf"), "extensão final: {out}");
        }
        let sem_ext = "Relatorio_sem_extensao_bem_longo_para_nao_caber";
        let out = card_title(sem_ext);
        assert!(
            crate::fit::width_px(&out, 13.0) <= HOME_TEXT_W + 0.01,
            "{out}"
        );
        assert!(out.ends_with('…') && !out.contains(".pdf"), "{out}");
        assert_eq!(card_title("guia-folio.pdf"), "guia-folio.pdf");
        assert_eq!(card_title("contrato.pdf"), "contrato.pdf");
        let dotted_folder = card_title("Projects.WWWWWWWWWWWWWWWWWWWW");
        assert!(
            dotted_folder.starts_with("Projects") && dotted_folder.ends_with('…'),
            "{dotted_folder}"
        );
        assert!(
            crate::fit::width_px(&dotted_folder, 13.0) <= HOME_TEXT_W + 0.01,
            "{dotted_folder}"
        );
        let versioned = card_title("v2.1.relatorio_final_2024");
        assert!(
            versioned.starts_with("v2.1") && versioned.ends_with('…'),
            "{versioned}"
        );
        let parent = "pasta_com_um_nome_bem_longo_que_nao_caberia_na_linha";
        let detail = card_detail(parent);
        let width = crate::fit::width_px(&detail, 11.0);
        assert!(width <= HOME_TEXT_W + 0.01, "detalhe mede {width} px");
        assert!(detail.contains('…'), "{detail}");
        assert_eq!(
            card_tip("contrato.pdf", "docs"),
            "contrato.pdf",
            "detalhe curto não entra na dica"
        );
        let tip = card_tip("contrato.pdf", parent);
        assert!(tip.contains("contrato.pdf"), "{tip}");
        assert!(tip.contains(parent), "dica guarda o detalhe inteiro: {tip}");
    }

    #[test]
    fn outline_title_truncates_long_labels() {
        assert_eq!(outline_title("Curto"), "Curto");
        assert_eq!(outline_title(""), "");
        let long = "Cláusula de rescisão contratual e multa por descumprimento";
        let short = outline_title(long);
        assert!(short.ends_with('…'));
        assert_eq!(short.chars().count(), 25);
        // Exatos 24 caracteres passam intactos.
        let exact: String = "a".repeat(24);
        assert_eq!(outline_title(&exact), exact);
    }

    #[test]
    fn outline_title_collapses_whitespace_to_one_line() {
        assert_eq!(outline_title("Capítulo\nquebrado"), "Capítulo quebrado");
        assert_eq!(outline_title("  antes\tdepois  "), "antes depois");
        assert_eq!(outline_title("a\nb\nc"), "a b c");
    }

    #[test]
    fn palette_title_keeps_rows_single_line() {
        use super::{palette_title, PaletteItem, ANNOT_ROW_CHARS};
        use crate::page::PageNo;
        use std::path::PathBuf;
        let outline = PaletteItem::OutlineRow {
            title: "Capítulo com\nquebra e cauda longa demais".into(),
            page: PageNo::first(),
        };
        let shown = palette_title(&outline);
        assert!(!shown.contains('\n'), "outline cru: {shown:?}");
        assert!(shown.ends_with('…'), "outline longo trunca: {shown:?}");
        let recent = PaletteItem::Recent {
            path: PathBuf::from("/tmp/nome\nquebrado.pdf"),
        };
        assert_eq!(palette_title(&recent), "nome quebrado.pdf");
        let hit = PaletteItem::DocHit {
            page: PageNo::first(),
            range: crate::session::TextRange { start: 0, end: 4 },
            excerpt: "trecho limpo".into(),
        };
        assert_eq!(palette_title(&hit), "trecho limpo");
        // Nota longa no título: a linha corta em `ANNOT_ROW_CHARS`, sem a
        // quebra estourar a altura fixa; o store guarda o texto inteiro.
        let long = "palavra ".repeat(40);
        let bookmark = PaletteItem::BookmarkHit {
            page: PageNo::first(),
            note: Some(long.clone()),
            label: "Marcador · 1".into(),
        };
        let shown = palette_title(&bookmark);
        assert_eq!(shown.chars().count(), ANNOT_ROW_CHARS + 1, "{shown:?}");
        assert!(shown.ends_with('…'), "{shown:?}");
        assert_eq!(bookmark.title(), long, "o título cru guarda a nota");
        let plain = PaletteItem::BookmarkHit {
            page: PageNo::first(),
            note: None,
            label: "Marcador · 2".into(),
        };
        assert_eq!(palette_title(&plain), "Marcador · 2");
    }

    #[test]
    fn recent_label_shows_parent_and_truncates() {
        use super::recent_label;
        use std::path::Path;
        assert_eq!(
            recent_label(Path::new("/docs/contratos/termo.pdf")),
            "contratos/termo.pdf"
        );
        assert_eq!(recent_label(Path::new("solto.pdf")), "solto.pdf");
        let deep = "/docs/um-nome-de-pasta-bem-longo/outro-nome-longo/arquivo-final.pdf";
        let short = recent_label(Path::new(deep));
        assert!(short.chars().count() <= 30);
        assert!(short.contains('…'));
        assert!(short.ends_with(".pdf"), "elipse no meio, fim intacto");
    }

    /// As setas do pager nascem desabilitadas no limite do documento: sem isso
    /// o clique na primeira/última página não fazia nada e a seta parecia viva.
    #[test]
    fn pager_arrows_disable_at_the_document_limits() {
        use crate::page::PageNo;
        use crate::session::{Message, NavCmd};
        use crate::ui::button::Tone;
        use crate::ui::segmented::{Item as SegmentItem, Variant as SegVariant};
        let arrow = |total: u32, page: u32, next: bool| {
            super::pager_message(total, PageNo::from_index(page), next).map(|m| match m {
                Message::Nav(NavCmd::Next) => "próxima",
                Message::Nav(NavCmd::Previous) => "anterior",
                _ => "outra",
            })
        };
        assert_eq!(arrow(10, 0, false), None, "anterior na primeira página");
        assert_eq!(arrow(10, 9, true), None, "próxima na última página");
        assert_eq!(arrow(10, 0, true), Some("próxima"));
        assert_eq!(arrow(10, 9, false), Some("anterior"));
        assert_eq!(arrow(1, 0, true), None, "uma página: próxima morta");
        assert_eq!(arrow(1, 0, false), None, "uma página: anterior morta");

        // O estado tem que se ver: no limite a seta é `faint`, fora dele é o
        // `accent` dos vizinhos da barra — se as duas ficassem iguais, o
        // desabilitado não diria nada.
        let t = settings_tokens();
        let color = |total: u32, page: u32, next: bool| {
            SegmentItem::icon(if next {
                "chevron-right"
            } else {
                "chevron-left"
            })
            .tone(Tone::Accent)
            .on_press_maybe(super::pager_message(total, PageNo::from_index(page), next))
            .content_color(t, SegVariant::Pill)
        };
        assert_eq!(color(10, 0, false), t.faint, "‹ na primeira página");
        assert_eq!(color(10, 9, true), t.faint, "› na última página");
        assert_eq!(color(1, 0, false), t.faint, "uma página: ‹");
        assert_eq!(color(1, 0, true), t.faint, "uma página: ›");
        assert_eq!(color(10, 0, true), t.accent, "› viva fora do limite");
        assert_eq!(color(10, 9, false), t.accent, "‹ viva fora do limite");
    }

    #[test]
    fn tab_label_keeps_ending_and_tip_has_path() {
        use super::{identity_tip, short_name};
        use crate::ui::tab::{fit_label, Surface};
        use std::path::Path;
        assert_eq!(short_name(Path::new("/a/curto.pdf")), "curto.pdf");
        let long = "Contrato_de_Locacao_Comercial_v12_final_assinado.pdf";
        let label = fit_label(
            &short_name(Path::new(&format!("/docs/{long}"))),
            Surface::Rest,
        );
        assert!(label.contains('…'), "elipse no meio, não no fim");
        assert!(label.ends_with(".pdf"), "terminação intacta: {label}");
        let tip = identity_tip(Path::new(&format!("/docs/sub/{long}")));
        assert!(tip.starts_with(long), "nome inteiro primeiro");
        assert!(tip.contains("/docs/sub/"), "caminho distingue homônimos");
    }

    /// O teto da aba é o mesmo `TAB_NAME_MAX` da pílula, medido pela fonte
    /// (#287, CLA-73): contagem de caracteres deixava o nome de glifas largas
    /// esticar a faixa com várias abas.
    #[test]
    fn tab_label_budget_is_measured_for_wide_glyphs() {
        use super::short_name;
        use crate::ui::tab::Surface;
        use std::path::Path;
        let surface = Surface::Rest;
        // Nomes com escapes: o teste de glifas do chrome varre este arquivo e
        // exigiria uma face embutida para CJK e emoji.
        let cjk = "\u{6771}\u{4eac}\u{306e}\u{6587}\u{66f8}\u{306e}\u{66f8}\u{304d}\u{65b9}_2024_11_capitulo_final_revisado.pdf";
        let emoji = "Relatorio_\u{1f600}_2024_versao_final_aprovada.pdf";
        for name in ["Relatorio_de_Atividades_2024_final_v3.pdf", cjk, emoji] {
            let label = crate::ui::tab::fit_label(
                &short_name(Path::new(&format!("/docs/{name}"))),
                surface,
            );
            let width = crate::ui::tab::label_width(&label, surface);
            assert!(
                width <= super::kiri::TAB_NAME_MAX + 0.5,
                "{label} mede {width} px"
            );
            // Nome que não cabe vira elipse no meio com a cauda intacta.
            let full = crate::ui::tab::label_width(name, surface);
            if full > super::kiri::TAB_NAME_MAX {
                assert!(label.contains('…'), "{label} devia ter elipse");
            }
        }
    }

    #[test]
    fn search_count_shows_total_then_position() {
        use super::search_count_text;
        use crate::page::{Glyph, PageNo, Quad, TextLayer};
        use crate::search::Search;
        let layer = || {
            TextLayer::new(
                PageNo::first(),
                "a a".into(),
                vec![Glyph::new("a a", Quad::from_rect(0.0, 0.0, 10.0, 10.0))],
            )
        };
        let empty = Search::derive("", &[]);
        assert_eq!(search_count_text(&empty, false, Lang::Pt), None);
        assert_eq!(search_count_text(&empty, true, Lang::Pt), None);
        let none = Search::derive("zzz", &[Some(layer())]);
        assert_eq!(
            search_count_text(&none, false, Lang::Pt).as_deref(),
            Some("0")
        );
        assert_eq!(
            search_count_text(&none, true, Lang::Pt).as_deref(),
            Some("0…")
        );
        let mut two = Search::derive("a", &[Some(layer())]);
        assert_eq!(
            search_count_text(&two, false, Lang::Pt).as_deref(),
            Some("2")
        );
        two.step(1);
        assert_eq!(
            search_count_text(&two, false, Lang::Pt).as_deref(),
            Some("1 de 2")
        );
        assert_eq!(
            search_count_text(&two, true, Lang::Pt).as_deref(),
            Some("1 de 2…")
        );
        two.step(1);
        assert_eq!(
            search_count_text(&two, false, Lang::Pt).as_deref(),
            Some("2 de 2")
        );
        let plain = "a ".repeat(crate::search::MAX_SEARCH_HITS + 1);
        let glyphs = vec![Glyph::new(&plain, Quad::from_rect(0.0, 0.0, 10.0, 10.0))];
        let big = TextLayer::new(PageNo::first(), plain, glyphs);
        let mut capped = Search::derive("a", &[Some(big)]);
        assert_eq!(
            search_count_text(&capped, false, Lang::Pt).as_deref(),
            Some("2000+")
        );
        capped.step(1);
        assert_eq!(
            search_count_text(&capped, false, Lang::Pt).as_deref(),
            Some("1 de 2000+")
        );
        assert_eq!(
            search_count_text(&capped, true, Lang::Pt).as_deref(),
            Some("1 de 2000+…")
        );
        let exact_plain = "a ".repeat(crate::search::MAX_SEARCH_HITS);
        let exact_glyphs = vec![Glyph::new(
            &exact_plain,
            Quad::from_rect(0.0, 0.0, 10.0, 10.0),
        )];
        let exact_layer = TextLayer::new(PageNo::first(), exact_plain, exact_glyphs);
        let mut exact = Search::derive("a", &[Some(exact_layer)]);
        assert_eq!(
            search_count_text(&exact, false, Lang::Pt).as_deref(),
            Some("2000"),
            "teto exato não anuncia `+`"
        );
        exact.step(1);
        assert_eq!(
            search_count_text(&exact, false, Lang::Pt).as_deref(),
            Some("1 de 2000")
        );
    }

    /// Página densa fora da busca: o total ganha `+` e a dica diz o porquê, em
    /// vez de o contador fingir que cobriu o documento todo (CLA-126).
    #[test]
    fn partial_text_marks_the_search_total() {
        use super::{search_count_text, search_count_tip};
        use crate::page::{Glyph, PageNo, Quad, TextLayer};
        use crate::search::Search;
        let layer = TextLayer::new(
            PageNo::first(),
            "a a".into(),
            vec![Glyph::new("a a", Quad::from_rect(0.0, 0.0, 10.0, 10.0))],
        );
        let mut dense = Search::derive("a", &[Some(layer.clone())]);
        assert_eq!(
            search_count_text(&dense, false, Lang::Pt).as_deref(),
            Some("2")
        );
        assert_eq!(search_count_tip(&dense, (false, false), Lang::Pt), None);
        dense.mark_text_partial(true);
        assert_eq!(
            search_count_text(&dense, false, Lang::Pt).as_deref(),
            Some("2+")
        );
        assert_eq!(
            search_count_tip(&dense, (true, false), Lang::Pt).as_deref(),
            Some("Páginas fora da busca (texto não lido)")
        );
        assert_eq!(
            search_count_tip(&dense, (false, true), Lang::Pt).as_deref(),
            Some("Texto cortado em página longa (busca parcial)"),
            "texto cortado não é página fora da busca"
        );
        assert_eq!(
            search_count_tip(&dense, (true, true), Lang::Pt).as_deref(),
            Some("Páginas fora da busca (texto não lido); Texto cortado em página longa (busca parcial)")
        );
        dense.step(1);
        assert_eq!(
            search_count_text(&dense, false, Lang::Pt).as_deref(),
            Some("1 de 2+")
        );
        let mut normal = Search::derive("a", &[Some(layer)]);
        normal.mark_text_partial(false);
        assert_eq!(
            search_count_text(&normal, false, Lang::Pt).as_deref(),
            Some("2"),
            "documento comum não ganha marca"
        );
        assert_eq!(search_count_tip(&normal, (false, false), Lang::Pt), None);
    }

    /// O motivo do teto de hits e a composição com os dois buracos do texto:
    /// a dica diz todos os motivos, uma vez cada, em PT e EN (o teto de hits
    /// sozinho não tinha teste — trocar a string deixava a suíte verde).
    #[test]
    fn search_tip_names_the_hit_cap_and_every_gap_once() {
        use super::search_count_tip;
        use crate::page::{Glyph, PageNo, Quad, TextLayer};
        use crate::search::Search;
        let layer = TextLayer::new(
            PageNo::first(),
            "a a".into(),
            vec![Glyph::new("a a", Quad::from_rect(0.0, 0.0, 10.0, 10.0))],
        );
        let capped = Search::derive_capped("a", &[Some(layer)], 1);
        assert!(capped.truncated(), "a fixture precisa do teto de hits");
        assert_eq!(
            search_count_tip(&capped, (false, false), Lang::Pt).as_deref(),
            Some("Total cortado no teto da busca")
        );
        assert_eq!(
            search_count_tip(&capped, (false, false), Lang::En).as_deref(),
            Some("Total cut at the search limit")
        );
        assert_eq!(
            search_count_tip(&capped, (true, true), Lang::Pt).as_deref(),
            Some(
                "Total cortado no teto da busca; Páginas fora da busca (texto não lido); \
                 Texto cortado em página longa (busca parcial)"
            )
        );
        assert_eq!(
            search_count_tip(&capped, (true, true), Lang::En).as_deref(),
            Some(
                "Total cut at the search limit; Pages left out of the search (text not read); \
                 Text cut on a long page (partial search)"
            )
        );
    }

    /// Inventário das dicas: cada uma pendura o alvo no `ui::tooltip`, e nenhum
    /// sítio volta a montar a pílula à mão. São 33 — 20 penduradas neste
    /// arquivo (a versão completa do badge de update é a nova), 8 nos itens de
    /// segmentado e 5 que desceram para os componentes
    /// (3 no `ui::pager` — o campo e as duas setas —, 1 no `ui::field` e 1 no
    /// `ui::segmented`), onde quem pendura é o componente dono.
    #[test]
    fn every_dica_hangs_from_the_ui_tooltip_family() {
        const VIEW: &str = include_str!("view.rs");
        // As agulhas são concatenadas: escritas inteiras, elas apareceriam no
        // próprio arquivo e contariam a si mesmas.
        let raw = concat!("tooltip::", "Tooltip::new");
        let local = concat!("fn ", "tip<");
        let below = concat!("Position", "::Bottom");
        let item = concat!(".", "tooltip(");
        assert!(
            !VIEW.contains(raw),
            "dica construída à mão: a pílula é do `ui::tooltip`"
        );
        assert!(
            !VIEW.contains(local),
            "sem dica local: o sítio chama o `ui::tooltip` direto"
        );
        // 23 antes da ferramenta (issue #274): os verbos H/U/S/N foram
        // quatro dicas em alvo para um `verb` com uma só — três sítios a
        // menos, 20. A dica do glifo de busca desceu para o
        // `ui::field::search_field` (`.tip`), 19; a do campo do pager desceu
        // para o `ui::pager` (`.field_tip`), 18. A dica do contador da busca
        // parcial (CLA-126) voltou a ser 19. A dica da versão completa no
        // badge de update (nightly truncada) soma a vigésima.
        assert_eq!(
            VIEW.matches(below).count(),
            20,
            "dicas penduradas em alvo, uma por sítio do `view.rs`"
        );
        assert_eq!(
            VIEW.matches(item).count(),
            8,
            "dicas de item de segmentado: zoom 4, o `seg` da barra da seleção, o seletor de tema (três) — as duas setas do pager desceram para o `ui::pager`"
        );
    }

    /// O campo da barra é o único do kit com o glifo em `accent` (spec §5);
    /// painel e paleta ficam em `muted`, e quem escolhe é o sítio. Este
    /// guarda é **tripwire, não prova de comportamento**: pega quem troca ou
    /// apaga o `Tone::Accent` na chamada; um tom que chegue por variável cai
    /// como falso-negativo, e um refactor que mova a chamada derruba como
    /// falso-positivo. O comportamento do tom mora em
    /// `ui::field::the_accent_tone_is_the_chrome_glyph`.
    #[test]
    fn the_bar_search_field_keeps_its_accent_glyph() {
        const VIEW: &str = include_str!("view.rs");
        let at = VIEW
            .find("crate::ui::field::search_field(")
            .expect("o campo da barra chama o componente");
        let site = &VIEW[at..(at + 1200).min(VIEW.len())];
        assert!(
            site.contains(concat!("Tone::", "Accent")),
            "o campo da barra desenha o glifo em acento"
        );
    }
}

#[cfg(test)]
mod signature_checks_tests {
    use super::*;
    use crate::i18n::Lang;
    use std::path::PathBuf;
    use tsuro_sign::CertificateInfo;

    fn sig(
        status: SignatureStatus,
        digest: Option<&str>,
        covers: bool,
        byte_range: bool,
        certificate: bool,
    ) -> SignatureInfo {
        SignatureInfo {
            field_name: None,
            signer_name: None,
            reason: None,
            location: None,
            contact_info: None,
            signing_time: None,
            filter: None,
            sub_filter: None,
            byte_range: byte_range.then_some([0, 4, 8, 4]),
            covers_whole_document: covers,
            status,
            status_detail: String::new(),
            certificate: certificate.then(|| CertificateInfo {
                subject: "CN=Maria".into(),
                common_name: Some("Maria".into()),
                organization: None,
                issuer: "CN=Autoridade de teste".into(),
                serial: "1".into(),
                not_before: "2020-01-01".into(),
                not_after: "2030-01-01".into(),
                is_self_signed: false,
            }),
            digest_algorithm: digest.map(str::to_string),
            signature_algorithm: Some("RSA".into()),
            digest: if status == SignatureStatus::DocumentModified {
                tsuro_sign::DigestCheck::Mismatched
            } else if digest.is_some() {
                tsuro_sign::DigestCheck::Matched
            } else {
                tsuro_sign::DigestCheck::NotComputed
            },
            bytes_after_signed_range: byte_range.then_some(!covers),
            rsa: match status {
                SignatureStatus::IntactButUntrusted
                | SignatureStatus::CertificateExpired
                | SignatureStatus::CertificateNotYetValid
                    if digest == Some("SHA-256") =>
                {
                    tsuro_sign::RsaCheck::Passed
                }
                SignatureStatus::Invalid if certificate => tsuro_sign::RsaCheck::Failed,
                SignatureStatus::Invalid => tsuro_sign::RsaCheck::KeyUnavailable,
                SignatureStatus::Unsupported if digest == Some("SHA-1") => {
                    tsuro_sign::RsaCheck::UnsupportedDigest
                }
                _ => tsuro_sign::RsaCheck::NotRun,
            },
            signer_cert_matches_sid: certificate.then_some(true),
            clock: tsuro_sign::ClockCheck::NotRun,
            chain: tsuro_sign::ChainCheck::NotRun,
        }
    }

    fn pt_en(label: impl Fn(Lang) -> &'static str) -> (&'static str, &'static str) {
        (label(Lang::Pt), label(Lang::En))
    }

    #[test]
    fn intact_sha256_signature_passes_each_check_the_engine_ran() {
        let s = sig(
            SignatureStatus::IntactButUntrusted,
            Some("SHA-256"),
            true,
            true,
            true,
        );
        assert_eq!(
            sig_checks(&s),
            SigChecks {
                content: ContentCheck::Matches,
                coverage: CoverageCheck::WholeFile,
                crypto: CryptoCheck::Passed,
                clock: ClockCheck::WithinValidity,
            }
        );
    }

    #[test]
    fn certificate_dates_only_change_the_clock_row() {
        for (status, clock) in [
            (SignatureStatus::CertificateExpired, ClockCheck::Expired),
            (
                SignatureStatus::CertificateNotYetValid,
                ClockCheck::NotYetValid,
            ),
        ] {
            let s = sig(status, Some("SHA-256"), true, true, true);
            assert_eq!(
                sig_checks(&s),
                SigChecks {
                    content: ContentCheck::Matches,
                    coverage: CoverageCheck::WholeFile,
                    crypto: CryptoCheck::Passed,
                    clock,
                }
            );
        }
    }

    #[test]
    fn whole_file_digest_failure_is_not_claimed_as_tampering() {
        let s = sig(
            SignatureStatus::DocumentModified,
            Some("SHA-256"),
            true,
            true,
            true,
        );
        assert_eq!(
            sig_checks(&s),
            SigChecks {
                content: ContentCheck::Altered,
                coverage: CoverageCheck::WholeFile,
                crypto: CryptoCheck::NotVerified,
                clock: ClockCheck::NotVerified,
            }
        );
    }

    #[test]
    fn bytes_after_the_signed_range_are_not_called_altered() {
        let s = sig(
            SignatureStatus::DocumentModified,
            Some("SHA-256"),
            false,
            true,
            true,
        );
        assert_eq!(
            sig_checks(&s),
            SigChecks {
                content: ContentCheck::AlteredOrAppended,
                coverage: CoverageCheck::PartialFile,
                crypto: CryptoCheck::UnavailablePartialCoverage,
                clock: ClockCheck::NotVerified,
            }
        );
    }

    #[test]
    fn partial_coverage_crypto_row_does_not_claim_a_failed_check() {
        let s = sig(
            SignatureStatus::DocumentModified,
            Some("SHA-256"),
            false,
            true,
            true,
        );
        let pt = sig_rows(&s, Lang::Pt);
        assert_eq!(
            pt[2].text,
            "Não verificada: resultado indisponível quando o intervalo não cobre o arquivo inteiro"
        );
        assert_eq!(pt[2].severity, CheckSeverity::Attention);
        assert_eq!(
            sig_rows(&s, Lang::En)[2].text,
            "Not verified: result unavailable when the signed range does not cover the whole file"
        );
    }

    #[test]
    fn missing_byte_range_is_not_reported_as_altered() {
        let s = sig(SignatureStatus::DocumentModified, None, false, false, true);
        assert_eq!(
            sig_checks(&s),
            SigChecks {
                content: ContentCheck::NotVerified,
                coverage: CoverageCheck::NotVerified,
                crypto: CryptoCheck::NotVerified,
                clock: ClockCheck::NotVerified,
            }
        );
    }

    #[test]
    fn invalid_status_is_not_verified_rather_than_failed() {
        // RSA que não confere e chave ausente (ECDSA, parse) chegam ambos como `Invalid`.
        let rsa_mismatch = sig(SignatureStatus::Invalid, Some("SHA-256"), true, true, true);
        let parse_error = sig(SignatureStatus::Invalid, None, true, true, false);
        for s in [rsa_mismatch, parse_error] {
            assert_eq!(
                sig_checks(&s),
                SigChecks {
                    content: ContentCheck::NotVerified,
                    coverage: CoverageCheck::WholeFile,
                    crypto: CryptoCheck::NotVerified,
                    clock: ClockCheck::NotVerified,
                }
            );
        }
    }

    #[test]
    fn unsupported_digest_is_not_verified_even_when_status_reads_intact() {
        let s = sig(
            SignatureStatus::IntactButUntrusted,
            Some("SHA-512"),
            true,
            true,
            true,
        );
        assert_eq!(
            sig_checks(&s),
            SigChecks {
                content: ContentCheck::NotVerified,
                coverage: CoverageCheck::WholeFile,
                crypto: CryptoCheck::UnsupportedDigest,
                clock: ClockCheck::NotVerified,
            }
        );
    }

    #[test]
    fn sha1_digest_matches_but_rsa_is_not_checked() {
        let s = sig(
            SignatureStatus::Unsupported,
            Some("SHA-1"),
            true,
            true,
            true,
        );
        assert_eq!(
            sig_checks(&s),
            SigChecks {
                content: ContentCheck::Matches,
                coverage: CoverageCheck::WholeFile,
                crypto: CryptoCheck::UnsupportedDigest,
                clock: ClockCheck::NotVerified,
            }
        );
    }

    #[test]
    fn unsupported_status_without_hash_payload_is_not_verified() {
        let s = sig(
            SignatureStatus::Unsupported,
            Some("SHA-256"),
            true,
            true,
            true,
        );
        assert_eq!(
            sig_checks(&s),
            SigChecks {
                content: ContentCheck::NotVerified,
                coverage: CoverageCheck::WholeFile,
                crypto: CryptoCheck::NotVerified,
                clock: ClockCheck::NotVerified,
            }
        );
    }

    #[test]
    fn every_state_has_its_pt_and_en_label() {
        assert_eq!(
            pt_en(|l| ContentCheck::Matches.label(l)),
            ("Confere com o resumo assinado", "Matches the signed digest")
        );
        assert_eq!(
            pt_en(|l| ContentCheck::Altered.label(l)),
            (
                "Não confere com o resumo assinado, ou o resumo não pôde ser lido",
                "Does not match the signed digest, or the digest could not be read"
            )
        );
        assert_eq!(
            pt_en(|l| ContentCheck::AlteredOrAppended.label(l)),
            (
                "Alterado, ou com bytes depois da assinatura: não dá para separar",
                "Changed, or bytes added after signing: cannot tell apart"
            )
        );
        assert_eq!(
            pt_en(|l| ContentCheck::NotVerified.label(l)),
            ("Não verificado", "Not verified")
        );
        assert_eq!(
            pt_en(|l| CoverageCheck::WholeFile.label(l)),
            (
                "O intervalo assinado cobre o arquivo inteiro",
                "The signed range covers the whole file"
            )
        );
        assert_eq!(
            pt_en(|l| CoverageCheck::PartialFile.label(l)),
            (
                "O intervalo assinado não cobre o arquivo inteiro",
                "The signed range does not cover the whole file"
            )
        );
        assert_eq!(
            pt_en(|l| CoverageCheck::NotVerified.label(l)),
            (
                "Não verificado: intervalo de bytes ausente",
                "Not verified: byte range missing"
            )
        );
        assert_eq!(
            pt_en(|l| CryptoCheck::Passed.label(l)),
            (
                "Confere com a chave pública do certificado no PDF",
                "Matches the public key of the certificate in the PDF"
            )
        );
        assert_eq!(
            pt_en(|l| CryptoCheck::UnsupportedDigest.label(l)),
            (
                "Não verificada: algoritmo de resumo sem suporte",
                "Not verified: digest algorithm not supported"
            )
        );
        assert_eq!(
            pt_en(|l| CryptoCheck::NotVerified.label(l)),
            (
                "Não verificada: a checagem não passou ou não pôde ser feita",
                "Not verified: the check did not pass or could not run"
            )
        );
        assert_eq!(
            pt_en(|l| CryptoCheck::UnavailablePartialCoverage.label(l)),
            (
                "Não verificada: resultado indisponível quando o intervalo não cobre o arquivo inteiro",
                "Not verified: result unavailable when the signed range does not cover the whole file"
            )
        );
        assert_eq!(
            pt_en(|l| ClockCheck::WithinValidity.label(l)),
            (
                "Dentro do prazo; não prova a data da assinatura",
                "Within validity; does not prove the signing date"
            )
        );
        assert_eq!(
            pt_en(|l| ClockCheck::Expired.label(l)),
            (
                "Vencido neste relógio; não mostra se valia na assinatura",
                "Expired on this clock; does not show whether it was valid when signed"
            )
        );
        assert_eq!(
            pt_en(|l| ClockCheck::NotYetValid.label(l)),
            (
                "Ainda não válido neste relógio",
                "Not yet valid on this clock"
            )
        );
        assert_eq!(
            pt_en(|l| ClockCheck::NotVerified.label(l)),
            ("Não verificado", "Not verified")
        );
    }

    #[test]
    fn only_a_digest_mismatch_over_the_whole_file_reads_as_failure() {
        let altered = sig(
            SignatureStatus::DocumentModified,
            Some("SHA-256"),
            true,
            true,
            true,
        );
        let appended = sig(
            SignatureStatus::DocumentModified,
            Some("SHA-256"),
            false,
            true,
            true,
        );
        assert_eq!(
            sig_rows(&altered, Lang::Pt)[0].severity,
            CheckSeverity::Failure
        );
        assert_eq!(
            sig_rows(&appended, Lang::Pt)[0].severity,
            CheckSeverity::Attention
        );
    }

    #[test]
    fn trust_chain_row_stays_not_verified_even_for_the_best_signature() {
        let s = sig(
            SignatureStatus::IntactButUntrusted,
            Some("SHA-256"),
            true,
            true,
            true,
        );
        let rows = sig_rows(&s, Lang::Pt);
        assert_eq!(rows[4].title, "Cadeia de confiança");
        assert_eq!(
            rows[4].text,
            "Não verificada. Sem âncoras de confiança neste app; isso não é confiança pública."
        );
        assert_eq!(rows[4].severity, CheckSeverity::Attention);
        // Nenhuma verificação vira "ok" global: o dot do escudo nunca fica verde.
        assert_eq!(
            rows.iter().map(|r| r.severity).max(),
            Some(CheckSeverity::Attention)
        );
    }

    #[test]
    fn facts_say_what_was_declared_and_not_verified() {
        let mut s = sig(
            SignatureStatus::IntactButUntrusted,
            Some("SHA-256"),
            true,
            true,
            true,
        );
        s.signing_time = Some("2024-05-01 10:00:00".into());
        assert_eq!(
            sig_facts(&s, Lang::Pt),
            vec!["Data declarada no PDF, não verificada: 2024-05-01 10:00:00".to_string()]
        );
        if let Some(cert) = s.certificate.as_mut() {
            cert.is_self_signed = true;
        }
        assert_eq!(
            sig_facts(&s, Lang::En)[0],
            "Subject and issuer have the same name"
        );
    }

    #[test]
    fn pdf_name_is_flagged_only_when_the_certificate_has_no_name() {
        let mut s = sig(
            SignatureStatus::IntactButUntrusted,
            Some("SHA-256"),
            true,
            true,
            true,
        );
        s.signer_name = Some("Banco".into());
        assert_eq!(signer_title(&s, Lang::Pt), "Maria");
        assert!(sig_facts(&s, Lang::Pt).is_empty());

        if let Some(cert) = s.certificate.as_mut() {
            cert.common_name = None;
        }
        assert_eq!(signer_title(&s, Lang::Pt), "Banco");
        assert_eq!(
            sig_facts(&s, Lang::Pt),
            vec!["Nome declarado no PDF, não conferido com o certificado".to_string()]
        );
        assert_eq!(
            sig_facts(&s, Lang::En),
            vec!["Name declared in the PDF, not checked against the certificate".to_string()]
        );

        s.certificate = None;
        s.signer_name = None;
        assert_eq!(signer_title(&s, Lang::Pt), "Assinante");
        assert_eq!(signer_title(&s, Lang::En), "Signer");
        assert!(sig_facts(&s, Lang::Pt).is_empty());
    }

    #[test]
    fn signed_contract_fixture_reads_as_separate_checks() {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../public/samples/contrato-assinado.pdf");
        let bytes = std::fs::read(&path).expect("contrato-assinado.pdf");
        let analysis = tsuro_sign::analyze_pdf(&bytes).expect("parse");
        let [signature] = analysis.signatures.as_slice() else {
            panic!("one signature expected, got {:?}", analysis.signatures);
        };
        let checks = sig_checks(signature);
        assert_eq!(checks.content, ContentCheck::Matches);
        assert_eq!(checks.coverage, CoverageCheck::WholeFile);
        assert_eq!(checks.crypto, CryptoCheck::Passed);
        // Vencido ou dentro do prazo conforme o relógio do teste; nunca "não verificado".
        assert_ne!(checks.clock, ClockCheck::NotVerified);
        assert_eq!(
            sig_rows(signature, Lang::Pt)[4].severity,
            CheckSeverity::Attention
        );
    }
    // O iced 0.13 não tem glifo para ⌘ no bundle e desenha caixa no lugar:
    // os rótulos do rodapé precisam ser ASCII, como os do menu.
    #[test]
    fn home_footer_caps_stay_ascii() {
        for cap in home_cap_keys() {
            assert!(
                cap.is_ascii(),
                "atalho do rodapé com caractere fora do ASCII: {cap}"
            );
        }
    }
}
