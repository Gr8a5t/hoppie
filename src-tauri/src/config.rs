pub const DEFAULT_HOTKEY: &str = "Ctrl+Space";

pub const WAKE_WORD_ENABLED: bool = false;
pub const VISION_ENABLED: bool = false;
pub const MCP_ENABLED: bool = false;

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
