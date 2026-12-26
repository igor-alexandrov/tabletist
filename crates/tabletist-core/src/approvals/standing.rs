//! The files against the approved record: what lets programs do more is
//! held ([`Raised`]), what lets them do less becomes an edit of the record
//! at once, so that a later raise back is held too.
//!
//! The comparison of levels, tables and masked columns is
//! [`Shown::compare`]'s, run on what the record approves
//! ([`Shown::of_record`]); the target and the limits are compared here.

use super::{Edit, Granted, Guard, Guards, Level, Limits, Record};
use crate::agents_shown::{Raised, Shown};
use crate::connections::target::Target;
use crate::connections::{AgentAccess, ConnectionId, SavedConnection};
use tabletist_db::agent::{Source, Sources};

/// What a connection is in the files now, as an approval would take it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Now {
    /// What it reaches; `None` where it has none programs may get.
    pub target: Option<Target>,
    /// What the person's settings and the administrator's rules guard;
    /// `None` where the administrator's policy did not read.
    pub sources: Sources,
    pub limits: Limits,
}

impl Now {
    fn guards(&self) -> Option<Guards> {
        Guards::of(&self.sources)
    }
}

/// The limits a connection's settings give.
pub fn limits_of(saved: &SavedConnection) -> Limits {
    Limits {
        rows: saved.agents.rows,
        timeout_ms: u64::from(saved.agents.timeout_secs) * 1_000,
    }
}

/// What is held, and the edits that take what is lowered into the record.
pub fn compare(
    record: &Record,
    enabled: bool,
    connections: &[SavedConnection],
    now: &dyn Fn(&SavedConnection) -> Now,
) -> (Vec<Raised>, Vec<Edit>) {
    let mut mirror = Shown::of_record(record);
    let (mut raised, _) = mirror.compare(enabled, connections);
    let mut edits = Vec::new();
    if record.server && !mirror.enabled {
        edits.push(Edit::Server(false));
    }
    edits.extend(proposals_lowered(record, connections));
    edits.extend(super::keys::lowered(record, connections));
    for (id, granted) in &record.connections {
        let Some(saved) = connections.iter().find(|saved| saved.id.0 == *id) else {
            edits.push(Edit::Forget {
                connection: id.clone(),
            });
            continue;
        };
        let conn = &saved.id;
        if granted.level == Level::Off {
            continue;
        }
        let asked = level_of(mirror.access_of(conn));
        if asked < granted.level {
            edits.push(Edit::Lower {
                connection: id.clone(),
                level: asked,
            });
        }
        if asked == Level::Off {
            continue;
        }
        // Only a grant the files still ask for is compared further.
        let held_access = raised
            .iter()
            .any(|raise| matches!(raise, Raised::Access { id, .. } if id == conn));
        if held_access || level_of(saved.agents.access) == Level::Off {
            continue;
        }
        let now = now(saved);
        if now.target.as_ref() != Some(&granted.target) {
            raised.push(Raised::Target { id: conn.clone() });
            continue;
        }
        let mut changed = granted.clone();
        // The grant keeps the level the files ask for where it is lower,
        // so that it cannot write back a level the `Lower` above took away.
        changed.level = asked.min(granted.level);
        // What the person's settings hide and mask, taken where it guards
        // more; where it guards less it is held, and stays as approved.
        let person = Guard::of(&Source {
            tables: mirror.tables_of(conn),
            masked: mirror.masked_of(conn).columns,
        });
        let unread = mirror.masked_of(conn).unread || granted.guards.person.source().is_none();
        if !unread && person != granted.guards.person {
            changed.guards.person = person;
        }
        if now.limits.rows > granted.limits.rows
            || now.limits.timeout_ms > granted.limits.timeout_ms
        {
            raised.push(Raised::Limits {
                id: conn.clone(),
                rows: saved.agents.rows,
                timeout_secs: saved.agents.timeout_secs,
            });
        }
        // Each limit that is lower is taken at once, even where the other
        // one is raised and held: a later return to the approved value is
        // then a raise, and is held too.
        changed.limits = Limits {
            rows: now.limits.rows.min(granted.limits.rows),
            timeout_ms: now.limits.timeout_ms.min(granted.limits.timeout_ms),
        };
        // A level lowered alone is the `Lower` above: a grant is written
        // only where the guards or limits change too, and then it carries
        // the lowered level, so neither edit undoes the other.
        if changed.guards != granted.guards || changed.limits != granted.limits {
            edits.push(Edit::Grant {
                connection: id.clone(),
                granted: Box::new(changed),
            });
        }
    }
    (raised, edits)
}

