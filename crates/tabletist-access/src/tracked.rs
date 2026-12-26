//! Calls a command line can point the person to: a reference of a call's
//! own, the label of the investigation it belongs to, and what a later
//! replay of it needs to know.
//!
//! None of it is a credential. A reference is looked up only by the app,
//! for the person; no request reads one back. A label is the caller's own
//! word: it is no part of a session's identity and of no check
//! (`docs/superpowers/specs/2026-12-25-agent-investigations-design.md`).

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use serde::{Deserialize, Deserializer, Serialize};
use tokio::sync::{RwLock, RwLockReadGuard};

use crate::log::Entry;
use crate::operations::Asked;
use crate::wire::Values;

/// A call's reference: `call_` and the 32 hex digits of a random (v4)
/// uuid, new for each call. It says nothing of the call.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(transparent)]
pub struct Reference(String);

const REFERENCE_PREFIX: &str = "call_";
const REFERENCE_DIGITS: usize = 32;

impl Reference {
    /// A new reference.
    pub fn new() -> Self {
        Self(format!(
            "{REFERENCE_PREFIX}{}",
            uuid::Uuid::new_v4().simple()
        ))
    }

    /// `text` as a reference, where it is one in the form
    /// [`Reference::new`] makes: anything else is no call's, and is never
    /// looked up.
    pub fn parse(text: &str) -> Option<Self> {
        let digits = text.strip_prefix(REFERENCE_PREFIX)?;
        let hex = digits.len() == REFERENCE_DIGITS
            && digits
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
        hex.then(|| Self(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Default for Reference {
    fn default() -> Self {
        Self::new()
    }
}

/// Its first digits only: enough to tell two apart in a diagnostic.
impl fmt::Debug for Reference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let shown = self
            .0
            .get(..REFERENCE_PREFIX.len() + 8)
            .unwrap_or(REFERENCE_PREFIX);
        write!(f, "Reference({shown}…)")
    }
}

impl<'de> Deserialize<'de> for Reference {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse(&text).ok_or_else(|| serde::de::Error::custom("not a call's reference"))
    }
}

/// The most characters of an investigation's label.
pub const MAX_INVESTIGATION_CHARS: usize = 64;

/// The label a caller gives the calls of one investigation: ASCII letters,
/// digits, `.`, `_` and `-`, a letter or a digit first. Two callers may
/// give the same one, and it opens nothing to either.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(transparent)]
pub struct Investigation(String);

impl Investigation {
    /// `text` as a label, where it is one.
    pub fn parse(text: &str) -> Option<Self> {
        let first = text.bytes().next()?.is_ascii_alphanumeric();
        let label = first
            && text.len() <= MAX_INVESTIGATION_CHARS
            && text
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'));
        label.then(|| Self(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Without the label: it is the caller's text, which only the log of calls
/// keeps.
impl fmt::Debug for Investigation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Investigation(…)")
    }
}

impl<'de> Deserialize<'de> for Investigation {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse(&text).ok_or_else(|| serde::de::Error::custom("not an investigation's label"))
    }
}

/// What the log keeps of a tracked call beside the call itself: nothing
/// for any other.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct Tracking {
    pub reference: Option<String>,
    pub investigation: Option<String>,
    /// What a replay needs, as [`Sealed::replay`] or [`withheld`] writes
    /// it. Private to a replay: read with one call by its reference alone
    /// ([`crate::Log::by_reference`]), never with a page.
    pub replay: Option<String>,
    /// [`Sealed::seal`]. Read as `replay` is.
    pub seal: Option<String>,
}

impl Tracking {
    /// Whether the call was tracked at all.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// Whether each part is there, and none of what it is.
impl fmt::Debug for Tracking {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Tracking")
            .field("reference", &self.reference.is_some())
            .field("investigation", &self.investigation.is_some())
            .field("replay", &self.replay.is_some())
            .field("seal", &self.seal.is_some())
            .finish()
    }
}

/// What a read that answered ran against, and what it was asked: what a
/// replay of it is held to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pins {
    /// The digest of where its connection reached
    /// ([`crate::Listed::target`]).
    pub target: Option<String>,
    /// What its unqualified names resolved against
    /// ([`crate::Session::schema_context`]).
    pub schema: Option<String>,
    pub asked: Asked,
    /// A published run's values, which its entry in the log never has. A
    /// query's are in its entry, and are not said here again.
    pub values: Option<Values>,
}

