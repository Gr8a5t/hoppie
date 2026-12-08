use std::{sync::mpsc::RecvTimeoutError, time::Instant};

use crate::{
    audio::capture::{End, Notice, Recorder},
    config::microphone::{NO_SPEECH_TIMEOUT, RECORDING_CAP, UI_READY_TIMEOUT},
};

use super::{CancelToken, Event, Signal, Turn};

enum Stop {
    ReaderFinished,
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
                Ok(Signal::Mic(Notice::Finished)) => return Stop::ReaderFinished,
                Ok(Signal::Mic(Notice::Speech)) => {
                    deadline = started + RECORDING_CAP;
                    timeout = End::Cap;
                }
                Ok(Signal::UiReady | Signal::Transcript(_)) => continue,
                Err(RecvTimeoutError::Disconnected) => return Stop::Interrupted(Event::UiClosed),
                Err(RecvTimeoutError::Timeout) => return Stop::Deadline(timeout),
            }
        }
    }
}

impl Turn {
    pub(super) fn listen(&self, audio: &mut Option<Vec<u8>>) -> Result<(), Event> {
        let request_id = &self.request_id;
        // Wait until the desktop bubble is visible in listening before opening the mic.
        match self.cancel.receive_until(Instant::now() + UI_READY_TIMEOUT) {
            Ok(Signal::UiReady) => {}
            Ok(Signal::Input(event)) => return Err(event),
            Err(RecvTimeoutError::Disconnected) => return Err(Event::UiClosed),
            _ => {
                tracing::warn!(%request_id, "Microphone startup failed because the listening bubble did not become ready");
                return Err(Event::RecordingFailed);
            }
        }

        let sender = self.cancel.signals.clone();
        let recorder = Recorder::open(move |notice| {
            let _ = sender.send(Signal::Mic(notice));
        })
        .map_err(|error| {
            tracing::warn!(%request_id, %error, "Could not start microphone recorder");
            Event::RecordingFailed
        })?;
        let name = recorder.name;
        let started = recorder.started;
        tracing::info!(%request_id, recorder = name, "Microphone recorder started");

        let stop = self.cancel.wait_for_recording(started);
        let (status, reading) = recorder.finish().map_err(|error| {
            tracing::warn!(%request_id, recorder = name, %error, "Could not finish microphone capture");
            Event::RecordingFailed
        })?;
        let outcome = match stop {
            Stop::Interrupted(event) => Err(event),
            Stop::Deadline(End::NoSpeech) if reading.pcm.is_empty() => {
                tracing::warn!(%request_id, recorder = name, "Microphone recorder produced no PCM before the deadline");
                Err(Event::RecordingFailed)
            }
            Stop::Deadline(end) => Ok(end),
            Stop::ReaderFinished => reading.end.map_err(|error| {
                tracing::warn!(%request_id, recorder = name, %status, %error, "Microphone recorder stopped before capture completed");
                Event::RecordingFailed
            }),
        };
        let speech_tail_ms = reading.last_speech.map(|last| last.elapsed().as_millis());
        tracing::info!(%request_id, recorder = name, ?outcome, duration_ms = started.elapsed().as_millis(),
            pcm_bytes = reading.pcm.len(), speech_detected = reading.last_speech.is_some(),
            ?speech_tail_ms, "Microphone recorder stopped");
        *audio = Some(reading.pcm);
        match outcome {
            Ok(End::NoSpeech) => Err(Event::NoSpeech),
            Ok(End::Silence | End::Cap) => Ok(()),
            Err(event) => Err(event),
        }
    }
}
