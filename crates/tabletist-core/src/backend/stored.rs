//! The query library and the approval record on disk: read and written on
//! a blocking thread, each write under its file's lock
//! ([`crate::queries::change`], [`crate::approvals::store`]).
//!
//! The desktop reads and approves through these; the recording backend
//! of the tests answers them at once ([`answer`]) on a memory anchor.

use std::path::PathBuf;

use crate::approvals::store::{self, Approved, DiskRecord, KeyringAnchor, Loaded};
use crate::approvals::{Edit, Record};
use crate::queries::{self, Change, Library, Query, Reserved, StoreError};
use crate::secrets::Keyring;

/// What is asked of the library and the record.
#[derive(Debug, Clone)]
pub enum StoredCommand {
    /// Read the library at `path`.
    ReadLibrary { asked: u64, path: PathBuf },
    /// Make `change` to the library at `path`, where its entry is still
    /// the change's base.
    ChangeLibrary {
        asked: u64,
        path: PathBuf,
        change: Change,
        now_ms: i64,
        /// The names the verified record's publications hold.
        reserved: Reserved,
        /// The connection's dialect: a saved query's statement is checked
        /// as programs' runs check it before it is written.
        dialect: Option<tabletist_db::Dialect>,
    },
    /// Checks `query` as a saved query is checked for `dialect`.
    Validate {
        asked: u64,
        query: Box<Query>,
        dialect: tabletist_db::Dialect,
    },
    /// The parameters `sql` takes, made from its placeholders.
    Inspect {
        asked: u64,
        sql: String,
        dialect: tabletist_db::Dialect,
    },
    /// Read the descriptions at `path`.
    ReadDescriptions { asked: u64, path: PathBuf },
    /// Make `change` to the descriptions at `path`, where its entry is
    /// still the change's base.
    ChangeDescriptions {
        asked: u64,
        path: PathBuf,
        change: crate::descriptions::Change,
    },
    /// Read the record at `path` (in the state directory `state`) and
    /// verify it against its anchor.
    ReadApprovals {
        asked: u64,
        state: PathBuf,
        path: PathBuf,
    },
    /// Make `edits`, which the person approved on screen, to `base`, where
    /// the anchor is still exactly `expected`, as the last read or write
    /// left it.
    Approve {
        asked: u64,
        state: PathBuf,
        path: PathBuf,
        base: Box<Record>,
        expected: Option<store::Seen>,
        edits: Vec<Edit>,
        now_ms: i64,
        /// A publication's receipt: nothing is written unless the
        /// library at this path still holds exactly this draft.
        draft: Option<(PathBuf, Box<Query>)>,
        /// Files that ask for what is approved, written with it in one step
        /// under the record's lock: a service sees both or neither, and
        /// does not take for a withdrawal what is an approval half done.
        /// They are written whatever becomes of the approval.
        files: Vec<(PathBuf, super::StateFile)>,
    },
    /// Read the connections at `connections` and the record as they are on
    /// disk now, both of one moment, with the text of `settings`, and ask
    /// the person nothing.
    ReadShared {
        asked: u64,
        state: PathBuf,
        path: PathBuf,
        connections: PathBuf,
        settings: PathBuf,
    },
    /// Take away `lowerings`, which the person did in a window that does
    /// not serve programs itself, from the record at `path` as it is now.
    /// Whoever serves does the same: said to them alone, it would last only
    /// where they are who they say. Asks nobody anything.
    Lower {
        asked: u64,
        state: PathBuf,
        path: PathBuf,
        lowerings: Vec<crate::approvals::lowering::Lowering>,
    },
}

