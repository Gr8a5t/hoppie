use std::sync::atomic::{AtomicBool, Ordering};

use tauri::AppHandle;
use tauri_plugin_global_shortcut::{Builder, ShortcutState};

use crate::{
    config::DEFAULT_HOTKEY, events::summon, logging::new_request_id, platform::DesktopSession,
};

pub(crate) fn install(app: &AppHandle, session: &DesktopSession) {
    if session.is_wayland() {
        tracing::info!(
            "Wayland session: global hotkey is not available. Bind a system shortcut to `hoppie --summon` (planned in 1.5)"
        );
        return;
    }
    match register(app) {
        Ok(()) => tracing::info!(key = DEFAULT_HOTKEY, "Global hotkey registered"),
        Err(error) => {
            tracing::warn!(key = DEFAULT_HOTKEY, %error, XDG_SESSION_TYPE = %session.name,
            "Global hotkey unavailable")
        }
    }
}

fn register(app: &AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    let down = AtomicBool::new(false);
    let plugin = Builder::new()
        .with_shortcut(DEFAULT_HOTKEY)?
        .with_handler(move |app, _, event| {
            let request_id = new_request_id();
            let pressed = event.state() == ShortcutState::Pressed;
            let was_down = down.swap(pressed, Ordering::Relaxed);
            let repeat = pressed && was_down;
            tracing::info!(%request_id, key = DEFAULT_HOTKEY, state = ?event.state(), repeat,
                "Global hotkey event");
            if pressed && !repeat {
                summon(app, &request_id);
            }
        })
        .build();
    app.plugin(plugin)?;
    Ok(())
}
