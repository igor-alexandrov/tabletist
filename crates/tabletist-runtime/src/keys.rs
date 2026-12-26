//! What programs may read of one Redis connection: which keys, by their
//! literal prefixes, whether their values too, and how much work a call
//! may take. It is a grant of its own beside [`crate::access::AgentAccess`]
//! and never made from one, nor one from it: a connection that lets
//! programs read keys lets them run no SQL, and the other way round.
//!
//! The person's ask, the approval and each administrator's rule are put
//! together by [`KeysAllowed::meet`], which only ever takes away.

use serde::{Deserialize, Serialize};
use tabletist_db::redis::scope::Prefixes;

/// What programs get of the keys they may reach, the least first.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum KeysAccess {
    /// Programs do not see the connection at all.
    #[default]
    Off,
    /// The names of keys, their types, lengths and expiry.
    Names,
    /// Those, and bounded previews of their values.
    Values,
}

impl KeysAccess {
    /// Whether it lets programs no further than `other` does.
    pub fn within(self, other: Self) -> bool {
        self <= other
    }

    /// The word a file keeps it as.
    pub fn key(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Names => "names",
            Self::Values => "values",
        }
    }
}

/// How much one call may take.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeysLimits {
    /// Keys a page of a listing gives.
    pub keys: u32,
    /// Elements of a value's preview.
    pub elements: u32,
    /// Bytes of a value's preview.
    pub bytes: u32,
    /// Steps of `SCAN` a call takes.
    pub steps: u32,
    pub timeout_secs: u32,
}

/// The most of each limit; the least is 1.
pub const MOST: KeysLimits = KeysLimits {
    keys: 1_000,
    elements: 500,
    bytes: 128 * 1024,
    steps: 1_000,
    timeout_secs: crate::access::MAX_AGENT_TIMEOUT_SECS,
};

impl Default for KeysLimits {
    fn default() -> Self {
        Self {
            keys: 100,
            elements: 50,
            bytes: 16 * 1024,
            steps: 100,
            timeout_secs: 10,
        }
    }
}

impl KeysLimits {
    /// Each limit with the name the files give it.
    fn named(self) -> [(&'static str, u32); 5] {
        let Self {
            keys,
            elements,
            bytes,
            steps,
            timeout_secs,
        } = self;
        [
            ("keys", keys),
            ("elements", elements),
            ("bytes", bytes),
            ("steps", steps),
            ("timeout_secs", timeout_secs),
        ]
    }

    /// Which limit is out of its range, in words for the file that has it.
    pub fn check(self) -> Result<(), String> {
        for ((name, value), (_, most)) in self.named().into_iter().zip(MOST.named()) {
            if !(1..=most).contains(&value) {
                return Err(format!("`{name}` is from 1 to {most}"));
            }
        }
        Ok(())
    }

    /// The least of both.
    pub fn least(self, other: Self) -> Self {
        Self {
            keys: self.keys.min(other.keys),
            elements: self.elements.min(other.elements),
            bytes: self.bytes.min(other.bytes),
            steps: self.steps.min(other.steps),
            timeout_secs: self.timeout_secs.min(other.timeout_secs),
        }
    }

    fn within(self, other: Self) -> bool {
        self.least(other) == self
    }
}

/// What programs may read of one Redis connection.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeysAllowed {
    pub access: KeysAccess,
    /// None authorizes no key, whatever the access is.
    pub prefixes: Prefixes,
    pub limits: KeysLimits,
}

impl KeysAllowed {
    /// Whether it gives programs anything.
    pub fn gives(&self) -> bool {
        match self.access {
            KeysAccess::Off => false,
            KeysAccess::Names | KeysAccess::Values => !self.prefixes.is_empty(),
        }
    }

    /// The least of both; `None` where that gives nothing, or where the
    /// two have more prefixes in common than a list holds.
    pub fn meet(&self, other: &Self) -> Option<Self> {
        let both = Self {
            access: self.access.min(other.access),
            prefixes: self.prefixes.meet(&other.prefixes)?,
            limits: self.limits.least(other.limits),
        };
        both.gives().then_some(both)
    }

