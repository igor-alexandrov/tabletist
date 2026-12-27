//! What may be taken away from the record with nobody at the screen.
//!
//! An [`Edit`] can grant: even the one that narrows a connection's guards
//! is a whole [`super::Granted`], which replaces what is there. A
//! [`Lowering`] cannot. Each kind is the least of itself and what the
//! record holds when it is applied, so one worked out against an older
//! record, or read back after a restart, takes away and never gives,
//! whatever was approved since ([`Record::lowered_by`]).

use serde::{Deserialize, Serialize};
use tabletist_db::agent::{ColumnName, Source, Sources, Tables};

use super::keys::KeysAllowed;
use super::{Audience, Edit, Guard, Guards, Level, Limits, Record, Subject};
use crate::proposals::Proposals;

/// One thing taken away.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "lower", rename_all = "snake_case", deny_unknown_fields)]
pub enum Lowering {
    /// The service off.
    Server,
    /// The values given to published queries no longer kept in the log.
    KeepValues,
    /// A connection's Ask switch off.
    Ask { connection: String },
    /// A connection's level no higher than this.
    Level { connection: String, at_most: Level },
    /// A connection hides and masks at least this, the person's part.
    Guard { connection: String, person: Guard },
    /// A connection's rows and time no more than these.
    Limits { connection: String, at_most: Limits },
    /// A connection gone, with all that was granted on it.
    Forget { connection: String },
    /// A query's publication removed.
    Unpublish { query: String },
    /// A description no longer shared with an audience.
    Unshare {
        connection: String,
        subject: Subject,
        audience: Audience,
    },
    /// No proposals on a connection.
    Unpropose { connection: String },
    /// Proposals on a connection no more than these.
    NarrowPropose {
        connection: String,
        within: Proposals,
    },
    /// No keys of a Redis connection.
    WithdrawKeys { connection: String },
    /// The keys of a Redis connection no more than these.
    NarrowKeys {
        connection: String,
        within: KeysAllowed,
    },
}

/// An edit that would give something: not a lowering.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gives;

impl Lowering {
    /// `edits` as lowerings of `record`, or [`Gives`] where one of them
    /// gives anything `record` does not. A grant is taken apart: only what
    /// it narrows of the connection's own entry is kept.
    pub fn of(record: &Record, edits: &[Edit]) -> Result<Vec<Self>, Gives> {
        let mut lowerings = Vec::new();
        for edit in edits {
            match edit {
                Edit::Server(false) => lowerings.push(Self::Server),
                Edit::KeepValues(false) => lowerings.push(Self::KeepValues),
                Edit::Ask {
                    connection,
                    target: None,
                } => lowerings.push(Self::Ask {
                    connection: connection.clone(),
                }),
                Edit::Lower { connection, level } => lowerings.push(Self::Level {
                    connection: connection.clone(),
                    at_most: *level,
                }),
                Edit::Forget { connection } => lowerings.push(Self::Forget {
                    connection: connection.clone(),
                }),
                Edit::Unpublish { query } => lowerings.push(Self::Unpublish {
                    query: query.clone(),
                }),
                Edit::Unshare {
                    connection,
                    subject,
                    audience,
                } => lowerings.push(Self::Unshare {
                    connection: connection.clone(),
                    subject: subject.clone(),
                    audience: *audience,
                }),
                Edit::Unpropose { connection } => lowerings.push(Self::Unpropose {
                    connection: connection.clone(),
                }),
                Edit::NarrowPropose { connection, within } => {
                    lowerings.push(Self::NarrowPropose {
                        connection: connection.clone(),
                        within: (**within).clone(),
                    });
                }
                Edit::WithdrawKeys { connection } => lowerings.push(Self::WithdrawKeys {
                    connection: connection.clone(),
                }),
                Edit::NarrowKeys { connection, within } => lowerings.push(Self::NarrowKeys {
                    connection: connection.clone(),
                    within: (**within).clone(),
                }),
                Edit::Grant {
                    connection,
                    granted,
                } => {
                    let was = record.connections.get(connection).ok_or(Gives)?;
                    if granted.target != was.target
                        || granted.level > was.level
                        || granted.guards.administrator != was.guards.administrator
                        || !granted.limits.within(was.limits)
                        || !guards_no_less(&granted.guards, &was.guards)
                    {
                        return Err(Gives);
                    }
                    if granted.level < was.level {
                        lowerings.push(Self::Level {
                            connection: connection.clone(),
                            at_most: granted.level,
                        });
                    }
                    if granted.guards.person != was.guards.person {
                        lowerings.push(Self::Guard {
                            connection: connection.clone(),
                            person: granted.guards.person.clone(),
                        });
                    }
                    if granted.limits != was.limits {
                        lowerings.push(Self::Limits {
                            connection: connection.clone(),
                            at_most: granted.limits,
                        });
                    }
                }
                Edit::Server(true)
                | Edit::KeepValues(true)
                | Edit::Ask {
                    target: Some(_), ..
                }
                | Edit::Publish(_)
                | Edit::Share(_)
                | Edit::Propose { .. }
                | Edit::GrantKeys { .. } => return Err(Gives),
            }
        }
        Ok(lowerings)
    }
}

