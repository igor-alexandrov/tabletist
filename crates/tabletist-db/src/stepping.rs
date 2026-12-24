//! For tests: whether an agent's statement has started stepping on a
//! SQLite file, as opposed to being read or prepared. A test watches one
//! file for one statement's text ([`watch`]); the run's progress handler
//! reports to the watch only while that statement steps, once it is
//! prepared and its values are bound. SQLite also calls the handler while
//! it prepares (reading the schema, for one): those calls are counted
//! apart and signal nothing.
//!
//! Only with the `testing` feature or in this crate's own tests: a
//! release build has none of it.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

/// The watches that are open, each removed when its [`Watch`] drops.
static WATCHED: Mutex<Vec<Arc<Probe>>> = Mutex::new(Vec::new());

/// One watch's state, shared with the runs on its file.
#[derive(Debug)]
pub(crate) struct Probe {
    file: PathBuf,
    text: String,
    /// The statement is past preparing and binding, and steps.
    armed: AtomicBool,
    stepped: AtomicBool,
    /// Calls of the progress handler while nothing was armed.
    ignored: AtomicUsize,
}

impl Probe {
    /// A call of the progress handler of a run on this probe's file.
    pub(crate) fn progressed(&self) {
        if self.armed.load(Ordering::SeqCst) {
            self.stepped.store(true, Ordering::SeqCst);
        } else {
            self.ignored.fetch_add(1, Ordering::SeqCst);
        }
    }
}

/// A test's watch on one statement over one file. Dropping it stops
/// watching.
#[derive(Debug)]
#[must_use]
pub struct Watch(Arc<Probe>);

impl Watch {
    /// Whether the statement has stepped: SQLite ran a thousand of its
    /// virtual machine's steps, after it was prepared and bound.
    pub fn stepped(&self) -> bool {
        self.0.stepped.load(Ordering::SeqCst)
    }

    /// How many calls of the progress handler, on a run on this file,
    /// came while the statement was not stepping: preparing it, or
    /// running another.
    pub fn ignored(&self) -> usize {
        self.0.ignored.load(Ordering::SeqCst)
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        let mut watched = WATCHED.lock().unwrap_or_else(PoisonError::into_inner);
        watched.retain(|probe| !Arc::ptr_eq(probe, &self.0));
    }
}

/// Watches `file` for an agent's statement of exactly `text`.
///
/// # Panics
///
/// When `file` does not exist: its path is compared as SQLite resolves it.
pub fn watch(file: &Path, text: &str) -> Watch {
    let file =
        std::fs::canonicalize(file).unwrap_or_else(|error| panic!("{}: {error}", file.display()));
    let probe = Arc::new(Probe {
        file,
        text: text.to_owned(),
        armed: AtomicBool::new(false),
        stepped: AtomicBool::new(false),
        ignored: AtomicUsize::new(0),
    });
    WATCHED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(Arc::clone(&probe));
    Watch(probe)
}

/// The watch on the file `connection` has open as `main`, if there is one.
pub(crate) fn probe(connection: &rusqlite::Connection) -> Option<Arc<Probe>> {
    let watched = WATCHED.lock().unwrap_or_else(PoisonError::into_inner);
    if watched.is_empty() {
        return None;
    }
    let file = std::fs::canonicalize(connection.path()?).ok()?;
    watched.iter().find(|probe| probe.file == file).cloned()
}

/// Marks the statement `text` as stepping until the guard drops, if it is
/// the one a watch on `connection`'s file waits for.
pub(crate) fn arm(connection: &rusqlite::Connection, text: &str) -> Option<Armed> {
    let probe = probe(connection).filter(|probe| probe.text == text)?;
    probe.armed.store(true, Ordering::SeqCst);
    Some(Armed(probe))
}

/// The statement steps while this lives.
pub(crate) struct Armed(Arc<Probe>);

impl Drop for Armed {
    fn drop(&mut self) {
        self.0.armed.store(false, Ordering::SeqCst);
    }
}
