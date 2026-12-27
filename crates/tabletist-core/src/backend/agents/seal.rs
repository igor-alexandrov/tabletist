//! The seal of a tracked call: what makes a row of the log a call this
//! Tabletist answered, and not one somebody wrote into the file.
//!
//! The log is an ordinary file of the person's. A replay runs what a row
//! says, so a row is run only where its seal, an HMAC-SHA-256 over every
//! column, is the one a key in the OS keyring gives. The key is apart from
//! the endpoint's, which every command line reads, and it signs nothing
//! itself: one key is derived from it for each use.
//!
//! A published run's values are kept only where the owner has said so
//! (`mcp.keep_published_values`), and then encrypted, as part of the seal's
//! own column. The log keeps them in no other form, and opening them asks
//! the owner's setting again
//! (`docs/superpowers/specs/2026-12-25-agent-investigations-design.md`, §7).

use std::collections::BTreeMap;
use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use hmac::{KeyInit, Mac};
use ring::aead;
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use tabletist_access::tracked::{Answered, Consent, Pins, Sealed, Sealer, Tracking, Withheld};
use tabletist_access::wire::{Given, Values};
use tabletist_access::{Asked, Entry};

use crate::secrets::{Keyring, SecretString, calls_account};

type Hmac = hmac::Hmac<sha2::Sha256>;

/// How long a call that has its answer waits for the key: the keyring does
/// one job at a time, and one before may wait on the person.
const KEY_TIME: Duration = Duration::from_secs(3);

/// The version of what is kept, and of what is sealed.
const VERSION: u32 = 1;

/// What the seal is over, before its fields.
const DOMAIN: &[u8] = b"tabletist call of the log, version 1\n";

/// What seals the calls of one log, and opens them again.
pub struct CallSeal {
    keyring: Keyring,
    account: String,
    /// Whether the owner lets a published run's values be kept, as the
    /// setting says now.
    keep_values: Consent,
    /// Whether nobody is at the screen: a key is then made only where that
    /// can ask nothing.
    alone: bool,
    /// The keys, once the keyring gave theirs.
    keys: tokio::sync::Mutex<Option<Arc<Keys>>>,
}

/// One key for each use, derived from the one in the keyring.
struct Keys {
    seal: [u8; 32],
    target: [u8; 32],
    values: [u8; 32],
}

/// Why a row of the log is not a call that can be replayed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotOpened {
    /// It was never kept for a replay, and says why. The row's own word,
    /// under no seal: it can only say no.
    Withheld(Withheld),
    /// It has no seal, or the keyring gives no key to check it with.
    NoKey,
    /// It is not what was sealed: changed, moved, or written by another.
    Unverified,
    /// It holds a published run's values, and the owner does not let them
    /// be kept any more.
    NotAllowed,
}

/// A row that is the call it says it is, and what a replay is held to.
#[derive(Clone, PartialEq, Eq)]
pub struct OpenedCall {
    /// [`CallSeal::pin`] of where its connection reached.
    pub target: String,
    pub schema: String,
    pub asked: Asked,
    /// A published run's values.
    pub values: Option<Values>,
}

/// What [`Tracking::replay`] holds of a sealed call.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Kept {
    v: u32,
    /// [`CallSeal::pin`]: hosts and users are guessable, so not the digest.
    target: String,
    schema: String,
    rows: Option<u32>,
    timeout_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    bindings: Option<Bindings>,
}

/// A published run's values, encrypted: both as hex.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Bindings {
    nonce: String,
    sealed: String,
}

/// What it holds of a call that is not.
#[derive(Deserialize)]
struct NotKept {
    withheld: Withheld,
}

/// Makes the key of the log in `state` where the keyring has none, while a
/// person is there who has just been asked for the keyring: a service that
/// answers programs later cannot. Nothing waits for it.
pub(crate) fn make_key(keyring: &Keyring, state: &Path) {
    let made = SecretString(crate::endpoint::new_key());
    drop(keyring.read_quietly_or_write(&calls_account(state), made));
}

impl CallSeal {
    /// The seal of the log in the state directory `state`.
    pub fn new(keyring: Keyring, state: &Path, keep_values: Consent) -> Self {
        Self {
            keyring,
            account: calls_account(state),
            keep_values,
            alone: false,
            keys: tokio::sync::Mutex::new(None),
        }
    }

