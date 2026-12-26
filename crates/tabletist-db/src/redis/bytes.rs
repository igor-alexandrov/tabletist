//! A key, a field or a value as a program is told it: text where it is
//! UTF-8, base64 where it is not, so that every byte can be given back.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};

/// Bytes, written in the one spelling they have.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum KeyBytes {
    Text(String),
    Base64(String),
}

/// Without what they are.
impl std::fmt::Debug for KeyBytes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Text(_) => "KeyBytes(text)",
            Self::Base64(_) => "KeyBytes(base64)",
        })
    }
}

impl KeyBytes {
    /// The bytes `written` is the base64 of, text or not, in their one
    /// spelling; `None` where it does not read.
    pub fn from_base64(written: &str) -> Option<Self> {
        STANDARD.decode(written).ok().map(|bytes| Self::of(&bytes))
    }

    pub fn of(bytes: &[u8]) -> Self {
        match std::str::from_utf8(bytes) {
            Ok(text) => Self::Text(text.to_owned()),
            Err(_) => Self::Base64(STANDARD.encode(bytes)),
        }
    }

    /// The bytes; `None` where its base64 does not read, or is of text,
    /// which is written as text.
    pub fn read(&self) -> Option<Vec<u8>> {
        match self {
            Self::Text(text) => Some(text.clone().into_bytes()),
            Self::Base64(written) => STANDARD
                .decode(written)
                .ok()
                .filter(|bytes| std::str::from_utf8(bytes).is_err()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_run_of_bytes_has_one_spelling() {
        for (bytes, written) in [
            (b"session:1".as_slice(), r#"{"text":"session:1"}"#),
            ("книга".as_bytes(), r#"{"text":"книга"}"#),
            (b"\0", "{\"text\":\"\\u0000\"}"),
            (b"", r#"{"text":""}"#),
            (b"\xff\0", r#"{"base64":"/wA="}"#),
        ] {
            let key = KeyBytes::of(bytes);
            assert_eq!(serde_json::to_string(&key).unwrap(), written);
            assert_eq!(serde_json::from_str::<KeyBytes>(written).unwrap(), key);
            assert_eq!(key.read().unwrap(), bytes);
        }
        // Given as base64, text is its text.
        assert_eq!(
            KeyBytes::from_base64("c2Vzc2lvbjox"),
            Some(KeyBytes::Text("session:1".into()))
        );
        assert_eq!(
            KeyBytes::from_base64("/wA="),
            Some(KeyBytes::Base64("/wA=".into()))
        );
        assert_eq!(KeyBytes::from_base64("*"), None);
        assert!(!format!("{:?}", KeyBytes::of(b"PRIVATE")).contains("PRIVATE"));
        // `session:1` as base64, and what is no base64.
        for refused in ["c2Vzc2lvbjox", "", "*", "/wA"] {
            assert_eq!(KeyBytes::Base64(refused.into()).read(), None, "{refused}");
        }
        for wrong in [
            r#"{"text":"a","base64":"/wA="}"#,
            r#"{"bytes":"a"}"#,
            r#""a""#,
        ] {
            assert!(serde_json::from_str::<KeyBytes>(wrong).is_err(), "{wrong}");
        }
    }
}
