pub const DEFAULT_HOTKEY: &str = "Ctrl+Alt+H";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BubbleCorner {
    TopRight,
    TopLeft,
    BottomRight,
    BottomLeft,
}

pub const DEFAULT_BUBBLE_CORNER: BubbleCorner = BubbleCorner::TopRight;
/// Distance from the edges of the monitor's work area, in logical pixels.
pub const BUBBLE_MARGIN_PX: f64 = 24.0;

pub const WAKE_WORD_ENABLED: bool = false;
pub const VISION_ENABLED: bool = false;
pub const MCP_ENABLED: bool = false;

#[cfg(target_os = "linux")]
pub(crate) mod fake_voice {
    use std::time::Duration;

    pub const LISTENING_CAP: Duration = Duration::from_millis(2500);
    pub const STT_DELAY: Duration = Duration::from_millis(600);
    pub const LLM_DELAY: Duration = Duration::from_millis(900);
    pub const TTS_MS_PER_WORD: u64 = 250;
    pub const AUTO_CLOSE_DELAY: Duration = Duration::from_millis(3000);
    pub const ERROR_DISPLAY_DURATION: Duration = Duration::from_secs(2);

    pub fn enabled() -> bool {
        std::env::var_os("HOPPIE_FAKE_VOICE").is_some_and(|value| value == "1")
    }
}

#[cfg(target_os = "linux")]
pub(crate) mod microphone {
    use std::time::Duration;

    pub const SAMPLE_RATE: usize = 16_000;
    pub const FRAME_MS: usize = 20;
    pub const CALIBRATION: Duration = Duration::from_millis(300);
    pub const SILENCE: Duration = Duration::from_millis(1000);
    pub const NO_SPEECH_TIMEOUT: Duration = Duration::from_secs(4);
    pub const RECORDING_CAP: Duration = Duration::from_secs(30);
    pub const UI_READY_TIMEOUT: Duration = Duration::from_secs(4);
    pub const MIN_RMS: u64 = 256;
    pub const NOISE_MULTIPLIER: u64 = 3;
    pub const MIN_EARLY_STOP_VOICED_FRAMES: usize = 5;
    pub const SATURATION_WINDOW: Duration = Duration::from_secs(1);
    pub const CLIPPED_SAMPLE_LEVEL: u16 = 32_000;
    pub const SATURATION_PERCENT: usize = 20;
    pub const RECORDER_FALLBACK_WINDOW: Duration = Duration::from_millis(500);
    pub const RECORDER_STOP_TIMEOUT: Duration = Duration::from_millis(250);

    pub fn enabled() -> bool {
        std::env::var_os("HOPPIE_REAL_MIC").is_some_and(|value| value == "1")
    }
}

#[cfg(target_os = "linux")]
pub(crate) mod groq_stt {
    use std::time::Duration;

    pub const API_KEY_ENV: &str = "GROQ_API_KEY";
    pub const ENDPOINT: &str = "https://api.groq.com/openai/v1/audio/transcriptions";
    pub const MODEL: &str = "whisper-large-v3-turbo";
    pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
    pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);

    pub fn enabled() -> bool {
        std::env::var_os("HOPPIE_GROQ_STT").is_some_and(|value| value == "1")
    }

    #[cfg(debug_assertions)]
    pub fn show_transcript() -> bool {
        std::env::var_os("HOPPIE_SHOW_TRANSCRIPT").is_some_and(|value| value == "1")
    }
}

#[cfg(target_os = "linux")]
pub(crate) mod llm {
    use std::time::Duration;

    pub const BASE_URL: &str = "https://integrate.api.nvidia.com/v1";
    pub const MODEL: &str = "nvidia/nemotron-3.5-bolt-e4b";
    pub const API_KEY_ENV: &str = "LLM_API_KEY";
    pub const THINKING_ENABLED: bool = false;
    pub const HISTORY_TURNS: usize = 6;
    pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
    pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

    pub fn enabled() -> bool {
        std::env::var_os("HOPPIE_REAL_LLM").is_some_and(|value| value == "1")
    }
}

#[cfg(target_os = "linux")]
pub(crate) mod groq_tts {
    use std::time::Duration;

    pub const ENDPOINT: &str = "https://api.groq.com/openai/v1/audio/speech";
    pub const MODEL: &str = "canopylabs/orpheus-v1-english";
    pub const VOICE: &str = "hannah";
    pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
    pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
    pub const CHUNK_CHARS: usize = 200;
    pub const FIRST_CHUNK_MIN_CHARS: usize = 60;
    pub const REPLY_CHARS: usize = 600;
    pub const MAX_IN_FLIGHT: usize = 2;
    pub const PLAYER_LATENCY_MS: u64 = 50;
    pub const PLAYER_STALL_TIMEOUT: Duration = Duration::from_secs(5);

    pub fn enabled() -> bool {
        std::env::var_os("HOPPIE_REAL_TTS").is_some_and(|value| value == "1")
    }
}

pub struct FeatureFlags {
    pub wake_word: bool,
    pub vision: bool,
    pub mcp: bool,
    pub proactive: bool,
    pub debug_logging: bool,
}

impl Default for FeatureFlags {
    fn default() -> Self {
        Self {
            wake_word: WAKE_WORD_ENABLED,
            vision: VISION_ENABLED,
            mcp: MCP_ENABLED,
            proactive: false,
            debug_logging: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::FeatureFlags;

    #[test]
    fn all_feature_flags_default_to_false() {
        let FeatureFlags {
            wake_word,
            vision,
            mcp,
            proactive,
            debug_logging,
        } = FeatureFlags::default();

        assert!(!wake_word);
        assert!(!vision);
        assert!(!mcp);
        assert!(!proactive);
        assert!(!debug_logging);
    }
}
