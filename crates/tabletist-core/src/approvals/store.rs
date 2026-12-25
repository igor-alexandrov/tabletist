//! Reading and writing the record with its anchor, one at a time.
//!
//! A write is four steps under the lock file `approvals.lock`, so that a
//! second Tabletist cannot come between them:
//!
//! 1. Read the anchor: its generation must be the one the app verified.
//! 2. Set the anchor's `pending` to the next generation and the digest of
//!    the new bytes.
//! 3. Write the record.
//! 4. Set the anchor's `current` to that digest and generation, and
//!    `pending` to none.
//!
//! A failure at any step stops there. What is in force is then the old
//! record with only what the write took away: a withdrawal holds at once,
//! a grant waits for step 4, and the answer says the change did not last.
//! Without a keyring nothing is written at all: an anchored record is left
//! as it is for the keyring's return, and what the person approves holds
//! for that session alone, which the app keeps.
//!
//! What is taken away with nobody at the screen goes through [`lower`],
//! which can give nothing: it starts from the record as it is on disk under
//! the lock, never from one held in memory. It writes what it takes away
//! beside the record first (`approvals_denied.json`), so that a write the
//! keyring refuses is not forgotten by a restart: [`load`] takes those
//! denials off whatever the record approves, and they go only once an
//! anchored record holds them, or the person approved a record that was
//! read with them.
//!
//! Blocking: run on a blocking thread, never on the interface's.

use std::path::PathBuf;

use super::lowering::{self, Lowering};
use super::{Edit, EditError, Record, Verified, Why, Written};
use crate::secrets::{Keyring, SecretError, SecretString};

/// Where the anchor is kept.
pub trait AnchorStore {
    fn read(&mut self) -> Result<Option<String>, SecretError>;
    fn write(&mut self, text: &str) -> Result<(), SecretError>;
}

/// Where the record is kept.
pub trait RecordFile {
    /// The file's bytes; `None` where there is no file.
    fn read(&mut self) -> std::io::Result<Option<Vec<u8>>>;
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<()>;
    /// The denials' bytes; `None` where there are none.
    fn read_denied(&mut self) -> std::io::Result<Option<Vec<u8>>>;
    /// Writes the denials, or with `None` removes them.
    fn write_denied(&mut self, bytes: Option<&[u8]>) -> std::io::Result<()>;
    /// Puts the record itself in the denials' place, with no new bytes on
    /// the disk: there is no record then, and denials that do not read, so
    /// nothing is approved until the person approves again.
    fn withhold(&mut self) -> std::io::Result<()>;
    /// The lock file every writer holds.
    fn lock(&self) -> PathBuf;
}

/// Who is there to answer the keyring.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asking {
    /// The person is at the window: the keyring may ask them to unlock it.
    Person,
    /// Nobody asked for this: where the keyring would have to ask, it is
    /// an error, and nothing is shown.
    Nobody,
}

/// The anchor in the OS keyring, waited on from a blocking thread.
pub struct KeyringAnchor {
    pub keyring: Keyring,
    pub asking: Asking,
    pub account: String,
    pub runtime: tokio::runtime::Handle,
}

impl AnchorStore for KeyringAnchor {
    fn read(&mut self) -> Result<Option<String>, SecretError> {
        let read = match self.asking {
            Asking::Person => self.keyring.read(&self.account),
            Asking::Nobody => self.keyring.read_quietly(&self.account),
        };
        self.runtime.block_on(read.wait())
    }

    fn write(&mut self, text: &str) -> Result<(), SecretError> {
        let secret = SecretString(text.to_owned());
        let write = match self.asking {
            Asking::Person => self.keyring.write(&self.account, secret),
            Asking::Nobody => self.keyring.write_quietly(&self.account, secret),
        };
        self.runtime.block_on(write.wait())
    }
}

/// An anchor kept in memory: the tests' and the demo's keyring. Shared,
/// so that a test can look at it, change it under the app or make it
/// refuse.
#[derive(Debug, Clone, Default)]
pub struct MemoryAnchor {
    pub text: std::sync::Arc<std::sync::Mutex<Option<String>>>,
    /// Refuses every read and write: no keyring.
    pub refuses: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl AnchorStore for MemoryAnchor {
    fn read(&mut self) -> Result<Option<String>, SecretError> {
        if self.refuses.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(SecretError::Unavailable);
        }
        Ok(self
            .text
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone())
    }

