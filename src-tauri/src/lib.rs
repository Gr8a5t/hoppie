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

use std::sync::Arc;
use tauri::{Manager, RunEvent};

// Learn more about Tauri commands at https://tauri.app/develop/calling-rust/
#[tauri::command]
fn greet(name: &str) -> String {
    format!("Hello, {}! You've been greeted from Rust!", name)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let log_worker = logging::init().expect("failed to initialize Hoppie logging");
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            events::listen_for_summon(app.handle());
            triggers::tray::install(app.handle())?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![greet])
        .build(tauri::generate_context!())
        .expect("error while building tauri application");
    app.manage(log_worker);
    let mut quitting = false;
    app.run(move |app, event| match event {
        RunEvent::ExitRequested {
            code: None, api, ..
        } if !quitting => api.prevent_exit(),
        RunEvent::ExitRequested {
            code: Some(0), api, ..
        } => {
            if let Some(window) = app.get_webview_window(events::WINDOW_LABEL) {
                // Finish the normal window destruction path before the event loop exits.
                if window.destroy().is_ok() {
                    quitting = true;
                    api.prevent_exit();
                }
            }
        }
        RunEvent::Exit => app.state::<Arc<logging::LogWorker>>().shutdown(),
        _ => {}
    });
}