    /// The seal of a service with nobody at the screen, which never asks
    /// for anything. The Linux keyring takes no new entry in that way: there
    /// a window has made the key ([`make_key`]), or the calls are not
    /// sealed.
    #[cfg(any(unix, windows))]
    pub(crate) fn alone(self) -> Self {
        Self {
            alone: true,
            ..self
        }
    }

    /// The keys. With `make`, a key is made where the keyring says plainly
    /// that it has none; what it has that is no key is left alone. `None`
    /// where the keyring refuses, is locked or does not answer: it is read
    /// quietly, since nobody at the screen asked.
    ///
    /// [`KEY_TIME`] ends the wait and not the keyring's work: a key asked
    /// to be written may be written after the call it was for went
    /// unsealed. Nothing is kept here of that. The keyring does its jobs in
    /// order, so the next call's read comes after the write and finds that
    /// key, and no second one is made.
    async fn keys(&self, make: bool) -> Option<Arc<Keys>> {
        let reading = async {
            let mut kept = self.keys.lock().await;
            if let Some(keys) = &*kept {
                return Some(Arc::clone(keys));
            }
            let read = self.keyring.read_quietly(&self.account).wait();
            let secret = match read.await.ok()? {
                Some(secret) => secret,
                None if make => {
                    let made = SecretString(crate::endpoint::new_key());
                    // As the keyring has it: what came to be there in the
                    // meantime is the key, and is not written over.
                    let held = match self.alone {
                        true => self.keyring.read_or_write_quietly(&self.account, made),
                        false => self.keyring.read_quietly_or_write(&self.account, made),
                    };
                    held.wait().await.ok()??
                }
                None => return None,
            };
            let keys = Arc::new(Keys::of(&secret)?);
            *kept = Some(Arc::clone(&keys));
            Some(keys)
        };
        tokio::time::timeout(KEY_TIME, reading).await.ok()?
    }

    /// Seals `entry`, a call just answered with `pins`. A published run's
    /// values go by the owner's consent as it is before the keyring is
    /// waited for: taken back meanwhile, nothing of them is made. What is
    /// made goes with its permit, which the log holds as it commits.
    async fn sealed(&self, entry: &Entry, pins: &Pins) -> Result<Sealed, Withheld> {
        let target = pins.target.as_deref().ok_or(Withheld::Target)?;
        let schema = pins.schema.clone().ok_or(Withheld::Schema)?;
        let permit = match &pins.values {
            None => None,
            Some(_) => {
                let permit = self.keep_values.permit().await;
                Some(permit.ok_or(Withheld::NotAllowed)?)
            }
        };
        let keys = self.keys(true).await;
        if permit
            .as_ref()
            .is_some_and(|permit| permit.hold().is_none())
        {
            return Err(Withheld::NotAllowed);
        }
        let keys = keys.ok_or(Withheld::NoKey)?;
        let mut kept = Kept {
            v: VERSION,
            target: keys.pin(target),
            schema,
            rows: pins.asked.rows,
            timeout_ms: pins.asked.timeout_ms,
            bindings: None,
        };
        if let Some(values) = &pins.values {
            let bound = written(&kept).and_then(|kept| canonical(entry, &kept));
            kept.bindings = Some(
                bound
                    .and_then(|bound| keys.encrypt(values, &bound))
                    .ok_or(Withheld::NoKey)?,
            );
        }
        let replay = written(&kept).ok_or(Withheld::NoKey)?;
        let seal = canonical(entry, &replay).ok_or(Withheld::NoKey)?;
        Ok(Sealed {
            seal: hex(&tag(&keys.seal, &seal)),
            replay,
            permit,
        })
    }

    /// `entry`, a row read from the log, as the call it says it is, where
    /// its seal is this log's. A published run's values are given only
    /// while the owner lets them be kept.
    pub async fn open(&self, entry: &Entry) -> Result<OpenedCall, NotOpened> {
        let Tracking {
            replay: Some(replay),
            seal,
            ..
        } = &entry.tracking
        else {
            return Err(NotOpened::Unverified);
        };
        let Some(seal) = seal else {
            return Err(match serde_json::from_str::<NotKept>(replay) {
                Ok(not) => NotOpened::Withheld(not.withheld),
                Err(_) => NotOpened::Unverified,
            });
        };
        let keys = self.keys(false).await.ok_or(NotOpened::NoKey)?;
        let sealed = canonical(entry, replay).ok_or(NotOpened::Unverified)?;
        let given = unhex(seal).ok_or(NotOpened::Unverified)?;
        // In a time that does not say how much of it was right.
        mac(&keys.seal, &sealed)
            .verify_slice(&given)
            .map_err(|_| NotOpened::Unverified)?;
        // Read only now that it is known to be Tabletist's own.
        let mut kept: Kept = serde_json::from_str(replay).map_err(|_| NotOpened::Unverified)?;
        if kept.v != VERSION {
            return Err(NotOpened::Unverified);
        }
        let values = match kept.bindings.take() {
            None => None,
            Some(_) if !self.keep_values.given().await => {
                return Err(NotOpened::NotAllowed);
            }
            Some(bindings) => {
                let bound = written(&kept).and_then(|kept| canonical(entry, &kept));
                let values = bound.and_then(|bound| keys.decrypt(&bindings, &bound));
                Some(values.ok_or(NotOpened::Unverified)?)
            }
        };
        Ok(OpenedCall {
            target: kept.target,
            schema: kept.schema,
            asked: Asked {
                rows: kept.rows,
                timeout_ms: kept.timeout_ms,
            },
            values,
        })
    }

