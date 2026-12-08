mod fakes;
mod microphone;
mod state;

use std::{
    io,
    sync::{
        Arc, Mutex, Weak,
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use crate::{
    audio::capture::Notice,
    config::{
        self,
        fake_voice::{AUTO_CLOSE_DELAY, LISTENING_CAP},
    },
    events::BubbleState,
    providers::{llm::LlmProvider, stt::SttProvider, tts::TtsProvider},
    ui_process::UiSupervisor,
};

use fakes::{FakeLlm, FakeStt, FakeTts};
pub(crate) use state::Event;
use state::{State, next_state};

enum Signal {
    Input(Event),
    UiReady,
    Mic(Notice),
}

pub(crate) struct CancelToken(Receiver<Signal>);

impl CancelToken {
    fn receive_until(&self, deadline: Instant) -> Result<Signal, RecvTimeoutError> {
        self.0
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
    }

    fn wait(&self, duration: Duration) -> Result<(), Event> {
        let deadline = Instant::now() + duration;
        loop {
            match self.receive_until(deadline) {
                Ok(Signal::Input(event)) => return Err(event),
                Ok(_) => continue,
                Err(RecvTimeoutError::Disconnected) => return Err(Event::UiClosed),
                Err(RecvTimeoutError::Timeout) => return Ok(()),
            }
        }
    }
}

pub(crate) struct VoicePipeline {
    turns: Sender<Option<Turn>>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

impl VoicePipeline {
    pub fn new() -> io::Result<Self> {
        let real_mic = config::microphone::enabled();
        let (turns, incoming) = mpsc::channel::<Option<Turn>>();
        let worker = thread::Builder::new()
            .name("fake-voice".into())
            .spawn(move || {
                while let Ok(Some(turn)) = incoming.recv() {
                    turn.run(real_mic);
                }
            })?;
        Ok(Self {
            turns,
            worker: Mutex::new(Some(worker)),
        })
    }

    pub fn begin(&self, supervisor: &Arc<UiSupervisor>, request_id: &str) -> io::Result<VoiceTurn> {
        let (events, incoming) = mpsc::channel();
        self.turns
            .send(Some(Turn {
                supervisor: Arc::downgrade(supervisor),
                request_id: request_id.to_owned(),
                cancel: CancelToken(incoming),
                signals: events.clone(),
            }))
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "Voice pipeline has stopped"))?;
        Ok(VoiceTurn {
            events,
            state: BubbleState::Listening,
        })
    }

    pub fn shutdown(&self) -> io::Result<()> {
        if let Some(worker) = self.worker.lock().unwrap().take() {
            let _ = self.turns.send(None);
            worker
                .join()
                .map_err(|_| io::Error::other("voice pipeline stopped unexpectedly"))?;
        }
        Ok(())
    }
}

pub(crate) struct VoiceTurn {
    events: Sender<Signal>,
    pub state: BubbleState,
}

impl VoiceTurn {
    pub fn summon(&self) -> io::Result<()> {
        self.events
            .send(Signal::Input(Event::Summon))
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "Voice turn has ended"))
    }

    pub fn move_requested(self) {
        let _ = self.events.send(Signal::Input(Event::MoveRequested));
    }

    pub fn ui_ready(&self) {
        let _ = self.events.send(Signal::UiReady);
    }
}

impl Drop for VoiceTurn {
    fn drop(&mut self) {
        // The recorder also sends signals, so disconnect alone cannot cancel a turn.
        let _ = self.events.send(Signal::Input(Event::UiClosed));
    }
}

struct Turn {
    supervisor: Weak<UiSupervisor>,
    request_id: String,
    cancel: CancelToken,
    signals: Sender<Signal>,
}

impl Turn {
    fn run(self, real_mic: bool) {
        let mut state = State::Closed;
        let mut since = Instant::now();
        let mut event = Event::Summon;
        let mut reply = String::new();
        let mut audio = None;

        loop {
            let next = next_state(state, event);
            let close =
                next == State::Closed && !matches!(event, Event::UiClosed | Event::MoveRequested);
            let active = self.supervisor.upgrade().is_some_and(|supervisor| {
                supervisor.voice_display(&self.request_id, next.bubble(), close)
            });
            if !active && next != State::Closed {
                if state != State::Closed {
                    self.log_transition(state, State::Closed, Event::UiClosed, since.elapsed());
                }
                break;
            }

            self.log_transition(state, next, event, since.elapsed());
            state = next;
            since = Instant::now();
            let result = match state {
                State::Listening if real_mic => self.listen(&mut audio),
                State::Listening => self.cancel.wait(LISTENING_CAP),
                State::Thinking => self.think().map(|text| reply = text),
                State::Speaking => FakeTts.speak(&reply, &self.cancel),
                State::Idle => self.cancel.wait(AUTO_CLOSE_DELAY),
                State::Closed => break,
            };
            event = result.err().unwrap_or(Event::StageComplete);
        }
        drop(audio);
    }

    fn think(&self) -> Result<String, Event> {
        let request_id = &self.request_id;
        let transcript = FakeStt.transcribe(&self.cancel)?;
        tracing::info!(%request_id, text_bytes = transcript.len(), "Fake STT completed");
        let reply = FakeLlm.reply(&transcript, &self.cancel)?;
        tracing::info!(%request_id, text_bytes = reply.len(), "Fake LLM completed");
        Ok(reply)
    }

    fn log_transition(&self, from: State, to: State, event: Event, duration: Duration) {
        tracing::info!(request_id = %self.request_id, from = from.bubble().name(),
            state = to.bubble().name(), ?event, duration_ms = duration.as_millis(),
            closed = to == State::Closed, "Voice state transition");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wait_expires_without_an_event() {
        let (_events, incoming) = mpsc::channel();
        assert_eq!(CancelToken(incoming).wait(Duration::ZERO), Ok(()));
    }

    #[test]
    fn summon_interrupts_the_wait() {
        let (events, incoming) = mpsc::channel();
        let (result, done) = mpsc::channel();
        let worker = thread::spawn(move || {
            let waited = CancelToken(incoming).wait(Duration::from_secs(30));
            result.send(waited).unwrap();
        });
        events.send(Signal::Input(Event::Summon)).unwrap();
        assert_eq!(
            done.recv_timeout(Duration::from_secs(2)),
            Ok(Err(Event::Summon))
        );
        worker.join().unwrap();
    }

    #[test]
    fn dropped_ui_interrupts_the_wait() {
        let (events, incoming) = mpsc::channel();
        drop(events);
        assert_eq!(
            CancelToken(incoming).wait(Duration::from_secs(30)),
            Err(Event::UiClosed)
        );
    }
}