/// What came of a [`StoredCommand`], by its `asked`.
#[derive(Debug)]
pub enum StoredEvent {
    Library {
        asked: u64,
        result: Result<Library, StoreError>,
    },
    LibraryChanged {
        asked: u64,
        result: Box<Result<(Library, Option<Query>), StoreError>>,
    },
    Approvals {
        asked: u64,
        loaded: Box<Loaded>,
    },
    Approved {
        asked: u64,
        approved: Box<Approved>,
    },
    /// The connections, where their file reads, and the record.
    Shared {
        asked: u64,
        connections: Option<Vec<crate::connections::SavedConnection>>,
        settings: Option<String>,
        loaded: Box<Loaded>,
    },
    /// The record after something was taken away, and where that is kept.
    Lowered {
        asked: u64,
        kept: store::Kept,
        loaded: Box<Loaded>,
    },
    Validated {
        asked: u64,
        result: Result<(), queries::Invalid>,
    },
    Descriptions {
        asked: u64,
        result: Result<crate::descriptions::Descriptions, crate::descriptions::StoreError>,
    },
    DescriptionsChanged {
        asked: u64,
        result: Result<crate::descriptions::Descriptions, crate::descriptions::StoreError>,
    },
    Inspected {
        asked: u64,
        result: Result<(Vec<tabletist_access::contract::Parameter>, Vec<usize>), String>,
    },
}

pub fn handle(
    command: StoredCommand,
    keyring: &Keyring,
    saves: &super::Saves,
    outbox: &super::Outbox,
) {
    let outbox = outbox.clone();
    // Counted from here, before the task starts, so a flush sent next
    // waits for it.
    let running = saves.running();
    let mut anchor = KeyringAnchor {
        keyring: keyring.clone(),
        asking: match &command {
            StoredCommand::ReadShared { .. } | StoredCommand::Lower { .. } => store::Asking::Nobody,
            _ => store::Asking::Person,
        },
        account: match &command {
            StoredCommand::ReadApprovals { state, .. }
            | StoredCommand::ReadShared { state, .. }
            | StoredCommand::Lower { state, .. }
            | StoredCommand::Approve { state, .. } => crate::secrets::approvals_account(state),
            StoredCommand::ReadLibrary { .. }
            | StoredCommand::ChangeLibrary { .. }
            | StoredCommand::ReadDescriptions { .. }
            | StoredCommand::ChangeDescriptions { .. }
            | StoredCommand::Validate { .. }
            | StoredCommand::Inspect { .. } => String::new(),
        },
        runtime: tokio::runtime::Handle::current(),
    };
    // What a person was just asked for: a service has the key of the log's
    // seal from here, and asks for none itself.
    let keyed = match &command {
        StoredCommand::ReadApprovals { state, .. } | StoredCommand::Approve { state, .. } => {
            Some((keyring.clone(), state.clone()))
        }
        _ => None,
    };
    let saves = saves.clone();
    // Their places too: a save sent next is written after them.
    let held = match &command {
        StoredCommand::Approve { files, .. } => Some(saves.hold(files, &outbox)),
        _ => None,
    };
    tokio::task::spawn_blocking(move || {
        let _running = running;
        let held = held;
        if let StoredCommand::ReadShared {
            connections,
            settings,
            ..
        } = &command
        {
            saves.landed(connections);
            saves.landed(settings);
        }
        let event = answer_saving(command, &mut anchor, &mut |path, _| {
            if let Some(held) = &held {
                held.write(&path);
            }
        });
        if let Some((keyring, state)) = keyed
            && gives_programs(&event)
        {
            super::agents::seal::make_key(&keyring, &state);
        }
        outbox.emit(super::Event::Stored(event));
    });
}

/// Whether the record, verified or written just now, lets programs in: only
/// then has the log calls to seal.
fn gives_programs(event: &StoredEvent) -> bool {
    match event {
        StoredEvent::Approvals { loaded, .. } => {
            loaded.seen.is_some() && loaded.record.as_ref().is_some_and(|record| record.server)
        }
        StoredEvent::Approved { approved, .. } => approved.lasted && approved.in_force.server,
        _ => false,
    }
}

/// Does `command`, the anchor kept in `anchor`. Blocking.
#[cfg(any(test, feature = "testing"))]
pub fn answer(command: StoredCommand, anchor: &mut dyn store::AnchorStore) -> StoredEvent {
    answer_saving(command, anchor, &mut |path, file| {
        if let Err(error) = file.save(&path) {
            log::error!("could not save {}: {error}", path.display());
        }
    })
}

