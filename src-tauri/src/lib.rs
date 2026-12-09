mod agent;
mod audio;
#[cfg(target_os = "linux")]
mod bubble_move;
#[cfg(target_os = "linux")]
mod bubble_position;
pub mod config;
mod events;
pub mod logging;
mod memory;
mod platform;
mod proactive;
mod providers;
mod safety;
mod tools;
mod triggers;
#[cfg(target_os = "linux")]
mod ui_channel;
mod ui_process;
#[cfg(target_os = "linux")]
mod voice;

use std::sync::Arc;
use tauri::{Manager, RunEvent};
use ui_process::{Launch, UiSupervisor};

#[cfg(target_os = "linux")]
fn exit_duplicate_daemon() -> ! {
    eprintln!("Hoppie is already running. Use hoppie --summon to toggle the bubble.");
    std::process::exit(1);
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let mut ui_mode = false;
    for arg in std::env::args_os().skip(1) {
        match arg.to_str() {
            #[cfg(target_os = "linux")]
            Some(action @ ("--summon" | "--move")) => {
                let (name, result) = if action == "--move" {
                    ("move", triggers::cli::send_move())
                } else {
                    ("summon", triggers::cli::send_summon())
                };
                if let Err(error) = result {
                    eprintln!("Hoppie {name} failed. {error}");
                    std::process::exit(1);
                }
                return;
            }
            Some("--print-default-hotkey") => {
                println!("{}", config::DEFAULT_HOTKEY);
                return;
            }
            Some("--ui") => ui_mode = true,
            _ => {}
        }
    }
    #[cfg(target_os = "linux")]
    let _daemon_lock = if ui_mode {
        None
    } else {
        match platform::lock_daemon() {
            Ok(lock) => Some(lock),
            Err(error) if error.kind() == std::io::ErrorKind::AddrInUse => exit_duplicate_daemon(),
            Err(error) => {
                eprintln!("Could not acquire the Hoppie daemon lock. {error}");
                std::process::exit(1);
            }
        }
    };
    let prefix = if ui_mode { "hoppie-ui" } else { "hoppie" };
    let log_worker = logging::init(prefix).expect("failed to initialize Hoppie logging");
    #[cfg(target_os = "linux")]
    let mut control_socket = if ui_mode {
        None
    } else {
        match platform::ControlSocket::bind() {
            Ok(socket) => Some(socket),
            Err(error) if error.kind() == std::io::ErrorKind::AddrInUse => exit_duplicate_daemon(),
            Err(error) => {
                tracing::error!(%error, "CLI trigger unavailable");
                None
            }
        }
    };
    let builder = tauri::Builder::default();
    let (builder, supervisor) = if !ui_mode {
        let session = platform::desktop_session();
        let supervisor = Arc::new(UiSupervisor::new(session.ui_backend));
        let children = Arc::clone(&supervisor);
        let builder = builder.setup(move |app| {
            events::listen_for_bubble_actions(app.handle(), children);
            triggers::tray::install(app.handle())?;
            triggers::hotkey::install(app.handle(), &session);
            Ok(())
        });
        (builder, Some(supervisor))
    } else {
        let launch = Launch::from_env();
        let parent = launch.parent_pid;
        #[cfg(target_os = "linux")]
        let state_request = launch.state_channel.then(|| launch.request_id.clone());
        let worker = Arc::clone(&log_worker);
        platform::watch_ui_parent(parent, move || {
            tracing::info!("UI parent exited");
            worker.shutdown();
            std::process::exit(0);
        });
        #[cfg(target_os = "linux")]
        let builder = builder.invoke_handler(tauri::generate_handler![
            events::image_decoded,
            events::escape_bubble,
            events::begin_bubble_drag,
        ]);
        #[cfg(not(target_os = "linux"))]
        let builder = builder.invoke_handler(tauri::generate_handler![
            events::image_decoded,
            events::escape_bubble,
        ]);
        let builder = builder.setup(move |app| {
            let window = events::create_ui_window(app.handle(), launch)?;
            #[cfg(target_os = "linux")]
            if let Some(request_id) = state_request
                && let Err(error) = ui_channel::read_states(window.clone(), &request_id)
            {
                tracing::warn!(%request_id, %error, "Could not connect to UI state socket");
            }
            if parent.is_some() {
                ui_process::listen_to_parent(window)?;
            }
            Ok(())
        });
        (builder, None)
    };
    let app = builder
        .build(tauri::generate_context!())
        .expect("error while building tauri application");
    app.manage(log_worker);
    app.run(move |app, event| match event {
        #[cfg(target_os = "linux")]
        RunEvent::Ready => {
            if let Some(socket) = &control_socket
                && let Err(error) = triggers::cli::listen(app, socket)
            {
                tracing::error!(%error, "CLI trigger unavailable");
                drop(control_socket.take());
            }
            if !ui_mode && (config::llm::enabled() || config::groq_tts::enabled()) {
                platform::release_unused_heap();
            }
        }
        RunEvent::ExitRequested { code, api, .. } => {
            if let Some(children) = &supervisor {
                if code.is_none() {
                    api.prevent_exit();
                } else if let Err(error) = children.shutdown() {
                    tracing::error!(%error, "Could not stop UI process");
                    api.prevent_exit();
                }
            }
        }
        RunEvent::Exit => {
            #[cfg(target_os = "linux")]
            drop(control_socket.take());
            app.state::<Arc<logging::LogWorker>>().shutdown();
        }
        _ => {}
    });
}