/// What a replay is held to: where the call it runs again was answered,
/// and against what. It answers there or not at all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldTo {
    /// The connection's id: its name may be another's by now.
    pub connection: String,
    /// [`Pins::target`].
    pub target: String,
    /// [`Pins::schema`].
    pub schema: String,
}

/// What was no longer as a replay is held to: nothing was read then.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Moved {
    /// The connection reaches another place, or its name is another's.
    Target,
    /// Its unqualified names would resolve against something else.
    Schema,
}

/// A call to run again, for the person: a read, and nothing else.
#[derive(Clone, PartialEq)]
pub struct Replay {
    /// Of the call that is run again.
    pub reference: Reference,
    /// A [`crate::wire::Request::Query`] or a [`crate::wire::Request::Run`].
    pub request: crate::wire::Request,
    pub held: HeldTo,
}

/// Its reference alone: the request is the caller's SQL and values.
impl fmt::Debug for Replay {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Replay")
            .field("reference", &self.reference)
            .finish_non_exhaustive()
    }
}

/// What a replay came to.
pub struct Replayed {
    pub answer: Result<crate::wire::Response, crate::Refused>,
    /// Why it was refused, where it was not held to.
    pub moved: Option<Moved>,
    /// Whether the log has it.
    pub logged: bool,
}

/// How it ended, and nothing it answered.
impl fmt::Debug for Replayed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Replayed")
            .field("code", &self.answer.as_ref().err().map(|no| no.code))
            .field("moved", &self.moved)
            .field("logged", &self.logged)
            .finish()
    }
}

/// Why a call that answered is not kept so that it can be replayed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Withheld {
    /// A published run whose caller asked for no reference: its values are
    /// not kept.
    NotAsked,
    /// The owner has not allowed a published run's values to be kept.
    NotAllowed,
    /// There is no key to seal it with: no keyring, or one that refuses.
    NoKey,
    /// Its values were more than the log keeps of a call.
    Cut,
    /// It is not known where its connection reached.
    Target,
    /// It is not known what its unqualified names resolved against.
    Schema,
}

/// [`Tracking::replay`] of a call that cannot be replayed, and why.
pub fn withheld(why: Withheld) -> String {
    serde_json::json!({ "v": 1, "withheld": why }).to_string()
}

/// The owner's word on whether a published run's values may be kept, as it
/// is now. A clone is the same word.
///
/// It counts its changes, from off: an odd count is on. The lock orders a
/// change against the log's commits: a commit of values holds the word as it
/// is ([`Permit::hold`]), and a change waits for the commits under way and
/// for nothing else.
#[derive(Debug, Clone, Default)]
pub struct Consent(Arc<RwLock<u64>>);

impl Consent {
    pub fn new(given: bool) -> Self {
        Self(Arc::new(RwLock::new(u64::from(given))))
    }

    /// Gives it or takes it back. The same word again changes nothing. Once
    /// this is done, nothing is committed by a consent from before it.
    pub async fn set(&self, given: bool) {
        let mut count = self.0.write().await;
        if on(*count) != given {
            *count += 1;
        }
    }

    pub async fn given(&self) -> bool {
        on(*self.0.read().await)
    }

    /// What one call keeps its values by, where it is given now.
    pub async fn permit(&self) -> Option<Permit> {
        let at = *self.0.read().await;
        on(at).then(|| Permit {
            consent: self.clone(),
            at,
        })
    }
}

fn on(count: u64) -> bool {
    count % 2 == 1
}

/// The consent one call's values are kept by. Taken back once it is gone
/// for good, whether or not the owner gives it again.
#[derive(Debug, Clone)]
pub struct Permit {
    consent: Consent,
    at: u64,
}

impl Permit {
    /// Keeps the consent from changing until this is dropped, where the
    /// permit stands. `None` where it ended, and also where a change is on
    /// its way: it never waits. To be held only for as long as a commit
    /// takes.
    pub fn hold(&self) -> Option<RwLockReadGuard<'_, u64>> {
        let count = self.consent.0.try_read().ok()?;
        (*count == self.at).then_some(count)
    }
}