    /// What the log keeps for `target` ([`super::Agentable::target`]), to
    /// compare an opened call's with where its connection reaches now.
    pub async fn pin(&self, target: &str) -> Option<String> {
        Some(self.keys(false).await?.pin(target))
    }
}

impl Sealer for CallSeal {
    fn seal<'a>(
        &'a self,
        call: Answered<'a>,
    ) -> Pin<Box<dyn Future<Output = Result<Sealed, Withheld>> + Send + 'a>> {
        Box::pin(self.sealed(call.entry(), call.pins()))
    }
}

impl Keys {
    /// The keys of `secret`, where it is a key ([`crate::endpoint::new_key`]).
    fn of(secret: &str) -> Option<Self> {
        let key = unhex(secret).filter(|key| key.len() == 32)?;
        let derived = |name: &[u8]| tag(&key, name);
        Some(Self {
            seal: derived(b"tabletist call seal 1"),
            target: derived(b"tabletist call target 1"),
            values: derived(b"tabletist call values 1"),
        })
    }

    fn pin(&self, target: &str) -> String {
        hex(&tag(&self.target, target.as_bytes()))
    }

    fn cipher(&self) -> Option<aead::LessSafeKey> {
        aead::UnboundKey::new(&aead::AES_256_GCM, &self.values)
            .ok()
            .map(aead::LessSafeKey::new)
    }

    /// `values` encrypted under a new random nonce, for the row whose
    /// other fields are `bound` and for no other.
    fn encrypt(&self, values: &Values, bound: &[u8]) -> Option<Bindings> {
        let mut nonce = [0; aead::NONCE_LEN];
        SystemRandom::new().fill(&mut nonce).ok()?;
        let mut text = serde_json::to_vec(values).ok()?;
        self.cipher()?
            .seal_in_place_append_tag(
                aead::Nonce::assume_unique_for_key(nonce),
                aead::Aad::from(bound),
                &mut text,
            )
            .ok()?;
        Some(Bindings {
            nonce: hex(&nonce),
            sealed: hex(&text),
        })
    }

    fn decrypt(&self, bindings: &Bindings, bound: &[u8]) -> Option<Values> {
        let nonce: [u8; aead::NONCE_LEN] = unhex(&bindings.nonce)?.try_into().ok()?;
        let mut text = unhex(&bindings.sealed)?;
        let text = self
            .cipher()?
            .open_in_place(
                aead::Nonce::assume_unique_for_key(nonce),
                aead::Aad::from(bound),
                &mut text,
            )
            .ok()?;
        exact(text)
    }
}

/// A run's values from their JSON, every number the one that was written.
fn exact(text: &[u8]) -> Option<Values> {
    #[derive(Deserialize)]
    #[serde(rename_all = "snake_case")]
    enum Raw<'a> {
        Text(String),
        #[serde(borrow)]
        Json(&'a RawValue),
    }
    let raw: BTreeMap<String, Raw<'_>> = serde_json::from_slice(text).ok()?;
    raw.into_iter()
        .map(|(name, raw)| {
            let given = match raw {
                Raw::Text(text) => Given::Text(text),
                Raw::Json(raw) => Given::Json(exact_json(raw)?),
            };
            Some((name, given))
        })
        .collect::<Option<_>>()
        .map(Values)
}

/// A value from its JSON, a fraction read by Rust's own parser, which
/// gives back the very number its shortest form was written from.
pub(super) fn exact_json(raw: &RawValue) -> Option<serde_json::Value> {
    let value: serde_json::Value = serde_json::from_str(raw.get()).ok()?;
    Some(match value.is_f64() {
        true => serde_json::Number::from_f64(raw.get().parse().ok()?)?.into(),
        false => value,
    })
}

