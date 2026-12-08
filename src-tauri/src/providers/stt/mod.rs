#![cfg(target_os = "linux")]

mod groq;

use crate::voice::{CancelToken, Event};

pub(crate) use groq::{GroqSetupError, GroqStt};

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum SttFailure {
    NoAudio,
    InvalidAudio,
    ClientSetup,
    Transport,
    Timeout,
    HttpStatus(u16),
    InvalidResponse,
    EmptyTranscript,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum SttError {
    Interrupted(Event),
    Failed(SttFailure),
}

pub(crate) trait SttProvider {
    fn transcribe(&self, pcm: Vec<u8>, cancel: &CancelToken) -> Result<String, SttError>;
}