    fn write(&mut self, text: &str) -> Result<(), SecretError> {
        if self.refuses.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(SecretError::Unavailable);
        }
        *self
            .text
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(text.to_owned());
        Ok(())
    }
}

/// The record on disk.
pub struct DiskRecord {
    pub path: PathBuf,
}

impl RecordFile for DiskRecord {
    fn read(&mut self) -> std::io::Result<Option<Vec<u8>>> {
        crate::util::read_bounded(&self.path, super::MAX_RECORD_BYTES)
    }

    fn write(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        crate::util::write_atomic(&self.path, bytes)
    }

    fn read_denied(&mut self) -> std::io::Result<Option<Vec<u8>>> {
        crate::util::read_bounded(&self.denied(), super::MAX_RECORD_BYTES)
    }

    fn write_denied(&mut self, bytes: Option<&[u8]>) -> std::io::Result<()> {
        match bytes {
            Some(bytes) => crate::util::write_atomic(&self.denied(), bytes),
            None => match std::fs::remove_file(self.denied()) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
                _ => Ok(()),
            },
        }
    }

    fn withhold(&mut self) -> std::io::Result<()> {
        std::fs::rename(&self.path, self.denied())
    }

    fn lock(&self) -> PathBuf {
        self.path.with_file_name("approvals.lock")
    }
}

impl DiskRecord {
    fn denied(&self) -> PathBuf {
        self.path.with_file_name("approvals_denied.json")
    }
}

/// The anchor exactly as this app last read or wrote it, its `pending`
/// included, and the denials beside the record: what a write must find
/// again to go ahead. Only [`load`] and [`approve`] make one, so a write is
/// always made against a state this app saw under the lock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seen {
    anchor: Option<String>,
    denied: Option<Vec<u8>>,
}

/// What the start found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Loaded {
    /// The approved record; `None` where it did not verify.
    pub record: Option<Record>,
    /// Why not.
    pub why: Option<Why>,
    /// The anchor as read, which the next write must find; `None` where the
    /// keyring did not answer, or a write to it may or may not have landed:
    /// read again before writing.
    pub seen: Option<Seen>,
    /// What a write starts from: the record, or where it did not verify an
    /// empty one that counts revisions on from it. Never a grant of an
    /// unverified record.
    pub base: Record,
}

/// Reads the record and its anchor. A write that was under way and
/// reached the file is finished here; one that did not is not taken.
pub fn load(anchor: &mut dyn AnchorStore, file: &mut dyn RecordFile) -> Loaded {
    let lock = file.lock();
    let done = crate::util::locked(&lock, || load_locked(anchor, file));
    done.unwrap_or_else(|error| {
        log::warn!("could not take the approvals lock: {error}");
        unverified(Why::Unreadable, None, None)
    })
}

fn unverified(why: Why, seen: Option<Seen>, bytes: Option<&[u8]>) -> Loaded {
    let before = bytes.and_then(|bytes| Record::read(bytes).ok());
    Loaded {
        record: None,
        why: Some(why),
        seen,
        base: Record::empty_after(before.as_ref()),
    }
}

