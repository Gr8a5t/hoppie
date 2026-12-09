mod fakes;
mod microphone;
mod sentences;
mod speech;
mod state;

use std::{
    cell::Cell,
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
        fake_voice::{AUTO_CLOSE_DELAY, ERROR_DISPLAY_DURATION, LISTENING_CAP},
        groq_stt, groq_tts, llm,
        microphone::UI_READY_TIMEOUT,
    },
    events::BubbleState,
    platform,
    providers::{
        http::KeyError,
        llm::{Exchange, LlmProvider, OpenAiChat},
        stt::{GroqStt, SttError, SttFailure, SttProvider},
        tts::GroqTts,
    },
    ui_process::UiSupervisor,
};

use fakes::{FakeLlm, FakeStt, FakeTts};
pub(crate) use state::{Event, Failure};
use state::{State, next_state};

enum Signal {
    Input(Event),
    UiReady,
    Mic(Notice),
    HttpReady,
    Speech(speech::Update),
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum HttpWaitError {
    Interrupted(Event),
    Timeout,
}

pub(crate) struct CancelToken {
    incoming: Receiver<Signal>,
    signals: Sender<Signal>,
    ui_ready: Cell<bool>,
}

impl CancelToken {
    fn channel() -> (Sender<Signal>, Self) {
        let (signals, incoming) = mpsc::channel();
        (
            signals.clone(),
            Self {
                incoming,
                signals,
                ui_ready: Cell::new(false),
            },
        )
    }

    fn receive_until(&self, deadline: Instant) -> Result<Signal, RecvTimeoutError> {
        let received = self
            .incoming
            .recv_timeout(deadline.saturating_duration_since(Instant::now()));
        if matches!(received, Ok(Signal::UiReady)) {
            self.ui_ready.set(true);
        }
        received
    }

    fn wait_for_ui(&self) -> Result<(), Event> {
        let deadline = Instant::now() + UI_READY_TIMEOUT;
        while !self.ui_ready.get() {
            match self.receive_until(deadline) {
                Ok(Signal::Input(event)) => return Err(event),
                Ok(_) => (),
                Err(RecvTimeoutError::Disconnected) => return Err(Event::UiClosed),
                Err(RecvTimeoutError::Timeout) => {
                    return Err(Event::Failed(Failure::RecordingFailed));
                }
            }
        }
        Ok(())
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

    pub(crate) fn wait_for_http<T: Send + 'static>(
        &self,
        timeout: Duration,
        request: impl Future<Output = T> + Send + 'static,
    ) -> Result<T, HttpWaitError> {
        self.wait(Duration::ZERO)
            .map_err(HttpWaitError::Interrupted)?;
        let signals = self.signals.clone();
        let (finished, result) = mpsc::sync_channel(1);
        let deadline = Instant::now() + timeout;
        let task = tauri::async_runtime::spawn(async move {
            if finished.send(request.await).is_ok() {
                let _ = signals.send(Signal::HttpReady);
            }
        });
        let error = loop {
            match self.receive_until(deadline) {
                Ok(Signal::HttpReady) => {
                    if let Ok(value) = result.try_recv() {
                        return Ok(value);
                    }
                }
                Ok(Signal::Input(event)) => break HttpWaitError::Interrupted(event),
                Ok(_) => continue,
                Err(RecvTimeoutError::Disconnected) => {
                    break HttpWaitError::Interrupted(Event::UiClosed);
                }
                Err(RecvTimeoutError::Timeout) => break HttpWaitError::Timeout,
            }
        };
        task.abort();
        Err(error)
    }

    #[cfg(test)]
    pub(crate) fn test_channel() -> (impl Fn(Event) + Send, Self) {
        let (events, cancel) = Self::channel();
        (
            move |event| events.send(Signal::Input(event)).unwrap(),
            cancel,
        )
    }
}

enum Transcriber {
    Fake,
    Groq(GroqStt),
    Unavailable(Failure),
}

impl Transcriber {
    fn from_flags(real_mic: bool) -> Self {
        if !groq_stt::enabled() {
            return Self::Fake;
        }
        if !real_mic {
            return Self::Unavailable(Failure::RecordingFailed);
        }
        match GroqStt::from_environment() {
            Ok(provider) => Self::Groq(provider),
            Err(error) => Self::Unavailable(error.into()),
        }
    }
}

impl From<KeyError> for Failure {
    fn from(error: KeyError) -> Self {
        match error {
            KeyError::Missing | KeyError::EnvFileUnreadable => Self::KeyMissing,
            KeyError::Invalid => Self::KeyRejected,
        }
    }
}

enum Responder {
    Fake,
    Real(OpenAiChat, Vec<Exchange>),
    Unavailable(Failure),
}

impl Responder {
    fn from_flags() -> Self {
        if !llm::enabled() {
            return Self::Fake;
        }
        match OpenAiChat::from_environment() {
            Ok(provider) => Self::Real(provider, Vec::new()),
            Err(reason) => Self::Unavailable(reason),
        }
    }

