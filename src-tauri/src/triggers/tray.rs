use tauri::{
    AppHandle, Emitter, EventTarget,
    menu::{Menu, MenuItem},
    tray::TrayIconBuilder,
};

use crate::{events::SUMMON, logging::new_request_id};

pub(crate) fn install(app: &AppHandle) -> tauri::Result<()> {
    let show = MenuItem::with_id(app, "show-hoppie", "Show Hoppie", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &quit])?;

    TrayIconBuilder::with_id("hoppie")
        .icon(tauri::include_image!("../src/assets/mascot/tray.png"))
        .menu(&menu)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "show-hoppie" => {
                if let Err(error) = app.emit_to(EventTarget::app(), SUMMON, ()) {
                    tracing::error!(request_id = %new_request_id(), %error, "Could not summon Hoppie");
                }
            }
            "quit" => {
                tracing::info!(request_id = %new_request_id(), "Quit requested");
                app.exit(0);
            }
            _ => {}
        })
        .build(app)?;
    tracing::info!(request_id = %new_request_id(), "Tray created");
    Ok(())
}
