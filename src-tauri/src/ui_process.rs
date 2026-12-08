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
    config::{fake_voice, groq_stt::API_KEY_ENV},
    events::BubbleState,
    ui_channel::{STATE_CHANNEL_ENV, StateChannel, StateSource},
    voice::{VoicePipeline, VoiceTurn},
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
    #[cfg(target_os = "linux")]
    voice: Option<VoiceTurn>,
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
    #[cfg(target_os = "linux")]
    voice_pipeline: Option<VoicePipeline>,
}

impl UiSupervisor {
    pub fn new(backend: UiBackend) -> Self {
        #[cfg(target_os = "linux")]
        let state_source = match StateSource::from_environment() {
            Ok(source) => Some(source),
            Err(error) => {
                tracing::error!(%error, "UI state channel unavailable");
                None
            }
        };
        #[cfg(target_os = "linux")]
        let voice_pipeline = if fake_voice::enabled() && state_source.is_some() {
            match VoicePipeline::new() {
                Ok(pipeline) => Some(pipeline),
                Err(error) => {
                    tracing::warn!(%error, "Could not start voice pipeline");
                    None
                }
            }
        } else {
            None
        };
        Self {
            state: Mutex::default(),
            backend,
            #[cfg(target_os = "linux")]
            state_source,
            #[cfg(target_os = "linux")]
            voice_pipeline,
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
            #[cfg(target_os = "linux")]
            if let Some(turn) = &ui.voice {
                return turn.summon();
            }
            // Only the UI knows whether Escape or inactivity already ended move mode.
            ui.summon_forwarded = true;
            return ui.send(ChildCommand::Summon, request_id);
        }

        #[cfg(target_os = "linux")]
        let voice = self.voice_pipeline.as_ref().and_then(|pipeline| {
            match pipeline.begin(self, request_id) {
                Ok(turn) => Some(turn),
                Err(error) => {
                    tracing::warn!(%request_id, %error, "Could not start voice turn");
                    None
                }
            }
        });
        self.start_ui(
            &mut state,
            request_id,
            self.backend,
            #[cfg(target_os = "linux")]
            BubbleMode::Normal,
            #[cfg(target_os = "linux")]
            voice,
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
            if let Some(turn) = ui.voice.take() {
                turn.move_requested();
                if let Some(channel) = &ui.state_channel
                    && let Err(error) = channel.send_state(BubbleState::Idle, &ui.request_id)
                {
                    tracing::warn!(%request_id, %error, "Could not reset voice display for move mode");
                }
            }
            ui.startup_mode = BubbleMode::Move;
            if let Some(channel) = &ui.state_channel
                && channel.send_mode(BubbleMode::Move, request_id).is_ok()
            {
                return Ok(());
            }
            return ui.send(ChildCommand::Move, request_id);
        }
        self.start_ui(&mut state, request_id, self.backend, BubbleMode::Move, None)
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

    #[cfg(target_os = "linux")]
    pub(crate) fn voice_display(&self, request_id: &str, bubble: BubbleState, close: bool) -> bool {
        let mut state = self.state.lock().unwrap();
        let Some(ui) = state
            .running
            .as_mut()
            .filter(|ui| ui.request_id == request_id)
        else {
            return false;
        };
        let (Some(turn), Some(channel)) = (&mut ui.voice, &ui.state_channel) else {
            return false;
        };
        let published = if turn.state == bubble {
            true
        } else {
            turn.state = bubble;
            match channel.send_state(bubble, request_id) {
                Ok(()) => true,
                Err(error) => {
                    tracing::warn!(%request_id, %error, "Could not display voice state");
                    false
                }
            }
        };
        if close || !published {
            // EOF closes the UI through its existing state-channel shutdown path.
            ui.summon_forwarded = true;
            ui.voice = None;
            channel.close_stream();
        }
        published
    }

    fn start_ui(
        self: &Arc<Self>,
        state: &mut ChildState,
        request_id: &str,
        backend: UiBackend,
        #[cfg(target_os = "linux")] startup_mode: BubbleMode,
        #[cfg(target_os = "linux")] voice: Option<VoiceTurn>,
    ) -> io::Result<()> {
        let mut command = Command::new(env::current_exe()?);
        #[cfg(target_os = "linux")]
        command.env_remove(API_KEY_ENV);
        let started = Instant::now();
        backend.configure(&mut command);
        #[cfg(target_os = "linux")]
        let state_channel = {
            let channel = self.state_source.as_ref().and_then(|source| {
                match source.serve(
                    request_id,
                    startup_mode,
                    voice.as_ref().map(|turn| turn.state),
                ) {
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
                    #[cfg(target_os = "linux")]
                    voice,
                );
            }
            Err(error) => return Err(error),
        };
        let pid = child.id();
        let output = child.stdout.take().expect("UI stdout is piped");
        #[cfg(target_os = "linux")]
        let voice = voice.filter(|_| state_channel.is_some());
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
            #[cfg(target_os = "linux")]
            voice,
        });

        // The UI reports when it shows the bubble. EOF wakes the reaper on
        // exit. The daemon retains the Child for Quit.
        let supervisor = Arc::clone(self);
        let reaper = thread::Builder::new()
            .name("ui-reaper".into())
            .spawn(move || {
                let mut shown = false;
                for line in BufReader::new(output).split(b'\n').map_while(Result::ok) {
                    if !shown && line == UI_READY.as_bytes() {
                        shown = true;
                        #[cfg(target_os = "linux")]
                        if let Some(turn) = supervisor.state.lock().unwrap().running.as_ref()
                            .filter(|ui| ui.started == started && ui.child.id() == pid)
                            .and_then(|ui| ui.voice.as_ref())
                        {
                            turn.ui_ready();
                        }
                    }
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
                #[cfg(target_os = "linux")]
                let voice = if retry { ui.voice.take() } else { None };
                state.running = None;
                if let Some(request_id) = retry_request {
                    tracing::warn!(%request_id, ?backend, %status,
                        "UI exited before showing the bubble; retrying with native Wayland");
                    if let Err(error) = supervisor.start_ui(
                        &mut state, &request_id, UiBackend::Wayland,
                        #[cfg(target_os = "linux")]
                        startup_mode,
                        #[cfg(target_os = "linux")]
                        voice,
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
        {
            let mut state = self.state.lock().unwrap();
            state.quitting = true;
            #[cfg(target_os = "linux")]
            if let Some(ui) = &mut state.running {
                ui.voice = None;
            }
            state.kill_and_wait()?;
        }
        #[cfg(target_os = "linux")]
        if let Some(pipeline) = &self.voice_pipeline {
            pipeline.shutdown()?;
        }
        Ok(())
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
