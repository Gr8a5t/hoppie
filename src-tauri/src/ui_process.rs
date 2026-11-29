use std::{
    env, io,
    process::{self, Child, Command, ExitStatus, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::{Instant, SystemTime, UNIX_EPOCH},
};

use crate::{logging::new_request_id, platform};

const REQUEST_ID: &str = "HOPPIE_UI_REQUEST_ID";
const SPAWN_MS: &str = "HOPPIE_UI_SPAWN_MS";
pub(crate) const PARENT_PID: &str = "HOPPIE_UI_PARENT_PID";

pub(crate) struct Launch {
    pub request_id: String,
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
            spawned_ms: env::var(SPAWN_MS)
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or_else(epoch_ms),
        }
    }

    pub fn elapsed_ms(&self) -> u128 {
        epoch_ms().saturating_sub(self.spawned_ms)
    }
}

struct RunningUi {
    child: Child,
    request_id: String,
    started: Instant,
}

impl RunningUi {
    fn log_exit(&self, status: ExitStatus) {
        tracing::info!(request_id = %self.request_id, pid = self.child.id(),
            exit_code = platform::exit_code(status), %status, ran_ms = self.started.elapsed().as_millis(),
            "UI process exited");
    }
}

#[derive(Default)]
struct ChildState {
    running: Option<RunningUi>,
    quitting: bool,
}

impl ChildState {
    fn kill_and_wait(&mut self) -> io::Result<()> {
        if let Some(ui) = &mut self.running {
            ui.child.kill()?;
            let status = ui.child.wait()?;
            ui.log_exit(status);
            self.running = None;
        }
        Ok(())
    }
}

#[derive(Default)]
pub(crate) struct UiSupervisor(Mutex<ChildState>);

impl UiSupervisor {
    pub fn show(self: &Arc<Self>, request_id: &str) -> io::Result<()> {
        let mut state = self.0.lock().unwrap();
        if state.quitting {
            return Ok(());
        }
        if let Some(ui) = &mut state.running {
            if let Some(status) = ui.child.try_wait()? {
                ui.log_exit(status);
                state.running = None;
            } else {
                tracing::info!(%request_id, pid = ui.child.id(), "UI process already running");
                return Ok(());
            }
        }

        let mut command = Command::new(env::current_exe()?);
        let started = Instant::now();
        let mut child = command
            .arg("--ui")
            .env(REQUEST_ID, request_id)
            .env(SPAWN_MS, epoch_ms().to_string())
            .env(PARENT_PID, process::id().to_string())
            .stdout(Stdio::piped())
            .spawn()?;
        let pid = child.id();
        let mut output = child.stdout.take().expect("UI stdout is piped");
        state.running = Some(RunningUi {
            child,
            request_id: request_id.to_owned(),
            started,
        });

        // EOF wakes the reaper on exit. The daemon retains the Child for Quit;
        // development logs use stderr and remain visible on the terminal.
        let supervisor = Arc::clone(self);
        let reaper = thread::Builder::new()
            .name("ui-reaper".into())
            .spawn(move || {
                let _ = io::copy(&mut output, &mut io::sink());
                let mut state = supervisor.0.lock().unwrap();
                if let Some(ui) = &mut state.running {
                    if ui.started != started || ui.child.id() != pid {
                        return;
                    }
                    match ui.child.wait() {
                        Ok(status) => {
                            ui.log_exit(status);
                            state.running = None;
                        }
                        Err(error) => tracing::error!(%error, pid, "Could not reap UI process"),
                    }
                }
            });
        if let Err(error) = reaper {
            state.kill_and_wait()?;
            return Err(error);
        }
        tracing::info!(%request_id, pid, "UI process spawned");
        Ok(())
    }

    pub fn shutdown(&self) -> io::Result<()> {
        let mut state = self.0.lock().unwrap();
        state.quitting = true;
        state.kill_and_wait()
    }
}