/// What a [`Sealer`] made of a call: what a replay needs, and the seal
/// over it and the call's entry.
#[derive(Clone)]
pub struct Sealed {
    pub replay: String,
    pub seal: String,
    /// What `replay` holds a published run's values by: the log keeps
    /// neither of the two unless it holds until they are committed.
    pub permit: Option<Permit>,
}

/// A call the service has just answered, as its entry will be written.
/// Only the service makes one, and never from an entry read back from the
/// log: a row someone wrote into the file cannot be brought here to be
/// sealed.
#[derive(Clone, Copy)]
pub struct Answered<'a> {
    entry: &'a Entry,
    pins: &'a Pins,
}

impl<'a> Answered<'a> {
    pub(crate) fn new(entry: &'a Entry, pins: &'a Pins) -> Self {
        Self { entry, pins }
    }

    /// Its entry, without a replay's part and without a seal.
    pub fn entry(&self) -> &'a Entry {
        self.entry
    }

    pub fn pins(&self) -> &'a Pins {
        self.pins
    }
}

/// What seals a call: the app's, which has the key. This crate has none.
pub trait Sealer: Send + Sync {
    /// The seal of `call`, or why there is none.
    fn seal<'a>(
        &'a self,
        call: Answered<'a>,
    ) -> Pin<Box<dyn Future<Output = Result<Sealed, Withheld>> + Send + 'a>>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reference_is_random_and_read_strictly() {
        let one = Reference::new();
        assert_ne!(one, Reference::new());
        assert_eq!(Reference::parse(one.as_str()), Some(one.clone()));
        let digits = "0123456789abcdef0123456789abcdef";
        assert!(Reference::parse(&format!("call_{digits}")).is_some());
        for odd in [
            digits.to_owned(),
            format!("prop_{digits}"),
            format!("CALL_{digits}"),
            format!("call_{}", digits.to_uppercase()),
            format!("call_{}", &digits[1..]),
            format!("call_{digits}0"),
            format!(" call_{digits}"),
            format!("call_{digits}\n"),
            String::new(),
        ] {
            assert_eq!(Reference::parse(&odd), None, "{odd:?}");
            let json = serde_json::to_string(&odd).unwrap();
            assert!(serde_json::from_str::<Reference>(&json).is_err(), "{odd:?}");
        }
        // Not whole in a diagnostic.
        let shown = format!("{one:?}");
        assert!(!shown.contains(one.as_str()), "{shown}");
    }

    #[test]
    fn a_label_is_short_ascii_and_nothing_else() {
        for label in ["renewal-check", "a", "7", "Q3.2026_eu", &"x".repeat(64)] {
            assert_eq!(
                Investigation::parse(label).as_ref().map(|l| l.as_str()),
                Some(label)
            );
        }
        for odd in [
            "",
            &"x".repeat(65),
            "renewal check",
            "renewal\ncheck",
            "renewal\u{202E}check",
            "r\u{0435}newal",
            ".hidden",
            "-flag",
            "_x",
            "a/b",
            "a;b",
        ] {
            assert_eq!(Investigation::parse(odd), None, "{odd:?}");
            let json = serde_json::to_string(odd).unwrap();
            assert!(serde_json::from_str::<Investigation>(&json).is_err());
        }
        let shown = format!("{:?}", Investigation::parse("renewal-check"));
        assert!(!shown.contains("renewal"), "{shown}");
    }

    #[tokio::test]
    async fn a_permit_ends_with_the_consent_it_was_given_by() {
        let consent = Consent::default();
        assert!(!consent.given().await && consent.permit().await.is_none());
        consent.set(true).await;
        let permit = consent.permit().await.unwrap();
        // The same word again is no change.
        consent.clone().set(true).await;
        assert!(consent.given().await && permit.hold().is_some());
        consent.set(false).await;
        assert!(!consent.given().await && permit.hold().is_none());
        consent.set(true).await;
        assert!(permit.hold().is_none(), "given again, and not to this call");
        assert!(consent.permit().await.unwrap().hold().is_some());
    }

    #[test]
    fn why_a_call_is_not_kept_is_a_word_of_a_closed_set() {
        assert_eq!(
            withheld(Withheld::NotAllowed),
            r#"{"v":1,"withheld":"not_allowed"}"#
        );
    }
}
