use std::sync::atomic::{AtomicBool, Ordering};

use tauri::AppHandle;
use tauri_plugin_global_shortcut::{Builder, ShortcutState};

use crate::{config::DEFAULT_HOTKEY, events::summon, logging::new_request_id, platform};

pub(crate) fn install(app: &AppHandle) {
    let session = platform::session_type();
    let result = register(app, &session);
    match result {
        Ok(()) => tracing::info!(key = DEFAULT_HOTKEY, "Global hotkey registered"),
        Err(error) => tracing::warn!(key = DEFAULT_HOTKEY, %error, XDG_SESSION_TYPE = %session,
            "Global hotkey unavailable"),
    }
}

fn register(app: &AppHandle, session: &str) -> Result<(), Box<dyn std::error::Error>> {
    if platform::is_wayland_session(session) {
        return Err("the global shortcut backend requires X11 on Linux".into());
    }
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
