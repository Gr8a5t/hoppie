#[cfg(target_os = "linux")]
use crate::voice::{CancelToken, Event};

#[cfg(target_os = "linux")]
pub(crate) trait TtsProvider {
    fn speak(&self, reply: &str, cancel: &CancelToken) -> Result<(), Event>;
}
