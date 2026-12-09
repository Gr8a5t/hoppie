use std::{
    io,
    sync::{Arc, Mutex},
    time::Instant,
};
use tauri::{
    AppHandle, Emitter, EventTarget, Listener, LogicalPosition, LogicalSize, Manager, PhysicalRect,
    State, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent,
};

#[cfg(target_os = "linux")]
use crate::{
    bubble_move::{BubbleMode, BubbleMove},
    bubble_position::fits_work_area,
};
use crate::{
    config::{BUBBLE_MARGIN_PX, BubbleCorner, DEFAULT_BUBBLE_CORNER},
    ui_process::{Launch, UiSupervisor},
};

const SUMMON: &str = "summon";
#[cfg(target_os = "linux")]
const MOVE: &str = "move";
#[cfg(target_os = "linux")]
const RESET_POSITION: &str = "reset-position";
const STATE_EVENT: &str = "hoppie://state";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum BubbleState {
    #[default]
    Idle,
    Listening,
    Thinking,
    Speaking,
    Error,
}

impl BubbleState {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Listening => "listening",
            Self::Thinking => "thinking",
            Self::Speaking => "speaking",
            Self::Error => "error",
        }
    }
}

pub(crate) fn summon(app: &AppHandle, request_id: &str) {
    request(app, SUMMON, request_id);
}

#[cfg(target_os = "linux")]
pub(crate) fn move_bubble(app: &AppHandle, request_id: &str) {
    request(app, MOVE, request_id);
}

#[cfg(target_os = "linux")]
pub(crate) fn reset_position(app: &AppHandle, request_id: &str) {
    request(app, RESET_POSITION, request_id);
}

fn request(app: &AppHandle, action: &str, request_id: &str) {
    if let Err(error) = app.emit_to(EventTarget::app(), action, request_id) {
        tracing::error!(%request_id, %action, %error, "Could not request bubble action");
    }
}

pub(crate) fn listen_for_bubble_actions(app: &AppHandle, supervisor: Arc<UiSupervisor>) {
    type Action = fn(&Arc<UiSupervisor>, &str) -> io::Result<()>;
    let actions: &[(&str, Action)] = &[
        (SUMMON, UiSupervisor::toggle),
        #[cfg(target_os = "linux")]
        (MOVE, UiSupervisor::move_bubble),
        #[cfg(target_os = "linux")]
        (RESET_POSITION, UiSupervisor::reset_position),
    ];
    for &(action, handle) in actions {
        let supervisor = Arc::clone(&supervisor);
        app.listen(action, move |event| {
            let Ok(request_id) = serde_json::from_str::<&str>(event.payload()) else {
                return;
            };
            if let Err(error) = handle(&supervisor, request_id) {
                tracing::error!(%request_id, %action, %error, "Could not apply bubble action");
            }
        });
    }
}

const BUBBLE_SIZE: f64 = 160.0;

fn bubble_position(
    work_area: &PhysicalRect<i32, u32>,
    window_size: LogicalSize<f64>,
    scale_factor: f64,
    corner: BubbleCorner,
    margin: f64,
) -> LogicalPosition<f64> {
    let origin = work_area.position.to_logical::<f64>(scale_factor);
    let area = work_area.size.to_logical::<f64>(scale_factor);
    let left = origin.x + margin;
    let top = origin.y + margin;
    let right = origin.x + (area.width - window_size.width - margin).max(0.0);
    let bottom = origin.y + (area.height - window_size.height - margin).max(0.0);
    match corner {
        BubbleCorner::TopRight => LogicalPosition::new(right, top),
        BubbleCorner::TopLeft => LogicalPosition::new(left, top),
        BubbleCorner::BottomRight => LogicalPosition::new(right, bottom),
        BubbleCorner::BottomLeft => LogicalPosition::new(left, bottom),
    }
}

fn select_monitor<T>(
    primary: Option<T>,
    current: impl FnOnce() -> Option<T>,
    available: impl FnOnce() -> Vec<T>,
) -> Option<T> {
    primary
        .or_else(current)
        .or_else(|| available().into_iter().next())
}