fn written(kept: &Kept) -> Option<String> {
    serde_json::to_string(kept).ok()
}

/// `entry` and `replay` as bytes no other entry has: each field with
/// whether it is there and how long it is before it. Every field is named,
/// so that one added to an entry does not compile here until it is sealed.
fn canonical(entry: &Entry, replay: &str) -> Option<Vec<u8>> {
    let Entry {
        at_ms,
        session,
        agent,
        project,
        transport,
        connection_id,
        connection,
        tool,
        sql,
        params,
        request,
        result,
        code,
        message,
        ran_as,
        rows,
        matched,
        columns,
        bytes,
        masked,
        took_ms,
        tracking:
            Tracking {
                reference,
                investigation,
                // The caller's: with or without a run's values.
                replay: _,
                // What this is for.
                seal: _,
            },
    } = entry;
    // Nothing is sealed without the reference it is found by.
    reference.as_ref()?;
    let mut whole = DOMAIN.to_vec();
    let mut text = |field: Option<&str>| match field {
        None => whole.push(0),
        Some(field) => {
            whole.push(1);
            whole.extend((field.len() as u64).to_be_bytes());
            whole.extend(field.as_bytes());
        }
    };
    text(reference.as_deref());
    text(investigation.as_deref());
    text(Some(replay));
    for field in [session, agent, transport, tool, result] {
        text(Some(field));
    }
    for field in [
        project,
        connection_id,
        connection,
        sql,
        params,
        request,
        code,
        message,
        ran_as,
        masked,
    ] {
        text(field.as_deref());
    }
    for number in [&Some(*at_ms), rows, matched, columns, bytes, took_ms] {
        match number {
            None => whole.push(0),
            Some(number) => {
                whole.push(1);
                whole.extend(number.to_be_bytes());
            }
        }
    }
    Some(whole)
}

fn mac(key: &[u8], over: &[u8]) -> Hmac {
    let mut mac = Hmac::new_from_slice(key).expect("HMAC takes a key of any length");
    mac.update(over);
    mac
}

fn tag(key: &[u8], over: &[u8]) -> [u8; 32] {
    mac(key, over).finalize().into_bytes().into()
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        })
}