fn load_locked(anchor: &mut dyn AnchorStore, file: &mut dyn RecordFile) -> Loaded {
    let text = match anchor.read() {
        Ok(text) => text,
        Err(_) => return unverified(Why::NoKeyring, None, None),
    };
    let denied = match file.read_denied() {
        Ok(denied) => denied,
        Err(error) => {
            // What was taken away cannot be said: nothing is approved.
            log::warn!("could not read what was denied: {error}");
            return unverified(Why::Unreadable, None, None);
        }
    };
    let seen = Seen {
        anchor: text.clone(),
        denied: denied.clone(),
    };
    let bytes = match file.read() {
        Ok(bytes) => bytes,
        Err(error) => {
            log::warn!("could not read the approvals: {error}");
            return unverified(Why::Unreadable, Some(seen), None);
        }
    };
    let lower = match denied.as_deref().map(lowering::read_denied) {
        None => Vec::new(),
        Some(Some(lower)) => lower,
        Some(None) => {
            log::warn!("what was denied does not read: nothing is approved");
            return unverified(Why::Unreadable, Some(seen), bytes.as_deref());
        }
    };
    match super::verify(bytes.as_deref(), text.as_deref()) {
        Verified::Current(record) => {
            let record = record.lowered_by(&lower);
            Loaded {
                base: record.clone(),
                record: Some(record),
                why: None,
                seen: Some(seen),
            }
        }
        Verified::Finish(record, written) => {
            let record = record.lowered_by(&lower);
            let finished = super::Anchor {
                generation: written.generation,
                current: Some(written.digest),
                pending: None,
            }
            .write();
            // Unfinished, the next start finds the same and finishes it;
            // until then this app writes nothing.
            let seen = anchor.write(&finished).ok().map(|()| Seen {
                anchor: Some(finished),
                denied,
            });
            Loaded {
                base: record.clone(),
                record: Some(record),
                why: None,
                seen,
            }
        }
        Verified::Unverified(why) => unverified(why, Some(seen), bytes.as_deref()),
    }
}

/// Why a write did not last.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// The edits do not make a record.
    Edit(EditError),
    /// No keyring, or no anchor seen to write against: nothing was written.
    Keyring,
    /// The anchor is not the one this app saw: another write came first,
    /// or one was left under way. Nothing was written, and nothing of the
    /// base is in force: read everything again.
    Moved,
    /// The step at which the keyring or the disk failed.
    Step(u8),
    /// A publication's draft is no longer the library's: nothing was
    /// written.
    Draft,
}

/// What a write did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Approved {
    /// What is in force now: the new record where it lasted; the old one
    /// with only what was taken away where a step failed; nothing where the
    /// anchor had moved.
    pub in_force: Record,
    /// The new record as asked. Only where the start found no keyring
    /// ([`Why::NoKeyring`]) may the app keep it, in memory for the session,
    /// and only after the person approved it on screen.
    pub asked: Record,
    /// Whether it is on disk and anchored: what the next start finds.
    pub lasted: bool,
    pub failure: Option<Failure>,
    /// The anchor now, for the next write; `None` where it is not known
    /// for sure: read everything again first.
    pub seen: Option<Seen>,
}

/// Makes `edits` to `base` (the record this app verified, or an empty one
/// after a review) and writes it with its anchor, where the anchor is
/// still exactly `expected`.
pub fn approve(
    anchor: &mut dyn AnchorStore,
    file: &mut dyn RecordFile,
    base: &Record,
    expected: Option<&Seen>,
    edits: &[Edit],
    now_ms: i64,
) -> Approved {
    let lowered = base.lowered(edits);
    let asked = match base.apply(edits, now_ms) {
        Ok(asked) => asked,
        Err(error) => {
            return Approved {
                in_force: base.clone(),
                asked: base.clone(),
                lasted: false,
                failure: Some(Failure::Edit(error)),
                seen: expected.cloned(),
            };
        }
    };
    let failed = |failure: Failure, asked: Record| Approved {
        in_force: match failure {
            // Another write came first: the base may grant what it took
            // away. Nothing until the app reads again.
            Failure::Moved => Record::empty_after(Some(base)),
            Failure::Edit(_) | Failure::Keyring | Failure::Step(_) | Failure::Draft => {
                lowered.clone()
            }
        },
        asked,
        lasted: false,
        failure: Some(failure),
        seen: None,
    };
    let Some(expected) = expected else {
        return failed(Failure::Keyring, asked);
    };
    let lock = file.lock();
    let done = crate::util::locked(&lock, || {
        // 1. The anchor is exactly the one this app saw, `pending` and all.
        let found = match anchor.read() {
            Ok(text) => text,
            Err(_) => return failed(Failure::Keyring, asked.clone()),
        };
        // So are the denials: one added since is not in the base.
        let denied = match file.read_denied() {
            Ok(denied) => denied,
            Err(_) => return failed(Failure::Step(1), asked.clone()),
        };
        if found != expected.anchor || denied != expected.denied {
            return failed(Failure::Moved, asked.clone());
        }
        match write(anchor, file, found.as_deref(), asked.clone()) {
            Ok((record, current)) => {
                // The base was read with the denials taken off, so what the
                // person approved now stands in their place.
                let denied = denied.filter(|_| !forget_denied(file));
                Approved {
                    in_force: record.clone(),
                    asked: record,
                    lasted: true,
                    failure: None,
                    seen: Some(Seen {
                        anchor: Some(current),
                        denied,
                    }),
                }
            }
            Err(Unwritten::Invalid) => Approved {
                in_force: base.clone(),
                asked: asked.clone(),
                lasted: false,
                failure: Some(Failure::Edit(EditError::TooMany)),
                seen: Some(expected.clone()),
            },
            Err(Unwritten::Step(step, record)) => failed(Failure::Step(step), *record),
        }
    });
    done.unwrap_or_else(|error| {
        log::warn!("could not take the approvals lock: {error}");
        failed(Failure::Step(1), asked)
    })
}

