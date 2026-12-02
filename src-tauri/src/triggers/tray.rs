use tauri::{
    AppHandle,
    menu::{Menu, MenuItem},
    tray::TrayIconBuilder,
};

#[cfg(target_os = "linux")]
use crate::events::{move_bubble, reset_position};
use crate::{events::summon, logging::new_request_id};

pub(crate) fn install(app: &AppHandle) -> tauri::Result<()> {
    let show = MenuItem::with_id(app, "show-hoppie", "Show Hoppie", true, None::<&str>)?;
    #[cfg(target_os = "linux")]
    let move_item = MenuItem::with_id(app, "move-hoppie", "Move Hoppie", true, None::<&str>)?;
    #[cfg(target_os = "linux")]
    let reset = MenuItem::with_id(app, "reset-position", "Reset position", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    #[cfg(target_os = "linux")]
    let menu = Menu::with_items(app, &[&show, &move_item, &reset, &quit])?;
    #[cfg(not(target_os = "linux"))]
    let menu = Menu::with_items(app, &[&show, &quit])?;

    TrayIconBuilder::with_id("hoppie")
        .icon(tauri::include_image!("../src/assets/mascot/tray.png"))
        .menu(&menu)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "show-hoppie" => summon(app, &new_request_id()),
            #[cfg(target_os = "linux")]
            "move-hoppie" => {
                let request_id = new_request_id();
                tracing::info!(%request_id, "Tray move requested");
                move_bubble(app, &request_id);
            }
            #[cfg(target_os = "linux")]
            "reset-position" => {
                let request_id = new_request_id();
                tracing::info!(%request_id, "Tray reset position requested");
                reset_position(app, &request_id);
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
