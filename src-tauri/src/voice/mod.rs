mod fakes;
mod microphone;
mod state;

use std::{
    future::Future,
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
        groq_stt::{self, REQUEST_TIMEOUT},
    },
    events::BubbleState,
    providers::{
        llm::LlmProvider,
        stt::{GroqSetupError, GroqStt, SttError, SttFailure, SttProvider},
        tts::TtsProvider,
    },
    ui_process::UiSupervisor,
};

use fakes::{FakeLlm, FakeStt, FakeTts};
pub(crate) use state::Event;
use state::{State, next_state};

enum Signal {
    Input(Event),
    UiReady,
    Mic(Notice),
    Transcript(Result<String, SttFailure>),
}

pub(crate) struct CancelToken {
    incoming: Receiver<Signal>,
    signals: Sender<Signal>,
}

impl CancelToken {
    fn channel() -> (Sender<Signal>, Self) {
        let (signals, incoming) = mpsc::channel();
        (signals.clone(), Self { incoming, signals })
    }

    fn receive_until(&self, deadline: Instant) -> Result<Signal, RecvTimeoutError> {
        self.incoming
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

    pub(crate) fn wait_for_transcript(
        &self,
        request: impl Future<Output = Result<String, SttFailure>> + Send + 'static,
    ) -> Result<String, SttError> {
        self.wait(Duration::ZERO).map_err(SttError::Interrupted)?;
        let sender = self.signals.clone();
        let deadline = Instant::now() + REQUEST_TIMEOUT;
        let task = tauri::async_runtime::spawn(async move {
            let _ = sender.send(Signal::Transcript(request.await));
        });
        let error = loop {
            match self.receive_until(deadline) {
                Ok(Signal::Transcript(result)) => return result.map_err(SttError::Failed),
                Ok(Signal::Input(event)) => break SttError::Interrupted(event),
                Ok(_) => continue,
                Err(RecvTimeoutError::Disconnected) => {
                    break SttError::Interrupted(Event::UiClosed);
                }
                Err(RecvTimeoutError::Timeout) => break SttError::Failed(SttFailure::Timeout),
            }
        };
        task.abort();
        Err(error)
    }
}

enum Transcriber {
    Fake,
    Groq(GroqStt),
    Unavailable(GroqSetupError),
}

impl Transcriber {
    fn from_flags(real_mic: bool) -> Self {
        if !groq_stt::enabled() {
            return Self::Fake;
        }
        if !real_mic {
            return Self::Unavailable(GroqSetupError::MicrophoneRequired);
        }
        match GroqStt::from_environment() {
            Ok(provider) => Self::Groq(provider),
            Err(error) => Self::Unavailable(error),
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
        let transcriber = Transcriber::from_flags(real_mic);
        let (turns, incoming) = mpsc::channel::<Option<Turn>>();
        let worker = thread::Builder::new()
            .name("voice-pipeline".into())
            .spawn(move || {
                while let Ok(Some(turn)) = incoming.recv() {
                    turn.run(real_mic, &transcriber);
                }
            })?;
        Ok(Self {
            turns,
            worker: Mutex::new(Some(worker)),
        })
    }

    pub fn begin(&self, supervisor: &Arc<UiSupervisor>, request_id: &str) -> io::Result<VoiceTurn> {
        let (events, cancel) = CancelToken::channel();
        self.turns
            .send(Some(Turn {
                supervisor: Arc::downgrade(supervisor),
                request_id: request_id.to_owned(),
                cancel,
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
}

impl Turn {
    fn run(self, real_mic: bool, transcriber: &Transcriber) {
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
                State::Listening => match transcriber {
                    Transcriber::Unavailable(reason) => {
                        tracing::warn!(request_id = %self.request_id, ?reason, "Groq STT is unavailable");
                        Err(Event::TranscriptionFailed)
                    }
                    _ if real_mic => self.listen(&mut audio),
                    _ => self.cancel.wait(LISTENING_CAP),
                },
                State::Thinking => self
                    .think(transcriber, audio.take().unwrap_or_default())
                    .map(|text| reply = text),
                State::Speaking => FakeTts.speak(&reply, &self.cancel),
                State::Idle => self.cancel.wait(AUTO_CLOSE_DELAY),
                State::Closed => break,
            };
            event = result.err().unwrap_or(Event::StageComplete);
        }
    }

    fn think(&self, transcriber: &Transcriber, pcm: Vec<u8>) -> Result<String, Event> {
        let request_id = &self.request_id;
        let (provider, stt): (_, &dyn SttProvider) = match transcriber {
            Transcriber::Fake => ("fake", &FakeStt),
            Transcriber::Groq(groq) => ("groq", groq),
            Transcriber::Unavailable(_) => return Err(Event::TranscriptionFailed),
        };
        let started = Instant::now();
        let audio_bytes = pcm.len();
        tracing::info!(%request_id, provider, audio_bytes, "STT started");
        let transcript = match stt.transcribe(pcm, &self.cancel) {
            Ok(text) => text,
            Err(SttError::Interrupted(event)) => {
                tracing::info!(%request_id, provider, ?event, duration_ms = started.elapsed().as_millis(), "STT interrupted");
                return Err(event);
            }
            Err(SttError::Failed(SttFailure::NoAudio | SttFailure::EmptyTranscript)) => {
                tracing::info!(%request_id, provider, duration_ms = started.elapsed().as_millis(), "STT found no speech");
                return Err(Event::NoSpeech);
            }
            Err(SttError::Failed(reason)) => {
                tracing::warn!(%request_id, provider, ?reason, duration_ms = started.elapsed().as_millis(), "STT failed");
                return Err(Event::TranscriptionFailed);
            }
        };
        tracing::info!(%request_id, provider, audio_bytes, text_bytes = transcript.len(),
                       duration_ms = started.elapsed().as_millis(), "STT completed");
        #[cfg(debug_assertions)]
        if matches!(transcriber, Transcriber::Groq(_))
            && groq_stt::show_transcript()
            && let Err(error) = crate::platform::display_transcript(&transcript)
        {
            tracing::warn!(%request_id, kind = ?error.kind(), "Transcript preview needs a terminal");
        }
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
        let (_events, cancel) = CancelToken::channel();
        assert_eq!(cancel.wait(Duration::ZERO), Ok(()));
    }

    #[test]
    fn summon_interrupts_the_wait() {
        let (events, cancel) = CancelToken::channel();
        let (result, done) = mpsc::channel();
        let worker = thread::spawn(move || {
            let waited = cancel.wait(Duration::from_secs(30));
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
        let (events, cancel) = CancelToken::channel();
        drop(VoiceTurn {
            events,
            state: BubbleState::Thinking,
        });
        assert_eq!(cancel.wait(Duration::from_secs(30)), Err(Event::UiClosed));
    }

    #[test]
    fn cancelling_a_turn_aborts_its_pending_transcription() {
        struct NotifyOnDrop(Sender<()>);
        impl Drop for NotifyOnDrop {
            fn drop(&mut self) {
                let _ = self.0.send(());
            }
        }

        let (events, cancel) = CancelToken::channel();
        let (started, running) = mpsc::channel();
        let (dropped, finished) = mpsc::channel();
        let worker = thread::spawn(move || {
            cancel.wait_for_transcript(async move {
                let _guard = NotifyOnDrop(dropped);
                started.send(()).unwrap();
                std::future::pending().await
            })
        });
        running.recv_timeout(Duration::from_secs(2)).unwrap();
        events.send(Signal::Input(Event::UiClosed)).unwrap();
        assert_eq!(
            worker.join().unwrap(),
            Err(SttError::Interrupted(Event::UiClosed))
        );
        finished.recv_timeout(Duration::from_secs(2)).unwrap();
    }
}