/// Why [`write`] did not write.
enum Unwritten {
    /// The record breaks a rule or is too large: nothing was touched.
    Invalid,
    /// The step that failed, and the record it was writing.
    Step(u8, Box<Record>),
}

/// Steps 2 to 4, under the lock: `record` in the next generation after
/// `found`, the anchor as it was just read. The record as written, and the
/// anchor that names it.
fn write(
    anchor: &mut dyn AnchorStore,
    file: &mut dyn RecordFile,
    found: Option<&str>,
    mut record: Record,
) -> Result<(Record, String), Unwritten> {
    let read = found.and_then(super::Anchor::read);
    // Above every generation the anchor names, a pending one included,
    // so that no two writes ever name the same.
    let next = read.as_ref().map_or(0, |read| {
        read.pending.as_ref().map_or(read.generation, |pending| {
            pending.generation.max(read.generation)
        })
    }) + 1;
    record.generation = next;
    let Some(bytes) = record.write() else {
        return Err(Unwritten::Invalid);
    };
    let digest = crate::util::sha256(&bytes);
    // 2. The write under way. A `pending` this app saw left by a write
    // that failed is replaced: the review it follows was explicit.
    let pending = super::Anchor {
        generation: read.as_ref().map_or(0, |read| read.generation),
        current: read.and_then(|read| read.current),
        pending: Some(Written {
            generation: next,
            digest: digest.clone(),
        }),
    };
    if anchor.write(&pending.write()).is_err() {
        return Err(Unwritten::Step(2, Box::new(record)));
    }
    // From here the old record is no longer approved: a withdrawal that
    // stops now does not come back at the next start.
    // 3. The record.
    if let Err(error) = file.write(&bytes) {
        log::warn!("could not write the approvals: {error}");
        return Err(Unwritten::Step(3, Box::new(record)));
    }
    // 4. The anchor names it.
    let current = super::Anchor {
        generation: next,
        current: Some(digest),
        pending: None,
    }
    .write();
    if anchor.write(&current).is_err() {
        return Err(Unwritten::Step(4, Box::new(record)));
    }
    Ok((record, current))
}

/// Removes the denials an anchored record now holds. Whether they are gone:
/// ones that stay deny again what they denied, and no more.
fn forget_denied(file: &mut dyn RecordFile) -> bool {
    file.write_denied(None)
        .inspect_err(|error| log::warn!("could not remove what was denied: {error}"))
        .is_ok()
}

/// Where what [`lower`] took away is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kept {
    /// In the record, and the anchor names it.
    Recorded,
    /// Beside the record: taken off it at every start until it is in it.
    Denied,
    /// The anchor no longer names the old record: the next start finishes
    /// the new one, or approves nothing.
    Unanchored,
    /// Neither the keyring nor the disk took a word of it, so the record
    /// was put aside whole: nothing is approved until the person approves
    /// again.
    Withheld,
    /// Nowhere: the record could not even be put aside. It holds only
    /// while the caller holds it, which must serve nothing meanwhile.
    Nowhere,
}

