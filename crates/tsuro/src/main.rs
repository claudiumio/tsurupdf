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
        Cli::Run(paths) => Session::from_cli(paths),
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
    for arg in args {
        if arg == "-h" || arg == "--help" {
            return Cli::Help;
        }
        if arg == "-V" || arg == "--version" {
            return Cli::Version;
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

/// Sessão gráfica ausente ou morta: a mensagem do guard de display (L33).
#[cfg(target_os = "linux")]
fn no_display() -> &'static str {
    use tsuro::prefs;
    prefs::read_lang().pick(
        "TsuruPDF: não foi possível abrir a janela — sessão gráfica ausente ou morta (confira DISPLAY/WAYLAND_DISPLAY).",
        "TsuruPDF: could not open the window — no live graphical session (check DISPLAY/WAYLAND_DISPLAY).",
    )
}

/// `catch_unwind` em volta do `run`: o iced/winit panica ao abrir a conexão
/// com um X morto (exit 101, sem mensagem). Aqui a plataforma só falha por
/// isso, então a linha explica e o código sai 1 (L33).
#[cfg(target_os = "linux")]
fn run_guarded(session: Session) -> iced::Result {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(session))) {
        Ok(result) => result,
        Err(_) => {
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
