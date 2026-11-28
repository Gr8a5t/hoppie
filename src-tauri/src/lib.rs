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
use tauri::Manager;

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
        .invoke_handler(tauri::generate_handler![greet])
        .build(tauri::generate_context!())
        .expect("error while building tauri application");
    app.manage(log_worker);
    app.run(|app, event| {
        if matches!(event, tauri::RunEvent::Exit) {
            app.state::<Arc<logging::LogWorker>>().shutdown();
        }
    });
}