    /// Whether it gives nothing that `other` does not.
    pub fn within(&self, other: &Self) -> bool {
        !self.gives()
            || self.access.within(other.access)
                && self.prefixes.within(&other.prefixes)
                && self.limits.within(other.limits)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tabletist_db::redis::scope::Prefix;

    fn allowed(access: KeysAccess, prefixes: &[&str], limits: KeysLimits) -> KeysAllowed {
        let prefixes = prefixes
            .iter()
            .map(|prefix| Prefix::new(prefix.as_bytes().to_vec()).unwrap())
            .collect();
        KeysAllowed {
            access,
            prefixes: Prefixes::new(prefixes).unwrap(),
            limits,
        }
    }

    #[test]
    fn the_least_of_two_is_taken_part_by_part() {
        let one = allowed(
            KeysAccess::Values,
            &["session:", "cart:9"],
            KeysLimits {
                keys: 10,
                elements: 500,
                bytes: 100,
                steps: 900,
                timeout_secs: 5,
            },
        );
        let other = allowed(
            KeysAccess::Names,
            &["session:a", "cart:", "tags:"],
            KeysLimits {
                keys: 20,
                elements: 2,
                bytes: 200,
                steps: 3,
                timeout_secs: 60,
            },
        );
        let both = one.meet(&other).unwrap();
        assert_eq!(
            both,
            allowed(
                KeysAccess::Names,
                &["cart:9", "session:a"],
                KeysLimits {
                    keys: 10,
                    elements: 2,
                    bytes: 100,
                    steps: 3,
                    timeout_secs: 5,
                }
            )
        );
        assert_eq!(other.meet(&one), Some(both.clone()));
        assert!(both.within(&one) && both.within(&other));
        assert!(!one.within(&other) && !other.within(&one));
        assert_eq!(both.meet(&both), Some(both));
    }

    #[test]
    fn what_gives_nothing_is_none() {
        let limits = KeysLimits::default();
        let on = allowed(KeysAccess::Values, &["a"], limits);
        for nothing in [
            KeysAllowed::default(),
            allowed(KeysAccess::Off, &["a"], limits),
            allowed(KeysAccess::Values, &[], limits),
            allowed(KeysAccess::Values, &["b"], limits),
        ] {
            assert_eq!(on.meet(&nothing), None, "{nothing:?}");
            assert_eq!(nothing.meet(&on), None, "{nothing:?}");
        }
        assert!(!KeysAllowed::default().gives());
        assert!(KeysAllowed::default().within(&KeysAllowed::default()));
    }

    #[test]
    fn a_limit_out_of_its_range_is_refused() {
        assert!(KeysLimits::default().check().is_ok());
        assert!(MOST.check().is_ok());
        type Set = fn(&mut KeysLimits, u32);
        let each: [(&str, u32, Set); 5] = [
            ("keys", MOST.keys, |limits, to| limits.keys = to),
            ("elements", MOST.elements, |limits, to| limits.elements = to),
            ("bytes", MOST.bytes, |limits, to| limits.bytes = to),
            ("steps", MOST.steps, |limits, to| limits.steps = to),
            ("timeout_secs", MOST.timeout_secs, |limits, to| {
                limits.timeout_secs = to;
            }),
        ];
        for (name, most, set) in each {
            for wrong in [0, most + 1] {
                let mut limits = KeysLimits::default();
                set(&mut limits, wrong);
                assert!(limits.check().unwrap_err().contains(name));
                // One limit higher is not within, whatever the rest are.
                if wrong > most {
                    let lower = allowed(KeysAccess::Names, &["a"], KeysLimits::default());
                    let higher = allowed(KeysAccess::Names, &["a"], limits);
                    assert!(lower.within(&higher) && !higher.within(&lower));
                }
            }
        }
    }
}