    fn reply(
        &mut self,
        transcript: String,
        cancel: &CancelToken,
        request_id: &str,
    ) -> Result<String, Event> {
        match self {
            Self::Fake => {
                let reply = FakeLlm.reply(&transcript, &[], cancel, request_id)?;
                tracing::info!(%request_id, text_bytes = reply.len(), "Fake LLM completed");
                Ok(reply)
            }
            Self::Real(provider, history) => {
                let reply = provider.reply(&transcript, history, cancel, request_id)?;
                self.remember(transcript, reply.clone());
                Ok(reply)
            }
            Self::Unavailable(reason) => Err(Event::Failed(*reason)),
        }
    }

    fn remember(&mut self, user: String, assistant: String) {
        if let Self::Real(_, history) = self {
            if history.len() == llm::HISTORY_TURNS {
                history.remove(0);
            }
            history.push(Exchange { user, assistant });
        }
    }

    fn stream(
        &mut self,
        transcript: &str,
        cancel: &CancelToken,
        request_id: &str,
    ) -> Result<Option<speech::RequestTask>, Event> {
        let signals = cancel.signals.clone();
        if let Self::Real(provider, history) = self {
            let text_signals = signals.clone();
            let request =
                provider.streamed_reply(transcript, history, request_id, move |text| {
                    let _ = text_signals.send(Signal::Speech(speech::Update::Text(text.into())));
                })?;
            let task = tauri::async_runtime::spawn(async move {
                let reply = request.await;
                let _ = signals.send(Signal::Speech(speech::Update::Reply(reply)));
            });
            Ok(Some(speech::RequestTask(task)))
        } else {
            let reply = self.reply(transcript.into(), cancel, request_id)?;
            let _ = signals.send(Signal::Speech(speech::Update::Text(reply.clone())));
            let _ = signals.send(Signal::Speech(speech::Update::Reply(Ok(reply))));
            Ok(None)
        }
    }
}

enum Speaker {
    Fake,
    Real(GroqTts),
    Unavailable(Failure),
}

impl Speaker {
    fn from_flags() -> Self {
        if !groq_tts::enabled() {
            return Self::Fake;
        }
        match GroqTts::from_environment() {
            Ok(provider) => Self::Real(provider),
            Err(reason) => Self::Unavailable(reason),
        }
    }
}

impl From<SttFailure> for Failure {
    fn from(error: SttFailure) -> Self {
        match error {
            SttFailure::Transport | SttFailure::Timeout | SttFailure::HttpStatus(408 | 504) => {
                Self::NetworkOrTimeout
            }
            SttFailure::HttpStatus(429) => Self::RateLimited,
            SttFailure::HttpStatus(401 | 403) => Self::KeyRejected,
            SttFailure::NoAudio | SttFailure::EmptyTranscript => Self::NoSpeech,
            _ => Self::TranscriptionFailed,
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
        let mut responder = Responder::from_flags();
        let speaker = Speaker::from_flags();
        let (turns, incoming) = mpsc::channel::<Option<Turn>>();
        let worker = thread::Builder::new()
            .name("voice-pipeline".into())
            .spawn(move || {
                while let Ok(Some(turn)) = incoming.recv() {
                    turn.run(real_mic, &transcriber, &mut responder, &speaker);
                    if matches!(responder, Responder::Real(..))
                        || matches!(speaker, Speaker::Real(_))
                    {
                        platform::release_unused_heap();
                    }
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
    fn run(
        self,
        real_mic: bool,
        transcriber: &Transcriber,
        responder: &mut Responder,
        speaker: &Speaker,
    ) {
        let mut state = State::Closed;
        let mut since = Instant::now();
        let mut event = Event::Summon;
        let mut reply = String::new();
        let mut audio = None;

        loop {
            let next = next_state(state, event);
            let close =
                next == State::Closed && !matches!(event, Event::UiClosed | Event::MoveRequested);
            let active = self.display(next, close);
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
                State::Listening => match (transcriber, &*responder, speaker) {
                    (Transcriber::Unavailable(reason), _, _)
                    | (_, Responder::Unavailable(reason), _)
                    | (_, _, Speaker::Unavailable(reason)) => Err(Event::Failed(*reason)),
                    _ if real_mic => self.listen(&mut audio),
                    _ => self.cancel.wait(LISTENING_CAP),
                },
                State::Thinking => self
                    .transcribe(transcriber, audio.take().unwrap_or_default())
                    .and_then(|transcript| match speaker {
                        Speaker::Fake => responder
                            .reply(transcript, &self.cancel, &self.request_id)
                            .map(|text| reply = text),
                        Speaker::Unavailable(reason) => Err(Event::Failed(*reason)),
                        Speaker::Real(provider) => {
                            let source =
                                responder.stream(&transcript, &self.cancel, &self.request_id)?;
                            let speech =
                                speech::Speech::new(provider, &self.request_id, since, source)?;
                            let answer = speech.run(&self.cancel, || {
                                let next = next_state(state, Event::StageComplete);
                                if !self.display(next, false) {
                                    return Err(Event::UiClosed);
                                }
                                self.log_transition(
                                    state,
                                    next,
                                    Event::StageComplete,
                                    since.elapsed(),
                                );
                                state = next;
                                since = Instant::now();
                                Ok(())
                            })?;
                            responder.remember(transcript, answer);
                            Ok(())
                        }
                    }),
                State::Speaking => FakeTts.speak(&reply, &self.cancel),
                State::Idle => self.cancel.wait(AUTO_CLOSE_DELAY),
                State::Error => match self.cancel.wait_for_ui() {
                    Err(Event::Failed(_)) => Ok(()),
                    ready => ready.and_then(|()| self.cancel.wait(ERROR_DISPLAY_DURATION)),
                },
                State::Closed => break,
            };
            event = result.err().unwrap_or_else(|| {
                if matches!(speaker, Speaker::Real(_))
                    && matches!(state, State::Thinking | State::Speaking)
                {
                    Event::PlaybackFinished
                } else {
                    Event::StageComplete
                }
            });
        }
    }

    fn transcribe(&self, transcriber: &Transcriber, pcm: Vec<u8>) -> Result<String, Event> {
        let request_id = &self.request_id;
        let (provider, stt): (_, &dyn SttProvider) = match transcriber {
            Transcriber::Fake => ("fake", &FakeStt),
            Transcriber::Groq(groq) => ("groq", groq),
            Transcriber::Unavailable(reason) => return Err(Event::Failed(*reason)),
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
            Err(SttError::Failed(reason)) => return Err(Event::Failed(reason.into())),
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
        Ok(transcript)
    }

    fn display(&self, state: State, close: bool) -> bool {
        self.supervisor.upgrade().is_some_and(|supervisor| {
            supervisor.voice_display(&self.request_id, state.bubble(), close)
        })
    }

    fn log_transition(&self, from: State, to: State, event: Event, duration: Duration) {
        let request_id = &self.request_id;
        let from = from.bubble().name();
        let state = to.bubble().name();
        let duration_ms = duration.as_millis();
        let closed = to == State::Closed;
        match event {
            Event::Failed(category) => tracing::warn!(%request_id, from, state, ?category,
                duration_ms, closed, "Voice state transition"),
            _ => tracing::info!(%request_id, from, state, ?event, duration_ms, closed,
                "Voice state transition"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_failures_map_to_categories() {
        for (failure, category) in [
            (SttFailure::Transport, Failure::NetworkOrTimeout),
            (SttFailure::Timeout, Failure::NetworkOrTimeout),
            (SttFailure::HttpStatus(429), Failure::RateLimited),
            (SttFailure::HttpStatus(401), Failure::KeyRejected),
            (SttFailure::HttpStatus(403), Failure::KeyRejected),
            (SttFailure::EmptyTranscript, Failure::NoSpeech),
        ] {
            assert_eq!(Failure::from(failure), category);
        }
        assert_eq!(Failure::from(KeyError::Missing), Failure::KeyMissing);
        assert_eq!(Failure::from(KeyError::Invalid), Failure::KeyRejected);
    }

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
    fn cancelling_a_turn_aborts_its_pending_request() {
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
            cancel.wait_for_http(Duration::from_secs(30), async move {
                let _guard = NotifyOnDrop(dropped);
                started.send(()).unwrap();
                std::future::pending::<()>().await
            })
        });
        running.recv_timeout(Duration::from_secs(2)).unwrap();
        events.send(Signal::Input(Event::UiClosed)).unwrap();
        assert_eq!(
            worker.join().unwrap(),
            Err(HttpWaitError::Interrupted(Event::UiClosed))
        );
        finished.recv_timeout(Duration::from_secs(2)).unwrap();
    }
}
