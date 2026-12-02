use std::{
    io,
    sync::{Mutex, mpsc},
    thread,
    time::{Duration, Instant},
};

use tauri::{Emitter, Manager, PhysicalPosition, WebviewWindow};

use crate::{bubble_position::PositionStore, events::position_bubble, platform};

const MOVE_TIMEOUT: Duration = Duration::from_secs(10);
const POSITION_SETTLE: Duration = Duration::from_millis(500);
const MODE_EVENT: &str = "hoppie://mode";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum BubbleMode {
    #[default]
    Normal,
    Move,
}

impl BubbleMode {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Move => "move",
        }
    }
}

struct PendingPosition {
    position: PhysicalPosition<i32>,
    due: Instant,
}

#[derive(Default)]
struct MoveState {
    mode: BubbleMode,
    ready: bool,
    expires: Option<Instant>,
    drag_started: bool,
    last_position: Option<PhysicalPosition<i32>>,
    pending: Option<PendingPosition>,
}

impl MoveState {
    fn record_motion(&mut self, position: PhysicalPosition<i32>, now: Instant, save: bool) -> bool {
        if (!self.drag_started && self.pending.is_none()) || self.last_position == Some(position) {
            return false;
        }
        self.last_position = Some(position);
        if self.drag_started {
            self.expires = Some(now + MOVE_TIMEOUT);
        }
        if save {
            self.pending = Some(PendingPosition {
                position,
                due: now + POSITION_SETTLE,
            });
        }
        true
    }
}

pub(crate) struct BubbleMove {
    request_id: String,
    positions_supported: bool,
    store: Option<PositionStore>,
    state: Mutex<MoveState>,
    timer: Option<mpsc::Sender<Option<Instant>>>,
}

impl BubbleMove {
    pub(crate) fn new(window: &WebviewWindow, request_id: &str) -> Self {
        let positions_supported = !platform::uses_native_wayland();
        if !positions_supported {
            tracing::info!(%request_id, "Native Wayland controls window placement; bubble positions are not saved or restored");
        }
        let store = match PositionStore::from_environment() {
            Ok(store) => Some(store),
            Err(error) => {
                tracing::warn!(%request_id, %error, "Bubble position storage unavailable");
                None
            }
        };
        let timer = match start_timer(window.clone()) {
            Ok(timer) => Some(timer),
            Err(error) => {
                tracing::warn!(%request_id, %error, "Bubble move timer unavailable");
                None
            }
        };
        Self {
            request_id: request_id.to_owned(),
            positions_supported,
            store,
            state: Mutex::default(),
            timer,
        }
    }

    pub(crate) fn restore(&self, window: &WebviewWindow) {
        if !self.positions_supported {
            return;
        }
        let saved = self.store.as_ref().and_then(|store| match store.read() {
            Ok(position) => position,
            Err(error) => {
                tracing::warn!(request_id = %self.request_id, %error, "Could not read saved bubble position; using configured corner");
                None
            }
        });
        position_bubble(window, &self.request_id, saved);
    }

    pub(crate) fn reset(&self, window: &WebviewWindow) {
        self.state.lock().unwrap().pending = None;
        self.set_mode(window, BubbleMode::Normal, "position reset");
        if let Err(error) = self.store.as_ref().map_or(Ok(()), PositionStore::clear) {
            tracing::warn!(request_id = %self.request_id, %error, "Could not clear saved bubble position");
        } else {
            tracing::info!(request_id = %self.request_id, "Bubble position reset");
        }
        if self.positions_supported {
            position_bubble(window, &self.request_id, None);
        }
    }

    pub(crate) fn ready(&self, window: &WebviewWindow) {
        let mode = {
            let mut state = self.state.lock().unwrap();
            if state.ready {
                return;
            }
            state.ready = true;
            std::mem::take(&mut state.mode)
        };
        self.set_mode(window, mode, "startup");
    }

    pub(crate) fn leave_if_moving(&self, window: &WebviewWindow, reason: &'static str) -> bool {
        let moving = self.state.lock().unwrap().mode == BubbleMode::Move;
        if moving {
            self.set_mode(window, BubbleMode::Normal, reason);
        }
        moving
    }

