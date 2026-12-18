use std::path::PathBuf;

use tsuro::{boot, Session};

#[cfg(target_os = "macos")]
mod macos_menu;
#[cfg(target_os = "macos")]
mod macos_window;
#[cfg(target_os = "macos")]
mod native_open;

fn main() -> iced::Result {
    let session = match std::env::args().nth(1) {
        Some(path) => Session::open_path(PathBuf::from(path)),
        None => Session::empty(),
    };
    run(session)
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