pub(crate) fn position_bubble(
    window: &WebviewWindow,
    request_id: &str,
    #[cfg(target_os = "linux")] saved: Option<LogicalPosition<f64>>,
) {
    let size = LogicalSize::new(BUBBLE_SIZE, BUBBLE_SIZE);
    #[cfg(target_os = "linux")]
    if let Some(saved) = saved {
        let monitors = window.available_monitors().unwrap_or_default();
        if monitors
            .iter()
            .any(|monitor| fits_work_area(saved, size, monitor.work_area(), monitor.scale_factor()))
        {
            match window.set_position(saved) {
                Ok(()) => {
                    tracing::info!(%request_id, x_logical = saved.x, y_logical = saved.y,
                        "Saved bubble position restored");
                    return;
                }
                Err(error) => tracing::warn!(%request_id, %error,
                    "Could not restore saved bubble position; using configured corner"),
            }
        } else {
            tracing::warn!(%request_id, "Saved bubble position is outside the current work areas; using configured corner");
        }
    }
    let monitor = select_monitor(
        window.primary_monitor().ok().flatten(),
        || window.current_monitor().ok().flatten(),
        || window.available_monitors().unwrap_or_default(),
    );
    let Some(monitor) = monitor else {
        tracing::warn!(%request_id, "No monitor available; skipping bubble positioning");
        return;
    };
    let scale_factor = monitor.scale_factor();
    let corner = DEFAULT_BUBBLE_CORNER;
    let position = bubble_position(
        monitor.work_area(),
        size,
        scale_factor,
        corner,
        BUBBLE_MARGIN_PX,
    );
    match window.set_position(position) {
        Ok(()) => tracing::info!(%request_id, scale_factor, ?corner,
            x_logical = position.x, y_logical = position.y, "Bubble position requested"),
        Err(error) => tracing::warn!(%request_id, %error, "Could not position the bubble"),
    }
}

pub(crate) struct Bubble {
    created: Instant,
    launch: Launch,
    display: Mutex<BubbleDisplay>,
}

#[derive(Default)]
struct BubbleDisplay {
    state: BubbleState,
    ready: bool,
}

