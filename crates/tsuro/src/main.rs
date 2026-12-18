use std::path::PathBuf;

use tsuro::{boot, Session};

#[cfg(target_os = "macos")]
mod macos_menu;
#[cfg(target_os = "macos")]
mod macos_window;
#[cfg(target_os = "macos")]
mod native_open;

fn main() -> iced::Result {
    // Sem sessão gráfica o iced/winit panica com stack cru (exit 134);
    // avisar em texto claro e sair 1 é o primeiro contato de quem roda
    // o pacote Linux num terminal sem DISPLAY.
    #[cfg(target_os = "linux")]
    {
        let has_display = ["WAYLAND_DISPLAY", "WAYLAND_SOCKET", "DISPLAY"]
            .iter()
            .any(|name| std::env::var_os(name).is_some_and(|v| !v.is_empty()));
        if !has_display {
            eprintln!(
                "TsuruPDF: nenhuma sessão gráfica detectada (WAYLAND_DISPLAY e DISPLAY vazios). \
                 Abra o aplicativo dentro de uma sessão Wayland ou X11."
            );
            std::process::exit(1);
        }
    }
    let session = match std::env::args().nth(1) {
        Some(path) => Session::open_path(PathBuf::from(path)),
        None => Session::empty(),
    };
    run(session)
}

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
    .title("TsuruPDF")
    .subscription(Session::subscription)
    .default_font(tsuro::font::INTER)
    .window(iced::window::Settings {
        min_size: Some(iced::Size::new(tsuro::view::MIN_WINDOW_WIDTH, 0.0)),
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