/// Whether `now` hides and masks at least what `was` did.
fn guards_no_less(now: &Guards, was: &Guards) -> bool {
    now == was || now.sources().is_some_and(|now| was.covered_by(&now))
}

/// What hides and masks at least what `a` and `b` both do, as near to `b`
/// as that allows; `None` where it cannot be written as one list.
fn both(a: &Guard, b: &Guard) -> Option<Guard> {
    let (a, b) = (a.source()?, b.source()?);
    let tables = |tables: &Tables| Sources::person(tables.clone(), Vec::new());
    let masked = |masked: &[ColumnName]| Sources::person(Tables::All, masked.to_vec());
    let hidden = if tables(&b.tables).covers(&tables(&a.tables)) {
        b.tables
    } else if tables(&a.tables).covers(&tables(&b.tables)) {
        a.tables
    } else {
        match (a.tables, b.tables) {
            (Tables::AllExcept(a), Tables::AllExcept(b)) => Tables::AllExcept(union(a, b)),
            _ => return None,
        }
    };
    let masks = if masked(&b.masked).covers(&masked(&a.masked)) {
        b.masked
    } else {
        union(a.masked, b.masked)
    };
    Some(Guard::of(&Source {
        tables: hidden,
        masked: masks,
    }))
}

fn union<T: PartialEq>(mut a: Vec<T>, b: Vec<T>) -> Vec<T> {
    for each in b {
        if !a.contains(&each) {
            a.push(each);
        }
    }
    a
}

impl Lowering {
    /// Whether what this takes from is in `now` what it was in `was`. An
    /// approval made since then changed it, and is what the person said
    /// last: this has nothing to say about that.
    pub(super) fn is_about(&self, was: &Record, now: &Record) -> bool {
        match self {
            Self::Server => was.server == now.server,
            Self::KeepValues => was.keep_values == now.keep_values,
            Self::Ask { connection } => was.ask.get(connection) == now.ask.get(connection),
            Self::Level { connection, .. }
            | Self::Guard { connection, .. }
            | Self::Limits { connection, .. }
            | Self::Forget { connection } => {
                was.connections.get(connection) == now.connections.get(connection)
            }
            Self::Unpublish { query } => {
                let of = |record: &Record| {
                    let found = record.operations.iter().find(|made| made.query == *query);
                    found.map(|made| made.publication.clone())
                };
                of(was) == of(now)
            }
            Self::Unshare {
                connection,
                subject,
                audience,
            } => {
                let of = |record: &Record| {
                    let found = record.descriptions.iter().find(|shared| {
                        shared.connection == *connection
                            && shared.subject == *subject
                            && shared.audience == *audience
                    });
                    found.cloned()
                };
                of(was) == of(now)
            }
            Self::Unpropose { connection } | Self::NarrowPropose { connection, .. } => {
                was.proposals.get(connection) == now.proposals.get(connection)
            }
            Self::WithdrawKeys { connection } | Self::NarrowKeys { connection, .. } => {
                was.keys.get(connection) == now.keys.get(connection)
            }
        }
    }
}

impl Record {
    /// This record with `lowerings` taken away. What names something the
    /// record does not hold changes nothing. Where a connection's guards
    /// cannot be put together with what is asked, the connection is off.
    pub fn lowered_by(&self, lowerings: &[Lowering]) -> Self {
        let mut next = self.clone();
        for lowering in lowerings {
            next.lower(lowering);
            next.unbind();
        }
        next.version = next.needed_version();
        next
    }

