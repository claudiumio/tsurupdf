use std::path::PathBuf;
use std::process::ExitCode;

use tsuro::{boot, Session};

#[cfg(target_os = "macos")]
mod macos_menu;
#[cfg(target_os = "macos")]
mod macos_window;
#[cfg(target_os = "macos")]
mod native_open;

fn main() -> ExitCode {
    let session = match parse_args(std::env::args_os().skip(1)) {
        Cli::Help => {
            print_help();
            return ExitCode::SUCCESS;
        }
        Cli::Version => {
            println!("TsuruPDF {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Cli::Run(paths) => {
            // Sem display declarado não há janela para abrir: sai antes do
            // iced paniquear. Display declarado e morto é o caminho do
            // `run_guarded`, que lê o pânico.
            #[cfg(target_os = "linux")]
            if !has_display_env() {
                eprintln!("{}", no_display());
                return ExitCode::FAILURE;
            }
            Session::from_cli(paths)
        }
    };
    match run_guarded(session) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("TsuruPDF: {err}");
            ExitCode::FAILURE
        }
    }
}

/// O que a linha de comando pediu.
#[derive(Debug, PartialEq, Eq)]
enum Cli {
    /// Arquivos a abrir, na ordem (um por aba); vazio abre a tela inicial.
    Run(Vec<PathBuf>),
    Help,
    Version,
}

/// Argumentos crus → pedido. `OsString` de propósito: nome de arquivo
/// não-UTF-8 é válido (Linux) e `env::args()` panica nele com exit 101 sem
/// janela e sem dizer por quê (L31). `-h/--help` e `-V/--version` saem antes
/// do guard de display e antes de qualquer janela (L36).
fn parse_args<I>(args: I) -> Cli
where
    I: IntoIterator<Item = std::ffi::OsString>,
{
    let mut paths: Vec<PathBuf> = Vec::new();
    // `--` fecha as opções: o que vem depois é arquivo, mesmo que comece com
    // hífen (`tsurupdf -- --help`). Sem isso o separador em si virava caminho e
    // a faixa de abas dizia "Falha ao abrir --".
    let mut only_paths = false;
    for arg in args {
        if !only_paths {
            if arg == "--" {
                only_paths = true;
                continue;
            }
            if arg == "-h" || arg == "--help" {
                return Cli::Help;
            }
            if arg == "-V" || arg == "--version" {
                return Cli::Version;
            }
        }
        paths.push(PathBuf::from(arg));
    }
    Cli::Run(paths)
}

fn print_help() {
    let version = env!("CARGO_PKG_VERSION");
    // Dois idiomas porque a escolha de idioma só existe depois do prefs/locale
    // (`prefs::read_lang`), e o --help sai antes de qualquer janela.
    println!(
        "TsuruPDF {version}

Uso: tsurupdf [ARQUIVO.pdf ...]
      Cada arquivo abre em uma aba, na ordem.

  -h, --help     mostra esta ajuda e sai
  -V, --version  mostra a versão e sai

Usage: tsurupdf [FILE.pdf ...]
       Every file opens in its own tab, in order."
    );
}

/// Alguma variável de display posta e não vazia? `WAYLAND_SOCKET` entra
/// porque um cliente Wayland já conectado não precisa de `WAYLAND_DISPLAY`.
#[cfg(target_os = "linux")]
fn has_display_env() -> bool {
    ["WAYLAND_DISPLAY", "WAYLAND_SOCKET", "DISPLAY"]
        .iter()
        .any(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()))
}

/// Sessão gráfica ausente ou morta: a mensagem do guard de display (L33).
#[cfg(target_os = "linux")]
fn no_display() -> &'static str {
    use tsuro::prefs;
    prefs::read_lang().pick(
        "TsuruPDF: não foi possível abrir a janela — sessão gráfica ausente ou morta (confira DISPLAY/WAYLAND_DISPLAY).",
        "TsuruPDF: could not open the window — no live graphical session (check DISPLAY/WAYLAND_DISPLAY).",
    )
}

/// Texto do pânico (o `expect` do iced/winit carrega `String`).
#[cfg(target_os = "linux")]
fn panic_text(payload: &(dyn std::any::Any + Send)) -> &str {
    payload
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| payload.downcast_ref::<&str>().copied())
        .unwrap_or_default()
}

/// O pânico é a conexão com a sessão gráfica? Só o que o `iced_winit` levanta
/// ao criar o event loop conta: X morto, Wayland sem compositor, nenhuma
/// variável de display. Qualquer outro pânico segue o caminho normal (L33).
/// `Create event loop: Os(` sozinho não é sinal: ele embrulha qualquer erro de
/// sistema do event loop e transformaria um bug de outra causa em "sem
/// display" com exit 1 — cada caso conhecido tem marcador próprio.
#[cfg(target_os = "linux")]
fn is_display_failure(text: &str) -> bool {
    const SIGNS: [&str; 3] = [
        "XOpenDisplayFailed",
        "WaylandError(Connection",
        "neither WAYLAND_DISPLAY",
    ];
    SIGNS.iter().any(|sign| text.contains(sign))
}