impl Bubble {
    fn emit_state(&self, window: &WebviewWindow, state: BubbleState) {
        let request_id = &self.launch.request_id;
        match window.emit(STATE_EVENT, state.name()) {
            Ok(()) => tracing::info!(%request_id, state = state.name(), "Bubble state emitted"),
            Err(error) => tracing::warn!(%request_id, %error, "Could not emit bubble state"),
        }
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn receive_bubble_state(window: &WebviewWindow, state: BubbleState) {
    let bubble = window.state::<Bubble>();
    let mut display = bubble.display.lock().unwrap();
    if state != display.state {
        display.state = state;
        if display.ready {
            bubble.emit_state(window, state);
        }
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn receive_bubble_mode(window: &WebviewWindow, mode: BubbleMode, request_id: &str) {
    let target = window.clone();
    if let Err(error) = window.run_on_main_thread(move || {
        target
            .state::<BubbleMove>()
            .set_mode(&target, mode, "UI channel");
    }) {
        tracing::warn!(%request_id, %error, "Could not dispatch bubble mode");
    }
}

pub(crate) fn dismiss_or_leave_move(
    window: &WebviewWindow,
    reason: &'static str,
) -> tauri::Result<()> {
    #[cfg(target_os = "linux")]
    if window.state::<BubbleMove>().leave_if_moving(window, reason) {
        return Ok(());
    }
    #[cfg(not(target_os = "linux"))]
    let _ = reason;
    window.close()
}

#[tauri::command]
pub(crate) fn escape_bubble(window: WebviewWindow) -> tauri::Result<()> {
    dismiss_or_leave_move(&window, "Escape")
}

#[cfg(target_os = "linux")]
#[tauri::command]
pub(crate) fn begin_bubble_drag(window: WebviewWindow, bubble_move: State<'_, BubbleMove>) -> bool {
    bubble_move.begin_drag(&window)
}

#[tauri::command]
pub(crate) fn image_decoded(window: WebviewWindow, bubble: State<'_, Bubble>) -> tauri::Result<()> {
    window.show()?;
    // The Linux runtime applies the input region to the realized window.
    let request_id = &bubble.launch.request_id;
    match window.set_ignore_cursor_events(true) {
        Ok(()) => tracing::info!(%request_id, "Bubble click-through request accepted"),
        Err(error) => tracing::warn!(%request_id, %error, "Could not enable bubble click-through"),
    }
    window.set_focus()?;
    // The frontend subscribes before it invokes this command.
    {
        let mut display = bubble.display.lock().unwrap();
        display.ready = true;
        bubble.emit_state(&window, display.state);
    }
    #[cfg(target_os = "linux")]
    window.state::<BubbleMove>().ready(&window);
    bubble.launch.mark_ready();
    tracing::info!(%request_id,
        created_to_shown_ms = bubble.created.elapsed().as_millis(),
        elapsed_ms = bubble.launch.elapsed_ms(), "UI window ready: image shown");
    Ok(())
}

pub(crate) fn create_ui_window(app: &AppHandle, launch: Launch) -> tauri::Result<WebviewWindow> {
    let window = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
        .title("Hoppie")
        .inner_size(BUBBLE_SIZE, BUBBLE_SIZE)
        // Equal limits lock the size. GTK's non-resizable mode substitutes a
        // 200px natural size for this initially hidden webview on first map.
        .min_inner_size(BUBBLE_SIZE, BUBBLE_SIZE)
        .max_inner_size(BUBBLE_SIZE, BUBBLE_SIZE)
        .visible(false)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .build()?;
    let created = Instant::now();
    let request_id = launch.request_id.clone();
    app.manage(Bubble {
        created,
        launch,
        display: Mutex::default(),
    });
    tracing::info!(%request_id, width_logical = BUBBLE_SIZE, height_logical = BUBBLE_SIZE,
        "Window created");
    #[cfg(target_os = "linux")]
    {
        let bubble_move = BubbleMove::new(&window, &request_id);
        bubble_move.restore(&window);
        app.manage(bubble_move);
    }
    #[cfg(not(target_os = "linux"))]
    position_bubble(&window, &request_id);
    #[cfg(target_os = "linux")]
    let watched = window.clone();
    window.on_window_event(move |event| match event {
        #[cfg(target_os = "linux")]
        WindowEvent::Moved(position) => watched.state::<BubbleMove>().moved(*position),
        #[cfg(target_os = "linux")]
        WindowEvent::CloseRequested { .. } => {
            watched
                .state::<BubbleMove>()
                .set_mode(&watched, BubbleMode::Normal, "window closed");
        }
        WindowEvent::Destroyed => tracing::info!(%request_id, "Window destroyed"),
        _ => {}
    });
    Ok(window)
}

#[cfg(test)]
mod tests {
    use super::*;
    use BubbleCorner::*;
    use tauri::{PhysicalPosition, PhysicalSize};

    #[test]
    fn selects_primary_then_current_then_first_available_monitor() {
        for (primary, current, available, expected) in [
            (
                Some("primary"),
                Some("current"),
                vec!["first", "second"],
                Some("primary"),
            ),
            (None, Some("current"), vec!["first"], Some("current")),
            (None, None, vec!["first", "second"], Some("first")),
            (None, None, vec![], None),
        ] {
            assert_eq!(select_monitor(primary, || current, || available), expected);
        }
    }

    fn check_corners(scale: f64, margin: f64, cases: [(BubbleCorner, f64, f64); 4]) {
        let area = PhysicalRect {
            position: PhysicalPosition::new(-300, 40),
            size: PhysicalSize::new(1920, 1000),
        };
        let window = LogicalSize::new(160.0, 100.0);
        for (corner, x, y) in cases {
            let position = bubble_position(&area, window, scale, corner, margin);
            assert_eq!(
                position,
                LogicalPosition::new(x, y),
                "{corner:?} at {scale}x"
            );
        }
    }

    #[test]
    fn all_four_corners_at_1x() {
        check_corners(
            1.0,
            24.0,
            [
                (TopRight, 1436.0, 64.0),
                (TopLeft, -276.0, 64.0),
                (BottomRight, 1436.0, 916.0),
                (BottomLeft, -276.0, 916.0),
            ],
        );
    }

    #[test]
    fn all_four_corners_at_2x() {
        check_corners(
            2.0,
            18.0,
            [
                (TopRight, 632.0, 38.0),
                (TopLeft, -132.0, 38.0),
                (BottomRight, 632.0, 402.0),
                (BottomLeft, -132.0, 402.0),
            ],
        );
    }
}