/// [`answer`], the files of an approval written by `save`.
fn answer_saving(
    command: StoredCommand,
    anchor: &mut dyn store::AnchorStore,
    save: &mut dyn FnMut(PathBuf, super::StateFile),
) -> StoredEvent {
    match command {
        StoredCommand::ReadShared {
            asked,
            path,
            connections,
            settings,
            ..
        } => {
            let read = || {
                let text = std::fs::read_to_string(&connections).ok()?;
                crate::connections::SavedConnections::parse(&text)
            };
            // The two are written under the record's lock where both change,
            // so under it they are read. Without it nothing was read, and
            // the record says so.
            let mut found = None;
            let loaded =
                store::load_after(&mut || found = read(), anchor, &mut DiskRecord { path });
            StoredEvent::Shared {
                asked,
                connections: found,
                settings: std::fs::read_to_string(&settings).ok(),
                loaded: Box::new(loaded),
            }
        }
        StoredCommand::Lower {
            asked,
            path,
            lowerings,
            ..
        } => {
            let mut file = DiskRecord { path };
            let kept = store::lower(anchor, &mut file, &lowerings).kept;
            StoredEvent::Lowered {
                asked,
                kept,
                loaded: Box::new(store::load(anchor, &mut file)),
            }
        }
        StoredCommand::ReadLibrary { asked, path } => StoredEvent::Library {
            asked,
            result: queries::load(&path),
        },
        StoredCommand::ReadDescriptions { asked, path } => StoredEvent::Descriptions {
            asked,
            result: crate::descriptions::load(&path),
        },
        StoredCommand::ChangeDescriptions {
            asked,
            path,
            change,
        } => StoredEvent::DescriptionsChanged {
            asked,
            result: crate::descriptions::change(&path, change),
        },
        StoredCommand::ChangeLibrary {
            asked,
            path,
            change,
            now_ms,
            reserved,
            dialect,
        } => {
            let checked = match (&change, dialect) {
                (Change::Save { query, .. }, Some(dialect)) => query.check_statement(dialect),
                (Change::Save { .. } | Change::Delete { .. }, _) => Ok(()),
            };
            let result = match checked {
                Ok(()) => queries::change(&path, change, now_ms, &reserved),
                Err(why) => Err(StoreError::Refused(queries::Refused::Invalid(why))),
            };
            StoredEvent::LibraryChanged {
                asked,
                result: Box::new(result),
            }
        }
        StoredCommand::Validate {
            asked,
            query,
            dialect,
        } => StoredEvent::Validated {
            asked,
            result: query.check_statement(dialect),
        },
        StoredCommand::Inspect {
            asked,
            sql,
            dialect,
        } => StoredEvent::Inspected {
            asked,
            result: queries::desk::params_from(dialect, &sql),
        },
        StoredCommand::ReadApprovals { asked, path, .. } => StoredEvent::Approvals {
            asked,
            loaded: Box::new(store::load(anchor, &mut DiskRecord { path })),
        },
        StoredCommand::Approve {
            asked,
            path,
            base,
            expected,
            edits,
            now_ms,
            draft,
            files,
            ..
        } => {
            let mut files = files;
            let refused = |base: &Record, expected| Approved {
                in_force: base.clone(),
                asked: base.clone(),
                lasted: false,
                failure: Some(store::Failure::Draft),
                seen: expected,
            };
            let mut approve = || {
                store::approve_after(
                    &mut || {
                        for (path, file) in files.drain(..) {
                            save(path, file);
                        }
                    },
                    anchor,
                    &mut DiskRecord { path: path.clone() },
                    &base,
                    expected.as_ref(),
                    &edits,
                    now_ms,
                )
            };
            let approved = match draft {
                None => approve(),
                // The draft is compared, and the publication written, under
                // the library's lock: no save of the library comes between
                // them, so what is published is what the library holds.
                Some((library, query)) => {
                    let done = crate::util::locked(&queries::lock_of(&library), || {
                        let holds = queries::load(&library)
                            .ok()
                            .and_then(|library| library.get(&query.id).cloned());
                        if holds.as_ref() == Some(&*query) {
                            approve()
                        } else {
                            refused(&base, expected.clone())
                        }
                    });
                    done.unwrap_or_else(|error| {
                        log::warn!("the query library's lock was not taken: {error}");
                        refused(&base, expected.clone())
                    })
                }
            };
            if let Some(failure) = &approved.failure {
                log::warn!("an approval did not last: {failure:?}");
            }
            StoredEvent::Approved {
                asked,
                approved: Box::new(approved),
            }
        }
    }
}

#[cfg(test)]
mod tests;
