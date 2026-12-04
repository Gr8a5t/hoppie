use std::time::Duration;

use crate::{
    config::fake_voice::{LLM_DELAY, STT_DELAY, TTS_MS_PER_WORD},
    providers::{llm::LlmProvider, stt::SttProvider, tts::TtsProvider},
};

use super::{CancelToken, Event};

pub(super) struct FakeStt;

impl SttProvider for FakeStt {
    fn transcribe(&self, cancel: &CancelToken) -> Result<String, Event> {
        cancel.wait(STT_DELAY)?;
        Ok("When is my next lecture?".into())
    }
}

pub(super) struct FakeLlm;

impl LlmProvider for FakeLlm {
    fn reply(&self, _transcript: &str, cancel: &CancelToken) -> Result<String, Event> {
        cancel.wait(LLM_DELAY)?;
        Ok("Your next lecture starts at nine, so you have time to review your notes. \
            Check the course page for the room number, then give yourself a few minutes to walk there. \
            You can save the longer reading for after class this morning.".into())
    }
}

pub(super) struct FakeTts;

impl TtsProvider for FakeTts {
    fn speak(&self, reply: &str, cancel: &CancelToken) -> Result<(), Event> {
        let words = reply.split_whitespace().count() as u64;
        cancel.wait(Duration::from_millis(TTS_MS_PER_WORD.saturating_mul(words)))
    }
}