/// `catch_unwind` em volta do `run`: o iced/winit panica ao abrir a conexão
/// com um X morto (exit 101, sem mensagem). Só esse pânico vira a linha
/// amigável e o código 1; os outros voltam a subir como sempre.
#[cfg(target_os = "linux")]
fn run_guarded(session: Session) -> iced::Result {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(session))) {
        Ok(result) => result,
        Err(payload) => {
            if !is_display_failure(panic_text(&*payload)) {
                std::panic::resume_unwind(payload);
            }
            eprintln!("{}", no_display());
            std::process::exit(1);
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn run_guarded(session: Session) -> iced::Result {
    run(session)
}

/// Ícone da janela (`_NET_WM_ICON`): o mesmo desenho do PNG do bundle,
/// decodificado e reduzido a 256×256 no build (`build.rs`).
#[cfg(not(target_os = "macos"))]
fn window_icon() -> iced::window::Icon {
    let rgba = include_bytes!(concat!(env!("OUT_DIR"), "/window_icon.rgba"));
    iced::window::icon::from_rgba(rgba.to_vec(), WINDOW_ICON, WINDOW_ICON)
        .expect("ícone 256×256 RGBA do build")
}

/// Lado do ícone embutido (bytes = lado² × 4).
#[cfg(not(target_os = "macos"))]
const WINDOW_ICON: u32 = 256;

#[cfg(not(target_os = "macos"))]
fn platform_specific() -> iced::window::settings::PlatformSpecific {
    // app_id Wayland casa com o basename do .desktop (tsurupdf.desktop):
    // sem ele o compositor não agrupa a janela com o ícone do launcher.
    // No X11 o winit usa o mesmo nome como WM_CLASS (instância/classe), então o
    // StartupWMClass do .desktop tem de ser "tsurupdf" e não o nome do binário.
    #[cfg(target_os = "linux")]
    let settings = iced::window::settings::PlatformSpecific {
        application_id: "tsurupdf".to_string(),
        ..Default::default()
    };
    #[cfg(not(target_os = "linux"))]
    let settings = Default::default();
    settings
}

#[cfg(not(target_os = "macos"))]
fn run(session: Session) -> iced::Result {
    // O iced 0.14 pede um `boot` que implementa `Fn` (pode ser chamado mais de
    // uma vez), e a sessão só existe uma: ela espera aqui até o primeiro boot.
    let pending = std::sync::Mutex::new(Some(session));
    iced::application(
        move || boot(pending.lock().expect("boot").take().expect("boot once")),
        Session::update,
        Session::view,
    )
    // Título pelo documento ativo (L49): o iced reavalia a cada update e só
    // escreve no SO quando o texto muda, então abrir, fechar e trocar de aba
    // seguem sem pedido explícito.
    .title(Session::window_title)
    .subscription(Session::subscription)
    .default_font(tsuro::font::INTER)
    .window(iced::window::Settings {
        min_size: Some(iced::Size::new(tsuro::view::MIN_WINDOW_WIDTH, 0.0)),
        icon: Some(window_icon()),
        platform_specific: platform_specific(),
        ..iced::window::Settings::default()
    })
    .exit_on_close_request(false)
    .run()
}

#[cfg(target_os = "macos")]
fn run(session: Session) -> iced::Result {
    use crate::native_open::{Bridge, Desktop};
    use iced::window::settings::PlatformSpecific;

    let main_thread =
        objc2::MainThreadMarker::new().expect("macOS app must run on the main thread");
    let (bridge, events) = Bridge::install(main_thread);
    let (session, task) = boot(session);
    let menu = crate::macos_menu::install(main_thread, session.lang());
    // Mesmo motivo do outro `run`: o `boot` do 0.14 é `Fn`, e estes três só
    // podem sair daqui uma vez.
    let pending = std::sync::Mutex::new(Some((session, events, menu, task)));
    let result = iced::application(
        move || {
            let (session, events, menu, task) =
                pending.lock().expect("boot").take().expect("boot once");
            (
                Desktop::new(session, events, menu),
                task.map(native_open::Message::Session),
            )
        },
        Desktop::update,
        Desktop::view,
    )
    .title("TsuruPDF")
    .subscription(Desktop::subscription)
    .default_font(tsuro::font::INTER)
    .window(iced::window::Settings {
        // Barra unificada (spec §5): o conteúdo sobe sob a barra de título,
        // o título nativo some e os semáforos continuam os do sistema.
        platform_specific: PlatformSpecific {
            title_hidden: true,
            titlebar_transparent: true,
            fullsize_content_view: true,
        },
        // A barra única corta o ⋯ abaixo desta largura (view::MIN_WINDOW_WIDTH).
        min_size: Some(iced::Size::new(tsuro::view::MIN_WINDOW_WIDTH, 0.0)),
        ..iced::window::Settings::default()
    })
    .exit_on_close_request(false)
    .run();
    drop(bridge);
    result
}

#[cfg(test)]
mod tests {
    use super::{parse_args, Cli};
    use std::ffi::OsString;
    use std::path::PathBuf;

    fn args(list: &[&str]) -> Vec<OsString> {
        list.iter().map(OsString::from).collect()
    }

    #[test]
    fn every_file_becomes_a_tab_argument_in_order() {
        assert_eq!(
            parse_args(args(&["a.pdf", "b.pdf"])),
            Cli::Run(vec![PathBuf::from("a.pdf"), PathBuf::from("b.pdf")])
        );
        assert_eq!(parse_args(args(&[])), Cli::Run(Vec::new()));
    }

    #[test]
    fn help_and_version_short_circuit_the_files() {
        assert_eq!(parse_args(args(&["--help"])), Cli::Help);
        assert_eq!(parse_args(args(&["-h"])), Cli::Help);
        assert_eq!(parse_args(args(&["--version"])), Cli::Version);
        assert_eq!(parse_args(args(&["-V"])), Cli::Version);
        assert_eq!(parse_args(args(&["a.pdf", "--help"])), Cli::Help);
    }

    /// `--` separa opções de arquivos: o separador não é caminho e o que vem
    /// depois é arquivo mesmo com hífen.
    #[test]
    fn the_double_dash_ends_the_options() {
        assert_eq!(
            parse_args(args(&["--", "a.pdf", "-h"])),
            Cli::Run(vec![PathBuf::from("a.pdf"), PathBuf::from("-h")])
        );
        assert_eq!(
            parse_args(args(&["a.pdf", "--"])),
            Cli::Run(vec![PathBuf::from("a.pdf")])
        );
        assert_eq!(parse_args(args(&["--"])), Cli::Run(Vec::new()));
        assert_eq!(
            parse_args(args(&["--", "--help"])),
            Cli::Run(vec![PathBuf::from("--help")])
        );
    }

    /// O guard só trata como falta de display o pânico do `iced_winit` ao abrir
    /// o event loop; qualquer outro pânico continua subindo (L33).
    #[cfg(target_os = "linux")]
    #[test]
    fn only_the_event_loop_panic_reads_as_a_missing_display() {
        let dead_x = r#"Create event loop: Os(OsError { line: 788, file: "/winit/src/platform_impl/linux/mod.rs", error: XNotSupported(XOpenDisplayFailed) })"#;
        let no_vars = r#"Create event loop: Os(OsError { line: 765, file: "/winit/src/platform_impl/linux/mod.rs", error: Misc("neither WAYLAND_DISPLAY nor WAYLAND_SOCKET nor DISPLAY is set.") })"#;
        let no_compositor = r#"Create event loop: Os(OsError { line: 89, file: "/winit/src/platform_impl/linux/wayland/event_loop/mod.rs", error: WaylandError(Connection(NoCompositor)) })"#;
        assert!(super::is_display_failure(dead_x));
        assert!(super::is_display_failure(no_vars));
        assert!(super::is_display_failure(no_compositor));
        assert!(
            !super::is_display_failure("index out of bounds: the len is 3 but the index is 7"),
            "bug de verdade não vira 'sem display'"
        );
        // O embrulho do event loop não basta: outro erro de sistema dentro dele
        // não é falta de display e tem de seguir subindo.
        let other_os_error = r#"Create event loop: Os(OsError { line: 12, file: "/winit/src/platform_impl/linux/mod.rs", error: Misc("event loop already running") })"#;
        assert!(
            !super::is_display_failure(other_os_error),
            "erro de sistema do event loop sem sinal de display não é 'sem display'"
        );
        assert!(!super::is_display_failure(""));
    }

    /// Nome de arquivo não-UTF-8 é válido no Linux: vira caminho, não panic
    /// (L31 — `env::args()` abortava com exit 101 antes de abrir a janela).
    #[cfg(unix)]
    #[test]
    fn a_non_utf8_argument_is_still_a_path() {
        use std::os::unix::ffi::OsStringExt;
        let raw = OsString::from_vec(b"relat\xf3rio.pdf".to_vec());
        assert_eq!(raw.to_str(), None, "o argumento não é UTF-8");
        assert_eq!(
            parse_args(vec![raw.clone()]),
            Cli::Run(vec![PathBuf::from(raw)])
        );
    }
}
