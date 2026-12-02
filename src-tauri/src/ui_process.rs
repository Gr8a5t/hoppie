use std::{
    env,
    io::{self, BufRead, BufReader, Write},
    process::{self, Child, Command, ExitStatus, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[cfg(target_os = "linux")]
use crate::{
    bubble_move::{BubbleMode, BubbleMove},
    bubble_position::PositionStore,
    ui_channel::{STATE_CHANNEL_ENV, StateChannel, StateSource},
};
use crate::{
    events::dismiss_or_leave_move,
    logging::new_request_id,
    platform::{self, UiBackend},
};
use tauri::{Manager, WebviewWindow};

const REQUEST_ID: &str = "HOPPIE_UI_REQUEST_ID";
const SPAWN_MS: &str = "HOPPIE_UI_SPAWN_MS";
const PARENT_PID: &str = "HOPPIE_UI_PARENT_PID";
const UI_READY: &str = "Hoppie UI ready";

#[derive(Clone, Copy)]
enum ChildCommand {
    Summon,
    #[cfg(target_os = "linux")]
    Move,
    #[cfg(target_os = "linux")]
    ResetPosition,
}

impl ChildCommand {
    fn name(self) -> &'static str {
        match self {
            Self::Summon => "summon",
            #[cfg(target_os = "linux")]
            Self::Move => "move",
            #[cfg(target_os = "linux")]
            Self::ResetPosition => "reset-position",
        }
    }

    fn parse(line: &str) -> Option<Self> {
        match line {
            "summon" => Some(Self::Summon),
            #[cfg(target_os = "linux")]
            "move" => Some(Self::Move),
            #[cfg(target_os = "linux")]
            "reset-position" => Some(Self::ResetPosition),
            _ => None,
        }
    }

    fn apply(self, window: &WebviewWindow) {
        match self {
            Self::Summon => {
                if let Err(error) = dismiss_or_leave_move(window, "summon") {
                    tracing::warn!(%error, "Could not dismiss UI window");
                    window.app_handle().exit(0);
                }
            }
            #[cfg(target_os = "linux")]
            Self::Move => {
                window
                    .state::<BubbleMove>()
                    .set_mode(window, BubbleMode::Move, "parent pipe")
            }
            #[cfg(target_os = "linux")]
            Self::ResetPosition => window.state::<BubbleMove>().reset(window),
        }
    }
}

pub(crate) struct Launch {
    pub request_id: String,
    pub parent_pid: Option<u32>,
    #[cfg(target_os = "linux")]
    pub state_channel: bool,
    spawned_ms: u128,
}

fn epoch_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
}

impl Launch {
    pub fn from_env() -> Self {
        let request_id = env::var(REQUEST_ID)
            .ok()
            .filter(|id| id.len() == 8 && id.bytes().all(|b| b.is_ascii_hexdigit()))
            .unwrap_or_else(new_request_id);
        Self {
            request_id,
            parent_pid: env::var(PARENT_PID).ok().and_then(|pid| pid.parse().ok()),
            #[cfg(target_os = "linux")]
            state_channel: env::var_os(STATE_CHANNEL_ENV).is_some_and(|value| value == "1"),
            spawned_ms: env::var(SPAWN_MS)
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or_else(epoch_ms),
        }
    }

    pub fn elapsed_ms(&self) -> u128 {
        epoch_ms().saturating_sub(self.spawned_ms)
    }

    pub fn mark_ready(&self) {
        if self.parent_pid.is_some() {
            let mut stdout = io::stdout().lock();
            if let Err(error) = writeln!(stdout, "{UI_READY}").and_then(|()| stdout.flush()) {
                tracing::warn!(request_id = %self.request_id, %error, "Could not report UI readiness");
            }
        }
    }
}

struct RunningUi {
    child: Child,
    request_id: String,
    started: Instant,
    backend: UiBackend,
    summon_forwarded: bool,
    #[cfg(target_os = "linux")]
    state_channel: Option<StateChannel>,
    #[cfg(target_os = "linux")]
    startup_mode: BubbleMode,
}

impl RunningUi {
    fn send(&mut self, command: ChildCommand, request_id: &str) -> io::Result<()> {
        let input = self.child.stdin.as_mut().expect("UI stdin is piped");
        writeln!(input, "{}", command.name())?;
        tracing::info!(%request_id, pid = self.child.id(), command = command.name(), "UI action forwarded");
        Ok(())
    }

