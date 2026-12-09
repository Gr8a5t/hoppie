#![cfg(target_os = "linux")]

mod openai;
mod sse;

use crate::voice::{CancelToken, Event};

pub(crate) use openai::OpenAiChat;

pub(crate) struct Exchange {
    pub user: String,
    pub assistant: String,
}

pub(crate) trait LlmProvider {
    fn reply(
        &self,
        transcript: &str,
        history: &[Exchange],
        cancel: &CancelToken,
        request_id: &str,
    ) -> Result<String, Event>;
}
