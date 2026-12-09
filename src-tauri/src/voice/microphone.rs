use std::{
    io,
    process::Command,
    sync::mpsc::RecvTimeoutError,
    time::{Duration, Instant},
};

use crate::{
    audio::capture::{Capture, End, Notice, Reading, Recorder},
    config::microphone::{MIN_EARLY_STOP_VOICED_FRAMES, NO_SPEECH_TIMEOUT, RECORDING_CAP},
    platform,
};

use super::{CancelToken, Event, Failure, Signal, Turn};

enum Stop {
    ReaderFinished(Option<Instant>),
    Deadline(End),
    Interrupted(Event),
}

impl CancelToken {
    fn wait_for_recording(&self, started: Instant) -> Stop {
        let mut deadline = started + NO_SPEECH_TIMEOUT;
        let mut timeout = End::NoSpeech;
        loop {
            match self.receive_until(deadline) {
                Ok(Signal::Input(event)) => return Stop::Interrupted(event),
                Ok(Signal::Mic(Notice::Finished { empty_failure_at })) => {
                    return Stop::ReaderFinished(empty_failure_at);
                }
                Ok(Signal::Mic(Notice::Speech)) => {
                    deadline = started + RECORDING_CAP;
                    timeout = End::Cap;
                }
                Ok(Signal::UiReady | Signal::HttpReady | Signal::Speech(_)) => continue,
                Err(RecvTimeoutError::Disconnected) => return Stop::Interrupted(Event::UiClosed),
                Err(RecvTimeoutError::Timeout) => return Stop::Deadline(timeout),
            }
        }
    }
}

impl Turn {
    pub(super) fn listen(&self, audio: &mut Option<Vec<u8>>) -> Result<(), Event> {
        // Wait until the desktop bubble is visible in listening before opening the mic.
        self.cancel
            .wait_for_ui()
            .map_err(|event| listening_interruption(event, 0))?;
        self.record_from(platform::recorder_commands(), audio)
    }

    fn record_from(
        &self,
        commands: impl IntoIterator<Item = (&'static str, Command)>,
        audio: &mut Option<Vec<u8>>,
    ) -> Result<(), Event> {
        let request_id = &self.request_id;
        let turn_started = Instant::now();
        for (recorder, mut command) in commands {
            self.cancel
                .wait(Duration::ZERO)
                .map_err(|event| listening_interruption(event, 0))?;
            let sender = self.cancel.signals.clone();
            let active = match Recorder::start(&mut command, move |notice| {
                let _ = sender.send(Signal::Mic(notice));
            }) {
                Ok(active) => active,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(_) => return Err(Event::Failed(Failure::RecordingFailed)),
            };
            let started = active.started;
            tracing::info!(%request_id, recorder, "Microphone recorder started");

            let stop = self.cancel.wait_for_recording(turn_started);
            let empty_failure_at = match stop {
                Stop::ReaderFinished(failed_at) => failed_at,
                _ => None,
            };
            let capture = active
                .finish(empty_failure_at)
                .map_err(|_| Event::Failed(Failure::RecordingFailed))?;
            let Capture::Finished(reading) = capture else {
                tracing::warn!(%request_id, recorder, "Microphone recorder failed before PCM. Trying the next recorder");
                continue;
            };
            let outcome = recording_outcome(stop, &reading);
            let speech_tail_ms = reading.last_speech.map(|last| last.elapsed().as_millis());
            tracing::info!(%request_id, recorder, duration_ms = started.elapsed().as_millis(),
                pcm_bytes = reading.pcm.len(), voiced_frames = reading.voiced_frames,
                speech_detected = reading.last_speech.is_some(), ?speech_tail_ms,
                "Microphone recorder stopped");
            if matches!(outcome, Ok(()) | Err(Event::Summon)) {
                *audio = Some(reading.pcm);
            }
            return outcome;
        }
        Err(Event::Failed(Failure::RecordingFailed))
    }
}

fn recording_outcome(stop: Stop, reading: &Reading) -> Result<(), Event> {
    let end = match stop {
        Stop::Interrupted(event) if event != Event::Summon => return Err(event),
        _ if matches!(reading.end, Ok(End::Saturated)) => End::Saturated,
        Stop::Interrupted(event) => {
            return Err(listening_interruption(event, reading.voiced_frames));
        }
        Stop::Deadline(End::NoSpeech) if reading.pcm.is_empty() => {
            return Err(Event::Failed(Failure::RecordingFailed));
        }
        Stop::Deadline(end) => end,
        Stop::ReaderFinished(_) => reading
            .end
            .as_ref()
            .copied()
            .map_err(|_| Event::Failed(Failure::RecordingFailed))?,
    };
    match end {
        End::NoSpeech => Err(Event::Failed(Failure::NoSpeech)),
        End::Saturated => Err(Event::Failed(Failure::MicInputSaturated)),
        End::Silence | End::Cap => Ok(()),
    }
}

fn listening_interruption(event: Event, voiced_frames: usize) -> Event {
    if event == Event::Summon && voiced_frames < MIN_EARLY_STOP_VOICED_FRAMES {
        Event::Failed(Failure::NoSpeech)
    } else {
        event
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Weak;

    fn shell(script: &str) -> Command {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", script]);
        command
    }

    fn record(commands: [(&'static str, Command); 2]) -> Result<(), Event> {
        let (_events, cancel) = CancelToken::channel();
        let turn = Turn {
            supervisor: Weak::new(),
            request_id: "test".into(),
            cancel,
        };
        let mut audio = None;
        let outcome = turn.record_from(commands, &mut audio);
        assert!(audio.is_none());
        outcome
    }

    #[test]
    fn early_summon_requires_the_minimum_voiced_frames() {
        for frames in [0, MIN_EARLY_STOP_VOICED_FRAMES - 1] {
            assert_eq!(
                listening_interruption(Event::Summon, frames),
                Event::Failed(Failure::NoSpeech)
            );
        }
        assert_eq!(
            listening_interruption(Event::Summon, MIN_EARLY_STOP_VOICED_FRAMES),
            Event::Summon
        );
    }

    #[test]
    fn early_recorder_error_before_pcm_tries_the_next_command() {
        let outcome = record([
            ("fails", shell("exit 1")),
            ("quiet", shell("exec head -c 128000 /dev/zero")),
        ]);
        assert_eq!(outcome, Err(Event::Failed(Failure::NoSpeech)));
    }

    #[test]
    fn recorder_error_after_partial_pcm_does_not_try_the_next_command() {
        let outcome = record([
            ("partial", shell("printf '\\000'; exit 1")),
            ("quiet", shell("exec head -c 128000 /dev/zero")),
        ]);
        assert_eq!(outcome, Err(Event::Failed(Failure::RecordingFailed)));
    }
}
