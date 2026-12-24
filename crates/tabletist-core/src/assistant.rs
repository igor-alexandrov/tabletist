//! The AI assistant: what the app sends to a provider and reads back.

pub mod ask;
pub mod context;
pub mod knowledge;
pub mod payload;
pub mod provider;
pub mod readings;

/// The model asked when the settings name none.
pub const DEFAULT_MODEL: &str = "claude-opus-5-5";

/// The keyring account of the provider's API key. One for the app, not
/// one per connection.
pub const KEY_ACCOUNT: &str = "assistant/anthropic/api-key";

/// What a saved key shows as: its last four characters, and nothing of a
/// key too short to hide.
pub fn hint_of(key: &str) -> String {
    let count = key.chars().count();
    if count < 12 {
        return String::new();
    }
    key.chars().skip(count - 4).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_shows_as_its_last_four_and_a_short_one_as_nothing() {
        assert_eq!(hint_of("sk-ant-api03-abcdef4f2a"), "4f2a");
        assert_eq!(hint_of("short"), "");
    }
}