/// What [`lower`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lowered {
    /// What is approved now, with everything taken away; `None` where the
    /// record could not be verified: nothing is approved.
    pub record: Option<Record>,
    pub kept: Kept,
}

/// Takes `lowerings` away from the record as it is now, under the lock,
/// with nobody at the screen. Nothing the caller holds is written: what
/// another Tabletist approved since stays, less what is taken away here.
/// What an earlier call kept beside the record is taken with it, so a caller
/// tries again by calling this with nothing; after [`Kept::Nowhere`], with
/// the same lowerings.
pub fn lower(
    anchor: &mut dyn AnchorStore,
    file: &mut dyn RecordFile,
    lowerings: &[Lowering],
) -> Lowered {
    let lock = file.lock();
    let done = crate::util::locked(&lock, || {
        let lowered = lower_locked(anchor, file, lowerings);
        if lowered.kept != Kept::Nowhere {
            return lowered;
        }
        match file.withhold() {
            Ok(()) => Lowered {
                record: None,
                kept: Kept::Withheld,
            },
            Err(error) => {
                log::error!("what was taken away could not be kept anywhere: {error}");
                lowered
            }
        }
    });
    done.unwrap_or_else(|error| {
        log::warn!("could not take the approvals lock: {error}");
        Lowered {
            record: None,
            kept: Kept::Nowhere,
        }
    })
}

fn lower_locked(
    anchor: &mut dyn AnchorStore,
    file: &mut dyn RecordFile,
    lowerings: &[Lowering],
) -> Lowered {
    let nothing = |kept: Kept| Lowered { record: None, kept };
    let mut lower = match file.read_denied() {
        Ok(None) => Vec::new(),
        Ok(Some(bytes)) => match lowering::read_denied(&bytes) {
            Some(lower) => lower,
            // Denies everything until the person approves again.
            None => return nothing(Kept::Denied),
        },
        Err(error) => {
            log::warn!("could not read what was denied: {error}");
            return nothing(Kept::Nowhere);
        }
    };
    // Kept beside the record before anything else is tried.
    let before = lower.len();
    for lowering in lowerings {
        if !lower.contains(lowering) {
            lower.push(lowering.clone());
        }
    }
    let denied = lower.len() == before
        || lowering::write_denied(lower.clone()).is_some_and(|bytes| {
            file.write_denied(Some(&bytes))
                .inspect_err(|error| log::warn!("could not keep what was denied: {error}"))
                .is_ok()
        });
    let kept = match denied {
        true => Kept::Denied,
        false => Kept::Nowhere,
    };
    let Ok(mut found) = anchor.read() else {
        return nothing(kept);
    };
    let bytes = match file.read() {
        Ok(bytes) => bytes,
        Err(error) => {
            log::warn!("could not read the approvals: {error}");
            return nothing(kept);
        }
    };
    let current = match super::verify(bytes.as_deref(), found.as_deref()) {
        Verified::Current(record) => record,
        Verified::Finish(record, written) => {
            let finished = super::Anchor {
                generation: written.generation,
                current: Some(written.digest),
                pending: None,
            }
            .write();
            if anchor.write(&finished).is_err() {
                return nothing(kept);
            }
            found = Some(finished);
            record
        }
        Verified::Unverified(_) => return nothing(kept),
    };
    let next = current.lowered_by(&lower);
    if next == current {
        if !lower.is_empty() {
            forget_denied(file);
        }
        return Lowered {
            record: Some(next),
            kept: Kept::Recorded,
        };
    }
    if !next.gives_no_more_than(&current) {
        log::error!("a lowering would have given something: nothing is approved");
        return nothing(kept);
    }
    match write(anchor, file, found.as_deref(), next.clone()) {
        Ok((record, _)) => {
            forget_denied(file);
            Lowered {
                record: Some(record),
                kept: Kept::Recorded,
            }
        }
        Err(Unwritten::Invalid) => nothing(kept),
        Err(Unwritten::Step(step, _)) => Lowered {
            record: Some(next),
            kept: match (denied, step) {
                (true, _) => Kept::Denied,
                // A write to the keyring that failed may not have landed.
                (false, ..=2) => Kept::Nowhere,
                (false, _) => Kept::Unanchored,
            },
        },
    }
}
