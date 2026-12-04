#[cfg(target_os = "linux")]
use crate::voice::{CancelToken, Event};

#[cfg(target_os = "linux")]
pub(crate) trait SttProvider {
    fn transcribe(&self, cancel: &CancelToken) -> Result<String, Event>;
}
