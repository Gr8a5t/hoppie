#![cfg(target_os = "linux")]

mod groq;
#[cfg(test)]
pub(crate) mod tests;

use std::future::Future;

use crate::{audio::wav::PcmAudio, voice::Failure};

pub(crate) use groq::GroqTts;

pub(crate) struct Synthesis {
    pub audio: PcmAudio,
    pub wav_bytes: usize,
}

#[derive(Debug)]
pub(crate) struct SynthesisError {
    pub category: Failure,
    pub http_status: Option<u16>,
    pub response_bytes: Option<usize>,
}

impl From<Failure> for SynthesisError {
    fn from(category: Failure) -> Self {
        Self {
            category,
            http_status: None,
            response_bytes: None,
        }
    }
}

pub(crate) trait TtsProvider {
    fn synthesize(
        &self,
        text: &str,
    ) -> impl Future<Output = Result<Synthesis, SynthesisError>> + Send;
}