    pub(crate) fn set_mode(&self, window: &WebviewWindow, mode: BubbleMode, reason: &'static str) {
        let (changed, scheduled) = {
            let mut state = self.state.lock().unwrap();
            let changed = state.mode != mode;
            state.mode = mode;
            if !state.ready {
                return;
            }
            state.expires = if mode == BubbleMode::Move {
                Some(Instant::now() + MOVE_TIMEOUT)
            } else {
                state.drag_started = false;
                None
            };
            (changed, self.schedule(&state))
        };
        let request_id = &self.request_id;
        if mode == BubbleMode::Move && !scheduled {
            tracing::warn!(%request_id, "Could not schedule move timeout");
            self.set_mode(window, BubbleMode::Normal, "timer unavailable");
            return;
        }
        if !changed {
            return;
        }
        if let Err(error) = window.set_ignore_cursor_events(mode == BubbleMode::Normal) {
            tracing::warn!(%request_id, %error, mode = mode.name(), "Could not change bubble input mode");
            if mode == BubbleMode::Move {
                self.set_mode(window, BubbleMode::Normal, "could not enable input");
            } else {
                window.app_handle().exit(0);
            }
            return;
        }
        if mode == BubbleMode::Move
            && let Err(error) = window.set_focus()
        {
            tracing::warn!(%request_id, %error, "Could not focus bubble for move mode");
        }
        if let Err(error) = window.emit(MODE_EVENT, mode.name()) {
            tracing::warn!(%request_id, %error, "Could not emit bubble mode");
            if mode == BubbleMode::Move {
                self.set_mode(window, BubbleMode::Normal, "outline unavailable");
            }
            return;
        }
        tracing::info!(%request_id, mode = mode.name(), reason, click_through = mode == BubbleMode::Normal,
            "Bubble mode applied");
    }

    pub(crate) fn begin_drag(&self, window: &WebviewWindow) -> bool {
        let position = window.outer_position().ok();
        let mut state = self.state.lock().unwrap();
        let now = Instant::now();
        if state.expires.is_none_or(|deadline| deadline <= now) {
            return false;
        }
        state.drag_started = true;
        state.last_position = position;
        state.expires = Some(now + MOVE_TIMEOUT);
        self.schedule(&state)
    }

    pub(crate) fn moved(&self, position: PhysicalPosition<i32>) {
        let mut state = self.state.lock().unwrap();
        if state.record_motion(
            position,
            Instant::now(),
            self.positions_supported && self.store.is_some(),
        ) {
            self.schedule(&state);
        }
    }

    fn schedule(&self, state: &MoveState) -> bool {
        let next = state
            .expires
            .into_iter()
            .chain(state.pending.iter().map(|save| save.due))
            .min();
        self.timer
            .as_ref()
            .is_some_and(|timer| timer.send(next).is_ok())
    }

    fn on_timer(&self, window: &WebviewWindow) {
        let (pending, expired) = {
            let now = Instant::now();
            let mut state = self.state.lock().unwrap();
            let pending = if state.pending.as_ref().is_some_and(|save| save.due <= now) {
                state.pending.take()
            } else {
                None
            };
            let expired = state.expires.is_some_and(|deadline| deadline <= now);
            if !expired {
                self.schedule(&state);
            }
            (pending, expired)
        };
        if expired {
            self.set_mode(window, BubbleMode::Normal, "inactivity timeout");
        }
        if let Some(pending) = pending
            && let Err(error) = self.save(window, pending.position)
        {
            tracing::warn!(request_id = %self.request_id, %error, "Could not save bubble position");
        }
    }

    fn save(&self, window: &WebviewWindow, settled: PhysicalPosition<i32>) -> tauri::Result<()> {
        let Some(store) = &self.store else {
            return Ok(());
        };
        let actual = window.outer_position()?;
        if actual != settled {
            // A configure event can arrive just after the timer fires.
            let mut state = self.state.lock().unwrap();
            let now = Instant::now();
            state.last_position = Some(actual);
            if state.drag_started {
                state.expires = Some(now + MOVE_TIMEOUT);
            }
            state.pending = Some(PendingPosition {
                position: actual,
                due: now + POSITION_SETTLE,
            });
            self.schedule(&state);
            return Ok(());
        }
        let logical = actual.to_logical::<f64>(window.scale_factor()?);
        store.write(logical)?;
        tracing::info!(request_id = %self.request_id, x_logical = logical.x, y_logical = logical.y,
            "Bubble position saved");
        Ok(())
    }
}

fn start_timer(window: WebviewWindow) -> io::Result<mpsc::Sender<Option<Instant>>> {
    let (sender, updates) = mpsc::channel::<Option<Instant>>();
    thread::Builder::new()
        .name("bubble-move-timer".into())
        .spawn(move || {
            let mut next: Option<Instant> = None;
            loop {
                next = match next {
                    Some(instant) => match updates
                        .recv_timeout(instant.saturating_duration_since(Instant::now()))
                    {
                        Ok(update) => update,
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            let callback = window.clone();
                            if window
                                .run_on_main_thread(move || {
                                    callback.state::<BubbleMove>().on_timer(&callback);
                                })
                                .is_err()
                            {
                                break;
                            }
                            None
                        }
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    },
                    None => match updates.recv() {
                        Ok(update) => update,
                        Err(_) => break,
                    },
                };
            }
        })?;
    Ok(sender)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicate_configure_events_do_not_extend_move_mode_or_delay_saving() {
        let at = Instant::now();
        let mut state = MoveState {
            drag_started: true,
            ..MoveState::default()
        };
        let position = PhysicalPosition::new(24, 100);
        assert!(state.record_motion(position, at, true));
        assert!(!state.record_motion(position, at + Duration::from_secs(7), true));
        assert_eq!(state.expires, Some(at + MOVE_TIMEOUT));
        assert_eq!(state.pending.unwrap().due, at + POSITION_SETTLE);
    }
}