    fn finish(&mut self, status: ExitStatus) {
        #[cfg(target_os = "linux")]
        drop(self.state_channel.take());
        tracing::info!(request_id = %self.request_id, pid = self.child.id(), backend = ?self.backend,
            exit_code = platform::exit_code(status), %status, ran_ms = self.started.elapsed().as_millis(),
            "UI process exited");
    }
}

#[derive(Default)]
struct ChildState {
    running: Option<RunningUi>,
    quitting: bool,
    last_press: Option<Instant>,
}

impl ChildState {
    fn accept_press(&mut self, now: Instant) -> bool {
        self.last_press
            .replace(now)
            .is_none_or(|last| now.duration_since(last) >= Duration::from_millis(300))
    }

    fn kill_and_wait(&mut self) -> io::Result<()> {
        if let Some(ui) = &mut self.running {
            ui.child.kill()?;
            let status = ui.child.wait()?;
            ui.finish(status);
            self.running = None;
        }
        Ok(())
    }

    fn reap_exited(&mut self) -> io::Result<()> {
        if let Some(ui) = &mut self.running
            && let Some(status) = ui.child.try_wait()?
        {
            ui.finish(status);
            self.running = None;
        }
        Ok(())
    }
}

pub(crate) struct UiSupervisor {
    state: Mutex<ChildState>,
    backend: UiBackend,
    #[cfg(target_os = "linux")]
    state_source: Option<StateSource>,
}

impl UiSupervisor {
    pub fn new(backend: UiBackend) -> Self {
        Self {
            state: Mutex::default(),
            backend,
            #[cfg(target_os = "linux")]
            state_source: match StateSource::from_environment() {
                Ok(source) => Some(source),
                Err(error) => {
                    tracing::error!(%error, "UI state channel unavailable");
                    None
                }
            },
        }
    }

    pub fn toggle(self: &Arc<Self>, request_id: &str) -> io::Result<()> {
        let mut state = self.state.lock().unwrap();
        if state.quitting {
            return Ok(());
        }
        if !state.accept_press(Instant::now()) {
            tracing::info!(%request_id, "Summon ignored within 300 ms");
            return Ok(());
        }
        state.reap_exited()?;
        if let Some(ui) = &mut state.running {
            // Only the UI knows whether Escape or inactivity already ended move mode.
            ui.summon_forwarded = true;
            return ui.send(ChildCommand::Summon, request_id);
        }

        self.start_ui(
            &mut state,
            request_id,
            self.backend,
            #[cfg(target_os = "linux")]
            BubbleMode::Normal,
        )
    }

    #[cfg(target_os = "linux")]
    pub fn move_bubble(self: &Arc<Self>, request_id: &str) -> io::Result<()> {
        let mut state = self.state.lock().unwrap();
        if state.quitting {
            return Ok(());
        }
        state.reap_exited()?;
        if let Some(ui) = &mut state.running {
            ui.startup_mode = BubbleMode::Move;
            if let Some(channel) = &ui.state_channel
                && channel.send_mode(BubbleMode::Move, request_id).is_ok()
            {
                return Ok(());
            }
            return ui.send(ChildCommand::Move, request_id);
        }
        self.start_ui(&mut state, request_id, self.backend, BubbleMode::Move)
    }

    #[cfg(target_os = "linux")]
    pub fn reset_position(self: &Arc<Self>, request_id: &str) -> io::Result<()> {
        let mut state = self.state.lock().unwrap();
        if state.quitting {
            return Ok(());
        }
        state.reap_exited()?;
        if let Some(ui) = &mut state.running {
            ui.startup_mode = BubbleMode::Normal;
            return ui.send(ChildCommand::ResetPosition, request_id);
        }
        PositionStore::from_environment()?.clear()?;
        tracing::info!(%request_id, "Bubble position reset");
        Ok(())
    }