/// What the settings' `mcp.keep_published_values`, `asked`, comes to
/// against the record: turned on where the record does not have it, it is
/// held; turned off, it is taken out of the record at once, so that a
/// later turn on is held again.
pub fn keep_values(record: &Record, asked: bool) -> (Option<Raised>, Option<Edit>) {
    match (record.keep_values, asked) {
        (false, true) => (Some(Raised::KeepValues), None),
        (true, false) => (None, Some(Edit::KeepValues(false))),
        (true, true) | (false, false) => (None, None),
    }
}

/// What the files take away of the record's proposal grants: a grant the
/// files no longer ask for, or ask for on a connection no longer in the
/// environment or writable state it was confirmed for, is withdrawn; one
/// they ask less of is narrowed to what they ask. Each is an edit that
/// only lowers, in force at once, so asking again later is held.
fn proposals_lowered(record: &Record, connections: &[SavedConnection]) -> Vec<Edit> {
    let mut edits = Vec::new();
    for (id, grant) in &record.proposals {
        let Some(saved) = connections.iter().find(|saved| saved.id.0 == *id) else {
            // `Forget` above takes the connection and its grant with it.
            continue;
        };
        let asked = saved.agents.proposals.as_ref();
        let same = saved.environment == grant.environment && !saved.read_only();
        match asked {
            Some(asked) if same => {
                if !grant.proposals.within(asked) {
                    edits.push(Edit::NarrowPropose {
                        connection: id.clone(),
                        within: Box::new(asked.clone()),
                    });
                }
            }
            Some(_) | None => edits.push(Edit::Unpropose {
                connection: id.clone(),
            }),
        }
    }
    edits
}

/// The record's grant for `saved` with what the person keeps of `said`
/// taken from the files now, and nothing else: a change that came after
/// what they were shown stays held. `None` where nothing of it can be
/// approved: no target programs may get, or a policy that did not read.
pub fn grant_for(
    record: &Record,
    saved: &SavedConnection,
    said: &[Raised],
    now: &Now,
) -> Option<Granted> {
    let target = now.target.clone()?;
    let guards = now.guards()?;
    let ours: Vec<&Raised> = said
        .iter()
        .filter(|raise| raise.connection() == Some(&saved.id))
        .collect();
    if ours.is_empty() {
        return None;
    }
    let mut granted = match record.connections.get(&saved.id.0) {
        Some(granted) if granted.level > Level::Off => granted.clone(),
        // A first grant is all the person was shown of it.
        Some(_) | None => Granted {
            level: Level::Off,
            target: target.clone(),
            guards: guards.clone(),
            limits: now.limits,
        },
    };
    for raise in ours {
        match raise {
            Raised::Server | Raised::KeepValues => {}
            Raised::Access { to, .. } => {
                granted.level = level_of(*to);
            }
            Raised::Target { .. } => granted.target = target.clone(),
            Raised::Tables { .. } => {
                granted.guards.person.tables = guards.person.tables.clone();
                granted.guards.person.list = guards.person.list.clone();
            }
            Raised::Masked { .. } => granted.guards.person.masked = guards.person.masked.clone(),
            Raised::Limits { .. } => granted.limits = now.limits,
        }
    }
    // The administrator's rules are theirs, not the person's to keep: the
    // record follows them.
    granted.guards.administrator = guards.administrator;
    Some(granted)
}

/// The record's level for a level of the files.
pub fn level_of(access: AgentAccess) -> Level {
    match access {
        AgentAccess::Off => Level::Off,
        AgentAccess::Published => Level::Published,
        AgentAccess::Read => Level::Read,
    }
}

/// The files' level for a level of the record.
pub fn access_of(level: Level) -> AgentAccess {
    match level {
        Level::Off => AgentAccess::Off,
        Level::Published => AgentAccess::Published,
        Level::Read => AgentAccess::Read,
    }
}

/// Whether `id` is a connection the record grants anything.
pub fn granted(record: &Record, id: &ConnectionId) -> bool {
    record
        .connections
        .get(&id.0)
        .is_some_and(|granted| granted.level > Level::Off)
}

#[cfg(test)]
mod tests;