    fn lower(&mut self, lowering: &Lowering) {
        let edit = match lowering {
            Lowering::Guard { connection, person } => {
                if let Some(granted) = self.connections.get_mut(connection) {
                    match both(&granted.guards.person, person) {
                        Some(guard) => granted.guards.person = guard,
                        None => granted.level = Level::Off,
                    }
                }
                return;
            }
            Lowering::Limits {
                connection,
                at_most,
            } => {
                if let Some(granted) = self.connections.get_mut(connection) {
                    granted.limits = granted.limits.least(*at_most);
                }
                return;
            }
            Lowering::Server => Edit::Server(false),
            Lowering::KeepValues => Edit::KeepValues(false),
            Lowering::Ask { connection } => Edit::Ask {
                connection: connection.clone(),
                target: None,
            },
            Lowering::Level {
                connection,
                at_most,
            } => Edit::Lower {
                connection: connection.clone(),
                level: *at_most,
            },
            Lowering::Forget { connection } => Edit::Forget {
                connection: connection.clone(),
            },
            Lowering::Unpublish { query } => Edit::Unpublish {
                query: query.clone(),
            },
            Lowering::Unshare {
                connection,
                subject,
                audience,
            } => Edit::Unshare {
                connection: connection.clone(),
                subject: subject.clone(),
                audience: *audience,
            },
            Lowering::Unpropose { connection } => Edit::Unpropose {
                connection: connection.clone(),
            },
            Lowering::NarrowPropose { connection, within } => Edit::NarrowPropose {
                connection: connection.clone(),
                within: Box::new(within.clone()),
            },
            Lowering::WithdrawKeys { connection } => Edit::WithdrawKeys {
                connection: connection.clone(),
            },
            Lowering::NarrowKeys { connection, within } => Edit::NarrowKeys {
                connection: connection.clone(),
                within: Box::new(within.clone()),
            },
        };
        // None of these can be refused: they add nothing.
        let _ = self.edit(&edit, 0);
    }

    /// Whether this record gives nothing that `other` does not: the last
    /// check before a record is written with nobody at the screen,
    /// whatever made it.
    pub fn gives_no_more_than(&self, other: &Self) -> bool {
        (other.server || !self.server)
            && (other.keep_values || !self.keep_values)
            && self
                .ask
                .iter()
                .all(|(connection, target)| other.ask.get(connection) == Some(target))
            && self.connections.iter().all(|(connection, now)| {
                other.connections.get(connection).is_some_and(|was| {
                    now.level <= was.level
                        && now.target == was.target
                        && now.limits.within(was.limits)
                        && now.guards.administrator == was.guards.administrator
                        && guards_no_less(&now.guards, &was.guards)
                })
            })
            && self
                .operations
                .iter()
                .all(|publication| other.operations.contains(publication))
            && self
                .descriptions
                .iter()
                .all(|shared| other.descriptions.contains(shared))
            && self.next_revision == other.next_revision
            && self.proposals.iter().all(|(connection, now)| {
                other.proposals.get(connection).is_some_and(|was| {
                    now.target == was.target
                        && now.guards == was.guards
                        && now.environment == was.environment
                        && now.writable == was.writable
                        && now.approved_ms == was.approved_ms
                        && now.proposals.within(&was.proposals)
                })
            })
            && self.keys.iter().all(|(connection, now)| {
                other.keys.get(connection).is_some_and(|was| {
                    now.target == was.target
                        && now.approved_ms == was.approved_ms
                        && now.keys.within(&was.keys)
                })
            })
    }
}

/// The version of the denials' file this build writes and reads.
pub const DENIED_VERSION: u32 = 1;

/// What was taken away and is not known to be in the record, as
/// `approvals_denied.json` keeps it beside the record: written before the
/// record is, and removed only once an anchored record holds it all. It can
/// only deny, so it needs no anchor of its own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Denied {
    version: u32,
    lower: Vec<Lowering>,
}

/// Reads the denials' bytes; `None` where they do not read, or are a newer
/// version's: nothing is approved then.
pub(super) fn read_denied(bytes: &[u8]) -> Option<Vec<Lowering>> {
    let denied: Denied = serde_json::from_slice(bytes).ok()?;
    (denied.version == DENIED_VERSION).then_some(denied.lower)
}

/// The bytes to write; `None` where they are more than a read takes.
pub(super) fn write_denied(lower: Vec<Lowering>) -> Option<Vec<u8>> {
    serde_json::to_vec_pretty(&Denied {
        version: DENIED_VERSION,
        lower,
    })
    .ok()
    .filter(|bytes| bytes.len() <= super::MAX_RECORD_BYTES)
}

#[cfg(test)]
mod tests;
