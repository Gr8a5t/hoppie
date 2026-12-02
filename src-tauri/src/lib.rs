mod agent;
mod audio;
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
mod ui_process;

use std::sync::Arc;
use tauri::{Manager, RunEvent};
use ui_process::{Launch, UiSupervisor};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let ui_mode = std::env::args().skip(1).any(|arg| arg == "--ui");
    let prefix = if ui_mode { "hoppie-ui" } else { "hoppie" };
    let log_worker = logging::init(prefix).expect("failed to initialize Hoppie logging");
    let builder = tauri::Builder::default();
    let (builder, supervisor) = if !ui_mode {
        let session = platform::desktop_session();
        let supervisor = Arc::new(UiSupervisor::new(session.ui_backend));
        let children = Arc::clone(&supervisor);
        let builder = builder.setup(move |app| {
            events::listen_for_summon(app.handle(), children);
            triggers::tray::install(app.handle())?;
            triggers::hotkey::install(app.handle(), &session);
            Ok(())
        });
        (builder, Some(supervisor))
    } else {
        let launch = Launch::from_env();
        let parent = launch.parent_pid;
        let worker = Arc::clone(&log_worker);
        platform::watch_ui_parent(parent, move || {
            tracing::info!("UI parent exited");
            worker.shutdown();
            std::process::exit(0);
        });
        let builder = builder
            .invoke_handler(tauri::generate_handler![events::image_decoded])
            .setup(move |app| {
                let window = events::create_ui_window(app.handle(), launch)?;
                if parent.is_some() {
                    ui_process::listen_for_dismiss(window)?;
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
        RunEvent::Exit => app.state::<Arc<logging::LogWorker>>().shutdown(),
        _ => {}
    });
}
