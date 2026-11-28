use tauri::{AppHandle, Listener, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};

use crate::logging::new_request_id;

pub(crate) const SUMMON: &str = "summon";
pub(crate) const WINDOW_LABEL: &str = "main";

pub(crate) fn listen_for_summon(app: &AppHandle) {
    let handle = app.clone();
    app.listen(SUMMON, move |_| {
        let request_id = new_request_id();
        if let Err(error) = show_bubble(&handle, &request_id) {
            tracing::error!(%request_id, %error, "Could not show Hoppie");
        }
    });
}

fn show_bubble(app: &AppHandle, request_id: &str) -> tauri::Result<()> {
    if let Some(window) = app.get_webview_window(WINDOW_LABEL) {
        if window.is_minimized()? {
            // GTK restores asynchronously and Tauri skips focus while still minimized.
            let restored = window.clone();
            let request_id = request_id.to_owned();
            let listener = window.once("tauri://resize", move |_| {
                if let Err(error) = restored.set_focus() {
                    tracing::error!(%request_id, %error, "Could not focus restored window");
                }
            });
            if let Err(error) = window.unminimize() {
                window.unlisten(listener);
                return Err(error);
            }
        }
        return window.set_focus();
    }

    let window = WebviewWindowBuilder::new(app, WINDOW_LABEL, WebviewUrl::App("index.html".into()))
        .title("Hoppie")
        .inner_size(800.0, 600.0)
        .build()?;
    window.on_window_event(|event| {
        if matches!(event, WindowEvent::Destroyed) {
            tracing::info!(request_id = %new_request_id(), "Window destroyed");
        }
    });
    tracing::info!(%request_id, "Window created");
    Ok(())
}