    fn start_ui(
        self: &Arc<Self>,
        state: &mut ChildState,
        request_id: &str,
        backend: UiBackend,
        #[cfg(target_os = "linux")] startup_mode: BubbleMode,
    ) -> io::Result<()> {
        let mut command = Command::new(env::current_exe()?);
        let started = Instant::now();
        backend.configure(&mut command);
        #[cfg(target_os = "linux")]
        let state_channel = {
            let channel = self.state_source.as_ref().and_then(|source| {
                match source.serve(request_id, startup_mode) {
                    Ok(channel) => Some(channel),
                    Err(error) => {
                        tracing::warn!(%request_id, %error, "Could not open UI state socket");
                        None
                    }
                }
            });
            if channel.is_some() {
                command.env(STATE_CHANNEL_ENV, "1");
            } else {
                command.env_remove(STATE_CHANNEL_ENV);
            }
            channel
        };
        command
            .arg("--ui")
            .env(REQUEST_ID, request_id)
            .env(SPAWN_MS, epoch_ms().to_string())
            .env(PARENT_PID, process::id().to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(error) if backend == UiBackend::XWayland => {
                tracing::warn!(%request_id, ?backend, %error,
                    "Could not spawn UI process; retrying with native Wayland");
                #[cfg(target_os = "linux")]
                drop(state_channel);
                return self.start_ui(
                    state,
                    request_id,
                    UiBackend::Wayland,
                    #[cfg(target_os = "linux")]
                    startup_mode,
                );
            }
            Err(error) => return Err(error),
        };
        let pid = child.id();
        let output = child.stdout.take().expect("UI stdout is piped");
        state.running = Some(RunningUi {
            child,
            request_id: request_id.to_owned(),
            started,
            backend,
            summon_forwarded: false,
            #[cfg(target_os = "linux")]
            state_channel,
            #[cfg(target_os = "linux")]
            startup_mode,
        });

        // The UI reports when it shows the bubble. EOF wakes the reaper on
        // exit. The daemon retains the Child for Quit.
        let supervisor = Arc::clone(self);
        let reaper = thread::Builder::new()
            .name("ui-reaper".into())
            .spawn(move || {
                let mut shown = false;
                for line in BufReader::new(output).split(b'\n').map_while(Result::ok) {
                    shown |= line == UI_READY.as_bytes();
                }
                let mut state = supervisor.state.lock().unwrap();
                let Some(ui) = &mut state.running else {
                    return;
                };
                if ui.started != started || ui.child.id() != pid {
                    return;
                }
                let retry = backend == UiBackend::XWayland && !shown && !ui.summon_forwarded;
                #[cfg(target_os = "linux")]
                let startup_mode = ui.startup_mode;
                let status = match ui.child.wait() {
                    Ok(status) => status,
                    Err(error) => {
                        tracing::error!(%error, pid, "Could not reap UI process");
                        return;
                    }
                };
                ui.finish(status);
                let retry_request = retry.then(|| ui.request_id.clone());
                state.running = None;
                if let Some(request_id) = retry_request {
                    tracing::warn!(%request_id, ?backend, %status,
                        "UI exited before showing the bubble; retrying with native Wayland");
                    if let Err(error) = supervisor.start_ui(
                        &mut state, &request_id, UiBackend::Wayland,
                        #[cfg(target_os = "linux")]
                        startup_mode,
                    ) {
                        tracing::error!(%request_id, %error, "Could not start the native Wayland UI");
                    }
                }
            });
        if let Err(error) = reaper {
            state.kill_and_wait()?;
            return Err(error);
        }
        tracing::info!(%request_id, pid, ?backend, "UI process spawned");
        #[cfg(target_os = "linux")]
        if let Some(ui) = &mut state.running
            && startup_mode == BubbleMode::Move
            && ui.state_channel.is_none()
        {
            ui.send(ChildCommand::Move, request_id)?;
        }
        Ok(())
    }

    pub fn shutdown(&self) -> io::Result<()> {
        let mut state = self.state.lock().unwrap();
        state.quitting = true;
        state.kill_and_wait()
    }
}

pub(crate) fn listen_to_parent(window: WebviewWindow) -> io::Result<()> {
    thread::Builder::new()
        .name("ui-parent".into())
        .spawn(move || {
            // The inherited pipe carries only parent instructions. EOF still
            // closes the child if the parent disappears.
            for line in io::stdin().lock().lines().map_while(Result::ok) {
                let Some(command) = ChildCommand::parse(&line) else {
                    tracing::warn!("Ignored unknown UI parent command");
                    continue;
                };
                let target = window.clone();
                if let Err(error) = window.run_on_main_thread(move || command.apply(&target)) {
                    tracing::warn!(%error, "Could not dispatch UI parent command");
                    break;
                }
            }
            if let Err(error) = window.close() {
                tracing::warn!(%error, "Could not dismiss UI window");
                window.app_handle().exit(0);
            }
        })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presses_need_300_ms_since_the_previous_press() {
        let mut state = ChildState::default();
        let start = Instant::now();
        for (milliseconds, accepted) in [(0, true), (299, false), (301, false), (601, true)] {
            assert_eq!(
                state.accept_press(start + Duration::from_millis(milliseconds)),
                accepted
            );
        }
    }
}
