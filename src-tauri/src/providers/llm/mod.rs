#[cfg(target_os = "linux")]
use crate::voice::{CancelToken, Event};

#[cfg(target_os = "linux")]
pub(crate) trait LlmProvider {
    fn reply(&self, transcript: &str, cancel: &CancelToken) -> Result<String, Event>;
}
