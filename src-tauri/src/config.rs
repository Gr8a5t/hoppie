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

    pub fn enabled() -> bool {
        std::env::var_os("HOPPIE_FAKE_VOICE").is_some_and(|value| value == "1")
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