/// Lowercase hex, as [`hex`] writes it, and nothing else.
fn unhex(text: &str) -> Option<Vec<u8>> {
    let digit = |byte: u8| match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    };
    let (pairs, rest) = text.as_bytes().as_chunks::<2>();
    if !rest.is_empty() {
        return None;
    }
    pairs
        .iter()
        .map(|[high, low]| Some(digit(*high)? << 4 | digit(*low)?))
        .collect()
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;

    use serde_json::json;

    use super::*;
    use crate::secrets::{SecretError, SecretStore};

    const STATE: &str = "/home/ada/.local/state/tabletist";

    fn seal(keyring: &Keyring, keep: bool) -> CallSeal {
        CallSeal::new(keyring.clone(), Path::new(STATE), Consent::new(keep))
    }

    /// A query's call, or a published run's, before it is sealed.
    fn call(run: bool) -> (Entry, Pins) {
        let entry = Entry {
            at_ms: 1_798_200_000_000,
            session: "5f0c".into(),
            agent: "tabletist CLI".into(),
            project: Some("bookshop".into()),
            transport: "cli".into(),
            connection_id: Some("shop".into()),
            connection: Some("Bookshop · dev".into()),
            tool: if run {
                "run_query_operation"
            } else {
                "run_query"
            }
            .into(),
            sql: (!run).then(|| "SELECT title FROM books WHERE id = ?".into()),
            params: (!run).then(|| "[7]".into()),
            request: run.then(|| r#"{"query":"by_email"}"#.into()),
            result: "ok".into(),
            code: None,
            message: None,
            ran_as: Some("read-only transaction".into()),
            rows: Some(1),
            matched: Some(1),
            columns: Some(1),
            bytes: Some(96),
            masked: None,
            took_ms: Some(4),
            tracking: Tracking {
                reference: Some(format!("call_{}", "0a".repeat(16))),
                investigation: Some("renewal-check".into()),
                replay: None,
                seal: None,
            },
        };
        let pins = Pins {
            target: Some("sha256:0123".into()),
            schema: Some(r#"["main"]"#.into()),
            asked: Asked {
                rows: Some(5),
                timeout_ms: None,
            },
            values: run.then(|| {
                Values(BTreeMap::from([
                    ("email".into(), Given::Text("ada@example.com".into())),
                    (
                        "limit".into(),
                        Given::Json(json!(9_100_000_000_000_000_004_i64)),
                    ),
                ]))
            }),
        };
        (entry, pins)
    }

    async fn sealed(seal: &CallSeal, run: bool) -> Entry {
        let (mut entry, pins) = call(run);
        let made = seal.sealed(&entry, &pins).await.unwrap();
        entry.tracking.replay = Some(made.replay);
        entry.tracking.seal = Some(made.seal);
        entry
    }

    #[tokio::test]
    async fn a_seal_holds_across_a_restart() {
        let keyring = Keyring::memory();
        let entry = sealed(&seal(&keyring, false), false).await;
        // Another start of Tabletist: the same keyring, nothing in memory.
        let again = seal(&keyring, false);
        let opened = again
            .open(&entry)
            .await
            .unwrap_or_else(|why| panic!("{why:?}"));
        assert_eq!(opened.asked.rows, Some(5));
        assert_eq!(opened.schema, r#"["main"]"#);
        assert!(opened.values.is_none());
        assert_eq!(again.pin("sha256:0123").await, Some(opened.target.clone()));
        assert_ne!(again.pin("sha256:0124").await, Some(opened.target));
        // The query and its values are in the row's own columns, and are
        // not written a second time; nor is the target as it is.
        let replay = entry.tracking.replay.unwrap();
        for private in ["SELECT", "books", "[7]", "0123"] {
            assert!(!replay.contains(private), "{replay}");
        }
    }

    #[tokio::test]
    async fn any_changed_field_breaks_the_seal() {
        let seal = seal(&Keyring::memory(), true);
        for run in [false, true] {
            let whole = sealed(&seal, run).await;
            assert!(seal.open(&whole).await.is_ok());
            type Change = fn(&mut Entry);
            let changes: [(&str, Change); 27] = [
                ("at_ms", |e| e.at_ms += 1),
                ("session", |e| e.session.push('x')),
                ("agent", |e| e.agent.push('x')),
                ("project", |e| e.project = None),
                ("transport", |e| e.transport = "stdio".into()),
                ("connection_id", |e| e.connection_id = Some("ledger".into())),
                ("connection", |e| e.connection = Some("Ledger".into())),
                ("tool", |e| e.tool = "describe_table".into()),
                ("sql", |e| e.sql = Some("SELECT * FROM customers".into())),
                ("params", |e| e.params = Some("[8]".into())),
                ("request", |e| e.request = Some("{}".into())),
                ("result", |e| e.result = "refused".into()),
                ("code, null against empty", |e| e.code = Some(String::new())),
                ("message", |e| e.message = Some(String::new())),
                ("ran_as", |e| e.ran_as = None),
                ("rows", |e| e.rows = Some(2)),
                ("matched", |e| e.matched = None),
                ("columns", |e| e.columns = Some(0)),
                ("bytes", |e| e.bytes = None),
                ("masked", |e| e.masked = Some("[]".into())),
                ("took_ms", |e| e.took_ms = Some(5)),
                ("reference", |e| {
                    e.tracking.reference = Some(format!("call_{}", "0b".repeat(16)));
                }),
                ("no reference", |e| e.tracking.reference = None),
                ("investigation", |e| e.tracking.investigation = None),
                ("replay", |e| {
                    let replay = e.tracking.replay.as_mut().unwrap();
                    *replay = replay.replace(r#""rows":5"#, r#""rows":6"#);
                }),
                ("seal", |e| {
                    let seal = e.tracking.seal.as_mut().unwrap();
                    let last = if seal.ends_with('0') { "1" } else { "0" };
                    seal.replace_range(63.., last);
                }),
                ("half a seal", |e| {
                    e.tracking.seal.as_mut().unwrap().truncate(32);
                }),
            ];
            for (field, change) in changes {
                let mut changed = whole.clone();
                change(&mut changed);
                assert_ne!(changed, whole, "{field}");
                assert_eq!(
                    seal.open(&changed).await.err(),
                    Some(NotOpened::Unverified),
                    "{field}"
                );
            }
            // Text moved over a border between two fields.
            let mut moved = whole.clone();
            moved.session.push('t');
            moved.agent.remove(0);
            assert_eq!(seal.open(&moved).await.err(), Some(NotOpened::Unverified));
            // And a row written by hand, sealed by nobody or by another.
            let mut by_hand = whole.clone();
            by_hand.tracking.seal = None;
            assert_eq!(seal.open(&by_hand).await.err(), Some(NotOpened::Unverified));
            let other = sealed(&super::tests::seal(&Keyring::memory(), true), run).await;
            assert_eq!(seal.open(&other).await.err(), Some(NotOpened::Unverified));
        }
    }

    /// A keyring that is locked, and one that has something else there.
    struct Refusing;

    impl SecretStore for Refusing {
        fn read(&mut self, _: &str) -> Result<Option<String>, SecretError> {
            panic!("a read that may ask the person");
        }
        fn read_quietly(&mut self, _: &str) -> Result<Option<String>, SecretError> {
            Err(SecretError::Locked)
        }
        fn write(&mut self, _: &str, _: &str) -> Result<(), SecretError> {
            panic!("a key written where it is not known that there is none");
        }
        fn delete(&mut self, _: &str) -> Result<(), SecretError> {
            panic!("nothing is deleted");
        }
    }

    #[tokio::test]
    async fn without_a_keyring_nothing_is_sealed() {
        let locked = seal(&Keyring::start(Refusing), true);
        for run in [false, true] {
            let (entry, pins) = call(run);
            assert_eq!(
                locked.sealed(&entry, &pins).await.err(),
                Some(Withheld::NoKey)
            );
        }
        // What was sealed while it was open is not verified, nor called
        // forged.
        let entry = sealed(&seal(&Keyring::memory(), true), false).await;
        assert_eq!(locked.open(&entry).await.err(), Some(NotOpened::NoKey));
        // What stands at its account and is no key is left there.
        let odd = Keyring::memory();
        let account = calls_account(Path::new(STATE));
        odd.write(&account, SecretString("not a key".into()))
            .wait()
            .await
            .unwrap();
        let (entry, pins) = call(false);
        assert_eq!(
            seal(&odd, true).sealed(&entry, &pins).await.err(),
            Some(Withheld::NoKey)
        );
        let left = odd.read(&account).wait().await.unwrap();
        assert_eq!(left.as_deref(), Some("not a key"));
        // Opening makes no key.
        let empty = Keyring::memory();
        let entry = sealed(&seal(&Keyring::memory(), true), false).await;
        assert_eq!(
            seal(&empty, true).open(&entry).await.err(),
            Some(NotOpened::NoKey)
        );
        assert_eq!(empty.read(&account).wait().await.unwrap(), None);
    }

    /// A Linux keyring: nothing new goes in without the person there.
    struct Attended(Option<String>);

    impl SecretStore for Attended {
        fn read(&mut self, _: &str) -> Result<Option<String>, SecretError> {
            panic!("a read that may ask the person");
        }
        fn read_quietly(&mut self, _: &str) -> Result<Option<String>, SecretError> {
            Ok(self.0.clone())
        }
        fn write(&mut self, _: &str, secret: &str) -> Result<(), SecretError> {
            self.0 = Some(secret.to_owned());
            Ok(())
        }
        fn write_quietly(&mut self, _: &str, _: &str) -> Result<(), SecretError> {
            Err(SecretError::Unavailable)
        }
        fn delete(&mut self, _: &str) -> Result<(), SecretError> {
            panic!("nothing is deleted");
        }
    }

    /// The service has no key until a window made it, and asks for none; and
    /// it makes one itself where that asks nothing.
    #[tokio::test]
    async fn with_nobody_there_a_key_is_made_only_where_that_asks_nothing() {
        let keyring = Keyring::start(Attended(None));
        let alone = seal(&keyring, false).alone();
        let (entry, pins) = call(false);
        let none = alone.sealed(&entry, &pins).await;
        assert_eq!(none.err(), Some(Withheld::NoKey));
        assert_eq!(keyring.read_quietly("any").wait().await.unwrap(), None);
        make_key(&keyring, Path::new(STATE));
        let made = keyring.read_quietly("any").wait().await.unwrap();
        assert!(made.is_some());
        let entry = sealed(&alone, false).await;
        assert!(seal(&keyring, false).open(&entry).await.is_ok());
        // Once: another start of a window leaves it.
        make_key(&keyring, Path::new(STATE));
        assert_eq!(keyring.read_quietly("any").wait().await.unwrap(), made);

        let quiet = Keyring::memory();
        let entry = sealed(&seal(&quiet, false).alone(), false).await;
        assert!(seal(&quiet, false).open(&entry).await.is_ok());
    }

    /// A keyring that takes until it is let go on to write.
    struct Late {
        held: Option<String>,
        go_on: std::sync::mpsc::Receiver<()>,
        writes: Arc<std::sync::atomic::AtomicUsize>,
    }

    impl SecretStore for Late {
        fn read(&mut self, _: &str) -> Result<Option<String>, SecretError> {
            Ok(self.held.clone())
        }
        fn write(&mut self, _: &str, secret: &str) -> Result<(), SecretError> {
            self.go_on.recv().unwrap();
            self.writes.fetch_add(1, Ordering::SeqCst);
            self.held = Some(secret.to_owned());
            Ok(())
        }
        fn delete(&mut self, _: &str) -> Result<(), SecretError> {
            panic!("nothing is deleted");
        }
    }

    /// The call does not wait for a write that takes long, and the next one
    /// seals with the key that write left, though it asked before it was
    /// done.
    #[tokio::test]
    async fn a_key_written_late_is_the_next_calls_key() {
        let (go_on, waits) = std::sync::mpsc::channel();
        let writes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let keyring = Keyring::start(Late {
            held: None,
            go_on: waits,
            writes: Arc::clone(&writes),
        });
        let late = seal(&keyring, false);
        let (entry, pins) = call(false);
        let bounded = tokio::time::timeout(KEY_TIME * 3, late.sealed(&entry, &pins));
        let unsealed = bounded.await.expect("the call waits for the keyring");
        assert_eq!(unsealed.err(), Some(Withheld::NoKey));
        assert_eq!(writes.load(Ordering::SeqCst), 0);
        let (next, ()) = tokio::join!(sealed(&late, false), async {
            tokio::time::sleep(Duration::from_millis(50)).await;
            go_on.send(()).unwrap();
        });
        assert_eq!(writes.load(Ordering::SeqCst), 1);
        // The key is the keyring's: another start opens the call with it.
        assert!(seal(&keyring, false).open(&next).await.is_ok());
    }

    /// A keyring that is given a key by another between two of our jobs.
    struct Raced(Option<String>);

    impl SecretStore for Raced {
        fn read(&mut self, _: &str) -> Result<Option<String>, SecretError> {
            let held = self.0.clone();
            self.0.get_or_insert("0a".repeat(32));
            Ok(held)
        }
        fn write(&mut self, _: &str, _: &str) -> Result<(), SecretError> {
            panic!("the other's key is written over");
        }
        fn delete(&mut self, _: &str) -> Result<(), SecretError> {
            panic!("nothing is deleted");
        }
    }

    #[tokio::test]
    async fn a_key_that_came_first_is_not_written_over() {
        let keyring = Keyring::start(Raced(None));
        let entry = sealed(&seal(&keyring, false), false).await;
        assert!(seal(&keyring, false).open(&entry).await.is_ok());
    }

    #[tokio::test]
    async fn the_key_is_not_the_endpoint_s() {
        let keyring = Keyring::memory();
        sealed(&seal(&keyring, false), false).await;
        let state = Path::new(STATE);
        let account = calls_account(state);
        assert_ne!(account, crate::secrets::approvals_account(state));
        assert_ne!(account, calls_account(Path::new("/tmp/portable/state")));
        let key = keyring.read(&account).wait().await.unwrap().unwrap();
        assert_eq!(key.len(), 64);
        // Made once, and used by every start after.
        sealed(&seal(&keyring, false), false).await;
        assert_eq!(
            keyring.read(&account).wait().await.unwrap(),
            Some(key.clone())
        );
        // It signs nothing itself, and no two uses share a key.
        let keys = Keys::of(&key).unwrap();
        let raw = unhex(&key).unwrap();
        let all = [&raw[..], &keys.seal, &keys.target, &keys.values];
        for (n, one) in all.iter().enumerate() {
            assert!(all.iter().skip(n + 1).all(|other| one != other));
        }
    }

    #[tokio::test]
    async fn published_values_are_kept_encrypted_and_only_when_allowed() {
        let keyring = Keyring::memory();
        // The owner has not said so: nothing of the call is kept, and no
        // key is made for it.
        let (entry, pins) = call(true);
        assert_eq!(
            seal(&keyring, false).sealed(&entry, &pins).await.err(),
            Some(Withheld::NotAllowed)
        );
        let account = calls_account(Path::new(STATE));
        assert_eq!(keyring.read(&account).wait().await.unwrap(), None);
        // A query's values are its row's, which the setting is not about.
        assert!(
            seal(&keyring, false)
                .open(&sealed(&seal(&keyring, false), false).await)
                .await
                .is_ok()
        );

        let allowed = seal(&keyring, true);
        let one = sealed(&allowed, true).await;
        let replay = one.tracking.replay.clone().unwrap();
        for private in [
            // With its `@`: the letters alone can come up in a digest.
            "ada@",
            "example.com",
            "email",
            "limit",
            "9100000000000000004",
        ] {
            assert!(!replay.contains(private), "{replay}");
            assert!(!replay.contains(&hex(private.as_bytes())), "{replay}");
        }
        assert_eq!((&one.sql, &one.params), (&None, &None));
        assert_eq!(allowed.open(&one).await.ok().unwrap().values, pins.values);
        // The same call again is not the same text: a nonce of its own.
        let two = sealed(&allowed, true).await;
        let kept = |entry: &Entry| {
            let kept: Kept =
                serde_json::from_str(entry.tracking.replay.as_deref().unwrap()).unwrap();
            kept.bindings.unwrap()
        };
        assert_ne!(kept(&one).nonce, kept(&two).nonce);
        assert_ne!(kept(&one).sealed, kept(&two).sealed);
    }

    /// Even by whoever could make a seal: the text itself is bound to its
    /// row.
    #[tokio::test]
    async fn values_moved_to_another_call_do_not_open() {
        let seal = seal(&Keyring::memory(), true);
        let whole = sealed(&seal, true).await;
        let keys = seal.keys(false).await.unwrap();
        let resealed = |mut entry: Entry| {
            let over = canonical(&entry, entry.tracking.replay.as_deref().unwrap()).unwrap();
            entry.tracking.seal = Some(hex(&tag(&keys.seal, &over)));
            entry
        };
        assert!(seal.open(&resealed(whole.clone())).await.is_ok());
        let mut elsewhere = whole.clone();
        elsewhere.connection_id = Some("ledger".into());
        let mut later = whole.clone();
        later.tracking.reference = Some(format!("call_{}", "0b".repeat(16)));
        let mut wider = whole;
        let replay = wider.tracking.replay.as_mut().unwrap();
        *replay = replay.replace(r#""rows":5"#, r#""rows":500"#);
        for moved in [elsewhere, later, wider] {
            assert_eq!(
                seal.open(&resealed(moved)).await.err(),
                Some(NotOpened::Unverified)
            );
        }
    }

    #[tokio::test]
    async fn turning_the_setting_off_closes_what_was_kept() {
        let keep = Consent::new(true);
        let seal = CallSeal::new(Keyring::memory(), Path::new(STATE), keep.clone());
        let (run, query) = (sealed(&seal, true).await, sealed(&seal, false).await);
        keep.set(false).await;
        assert_eq!(seal.open(&run).await.err(), Some(NotOpened::NotAllowed));
        assert!(seal.open(&query).await.is_ok());
        keep.set(true).await;
        assert!(seal.open(&run).await.is_ok());
    }

    #[tokio::test]
    async fn a_call_that_was_not_kept_says_why() {
        let seal = seal(&Keyring::memory(), true);
        let (mut entry, _) = call(true);
        entry.tracking.replay = Some(tabletist_access::tracked::withheld(Withheld::NotAllowed));
        assert_eq!(
            seal.open(&entry).await.err(),
            Some(NotOpened::Withheld(Withheld::NotAllowed))
        );
        // One that says nothing: older, refused, or not a read.
        entry.tracking.replay = None;
        assert_eq!(seal.open(&entry).await.err(), Some(NotOpened::Unverified));
    }

    #[test]
    fn a_run_s_values_come_back_as_they_were() {
        let numbers = [
            json!(0.1),
            json!(5e-324),
            json!(f64::MAX),
            json!(-0.0),
            json!(1.0),
            json!(8.41e21),
            json!(i64::MIN),
            json!(u64::MAX),
        ];
        let more = (1..500).map(|n| json!(f64::from(n) / 7.0 * 1e-9));
        let mut values: BTreeMap<String, Given> = numbers
            .into_iter()
            .chain(more)
            .chain([json!(null), json!(true), json!("1"), json!("\u{e9}\n")])
            .enumerate()
            .map(|(n, value)| (format!("p{n}"), Given::Json(value)))
            .collect();
        values.insert("text".into(), Given::Text("170.920".into()));
        let values = Values(values);
        let text = serde_json::to_vec(&values).unwrap();
        let back = exact(&text).unwrap();
        assert_eq!(back, values);
        // Equal would not say that a zero kept its sign.
        assert_eq!(serde_json::to_vec(&back).unwrap(), text);
    }
}
