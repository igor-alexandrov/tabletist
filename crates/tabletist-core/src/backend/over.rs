//! Saving a file that says what programs get where another Tabletist may
//! have written it since: beside the background service every window writes
//! the same settings and connections. A window writes what it changed, and
//! not the rest as it remembers it: what another changed meanwhile, a level
//! turned off among it, is never put back by a save that has nothing to do
//! with it.
//!
//! Three texts are compared: what the window last knew the file to hold,
//! what it wants, and what the file holds now. Where one side changed a
//! thing, that change stands. Where both did, the file's does, and the
//! person is told; of what programs may do, the less of the two.

use std::path::Path;

use tabletist_db::Driver;

use crate::connections::{SavedConnection, SavedConnections};
use crate::settings::Settings;

/// What a save over another's came to.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Merged<T> {
    pub now: T,
    /// Something of the window's gave way.
    pub gave_way: bool,
}

/// What a save wrote, for the window to know.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Written {
    /// The file is as the window has it.
    AsAsked,
    /// The settings hold another's changes too.
    Settings(String),
    Connections,
}

/// Said where something of the window's gave way.
const GAVE_WAY: &str = "another Tabletist changed the same thing, and its change was kept";

/// Said where the file on disk reads as nothing.
const UNREADABLE: &str = "it was changed outside Tabletist and cannot be read. Mend it first";

/// What `path` holds; no file is an empty one.
fn on_disk(path: &Path) -> std::io::Result<String> {
    match std::fs::read_to_string(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        read => read,
    }
}

/// The files' lock, which every save here holds from its look to its write.
fn alone<T>(path: &Path, work: impl FnOnce() -> std::io::Result<T>) -> std::io::Result<T> {
    crate::util::locked(&crate::queries::lock_of(path), work)?
}

fn said<T>(written: T, gave_way: bool) -> (T, Option<&'static str>) {
    (written, gave_way.then_some(GAVE_WAY))
}

pub(super) fn save_settings(
    path: &Path,
    base: &str,
    text: &str,
) -> std::io::Result<(Written, Option<&'static str>)> {
    alone(path, || {
        let merged = settings(base, text, &on_disk(path)?)
            .ok_or_else(|| std::io::Error::other("it would be too long to be read"))?;
        crate::util::write_atomic(path, merged.now.as_bytes())?;
        let written = match merged.now == text {
            true => Written::AsAsked,
            false => Written::Settings(merged.now),
        };
        Ok(said(written, merged.gave_way))
    })
}

pub(super) fn save_connections(
    path: &Path,
    base: &[SavedConnection],
    asked: &SavedConnections,
) -> std::io::Result<(Written, Option<&'static str>)> {
    alone(path, || {
        let text = on_disk(path)?;
        let disk = match text.is_empty() {
            true => Vec::new(),
            false => {
                SavedConnections::parse(&text).ok_or_else(|| std::io::Error::other(UNREADABLE))?
            }
        };
        let merged = connections(base, &asked.connections, &disk);
        let written = match merged.now == asked.connections {
            true => Written::AsAsked,
            false => Written::Connections,
        };
        SavedConnections {
            connections: merged.now,
            last_used: Default::default(),
        }
        .save(path)?;
        Ok(said(written, merged.gave_way))
    })
}

/// `None` where what comes of it is too long to be read.
fn settings(base: &str, mine: &str, disk: &str) -> Option<Merged<String>> {
    if disk == base || disk == mine {
        return Some(Merged {
            now: mine.to_owned(),
            gave_way: false,
        });
    }
    let read = |text: &str| Settings::from_toml(text).into_parts().0;
    let (was, wants, holds) = (read(base), read(mine), read(disk));
    let theirs = was.changed_keys(&holds);
    let differ = holds.changed_keys(&wants);
    let (both, keys): (Vec<_>, Vec<_>) = was
        .changed_keys(&wants)
        .into_iter()
        .partition(|key| theirs.contains(key));
    let shortcuts = was.keys != wants.keys;
    let their_shortcuts = was.keys != holds.keys;
    let now = match keys.is_empty() && !(shortcuts && !their_shortcuts) {
        true => disk.to_owned(),
        false => wants.write_change(disk, &keys, shortcuts && !their_shortcuts)?,
    };
    Some(Merged {
        now,
        gave_way: both.iter().any(|key| differ.contains(key))
            || (shortcuts && their_shortcuts && wants.keys != holds.keys),
    })
}

/// One thing of three: what stands, and whether the window's gave way.
fn stands<T: PartialEq + Clone>(base: &T, mine: &T, disk: &T) -> (T, bool) {
    if mine == base || mine == disk {
        (disk.clone(), false)
    } else if disk == base {
        (mine.clone(), false)
    } else {
        (disk.clone(), true)
    }
}

fn connections(
    base: &[SavedConnection],
    mine: &[SavedConnection],
    disk: &[SavedConnection],
) -> Merged<Vec<SavedConnection>> {
    let of = |all: &[SavedConnection], one: &SavedConnection| {
        all.iter().find(|each| each.id == one.id).cloned()
    };
    let mut gave_way = false;
    let mut now = Vec::new();
    // In the window's order where only it changed the order, else the
    // file's; what only one of them has comes after. The order is that of
    // the connections all three have: one added or deleted changes none.
    let ids =
        |all: &[SavedConnection]| -> Vec<_> { all.iter().map(|each| each.id.clone()).collect() };
    let order = |all: &[SavedConnection]| -> Vec<_> {
        all.iter()
            .filter(|each| [base, mine, disk].iter().all(|all| of(all, each).is_some()))
            .map(|each| each.id.clone())
            .collect()
    };
    let (was, wants, holds) = (order(base), order(mine), order(disk));
    let moved = wants != was;
    let (first, second) = match ids(disk) == ids(base) || (moved && holds == was) {
        true => (mine, disk),
        false => (disk, mine),
    };
    gave_way |= moved && holds != was && holds != wants;
    let added = second.iter().filter(|each| of(first, each).is_none());
    for each in first.iter().chain(added) {
        match (of(base, each), of(mine, each), of(disk, each)) {
            (Some(base), Some(mine), Some(disk)) => {
                let (one, gives) = connection(&base, &mine, &disk);
                gave_way |= gives;
                now.push(one);
            }
            // Deleted by one of them: it stays deleted, whatever the other
            // changed.
            (Some(base), Some(mine), None) => gave_way |= mine != base,
            (Some(_), None, Some(_)) => {}
            (None, Some(mine), Some(disk)) => {
                gave_way |= mine != disk;
                now.push(disk);
            }
            (None, Some(one), None) | (None, None, Some(one)) => now.push(one),
            (_, None, None) => {}
        }
    }
    Merged { now, gave_way }
}

fn connection(
    base: &SavedConnection,
    mine: &SavedConnection,
    disk: &SavedConnection,
) -> (SavedConnection, bool) {
    let rest = |of: &SavedConnection| SavedConnection {
        agents: Default::default(),
        ..of.clone()
    };
    let (mut now, mut gave_way) = stands(&rest(base), &rest(mine), &rest(disk));
    // Made read-only here, as another changed something else of it: nothing
    // may be proposed on it either.
    if gave_way && mine.read_only != base.read_only && mine.read_only == Some(true) {
        now.read_only = Some(true);
    }
    let (base, mine, disk) = (&base.agents, &mine.agents, &disk.agents);
    let mut part = |gives: bool| {
        gave_way |= gives;
        gives
    };
    let (mut access, gives) = stands(&base.access, &mine.access, &disk.access);
    if part(gives) {
        access = mine.access.min(disk.access);
    }
    let (mut rows, gives) = stands(&base.rows, &mine.rows, &disk.rows);
    if part(gives) {
        rows = mine.rows.min(disk.rows);
    }
    let (mut timeout_secs, gives) =
        stands(&base.timeout_secs, &mine.timeout_secs, &disk.timeout_secs);
    if part(gives) {
        timeout_secs = mine.timeout_secs.min(disk.timeout_secs);
    }
    let (tables, gives) = stands(&base.tables, &mine.tables, &disk.tables);
    // Two lists of hidden tables cannot be told to be one: nothing is read
    // until the person looks.
    if part(gives) {
        access = crate::connections::AgentAccess::Off;
    }
    let (mut masked, gives) = stands(&base.masked, &mine.masked, &disk.masked);
    if part(gives) {
        for column in &mine.masked {
            if !masked.contains(column) {
                masked.push(column.clone());
            }
        }
    }
    let (mut proposals, gives) = stands(&base.proposals, &mine.proposals, &disk.proposals);
    if part(gives) {
        proposals = match (&mine.proposals, &disk.proposals) {
            (Some(mine), Some(disk)) => mine.narrowed_to(disk),
            (None, _) | (_, None) => None,
        };
    }
    let (mut keys, gives) = stands(&base.keys, &mine.keys, &disk.keys);
    if part(gives) {
        keys = match (&mine.keys, &disk.keys) {
            (Some(mine), Some(disk)) => mine.meet(disk),
            (None, _) | (_, None) => None,
        };
    }
    // Made another type by one of them: it has no keys to read.
    match now.spec.driver {
        Driver::Redis => {}
        Driver::Postgres
        | Driver::MySql
        | Driver::Sqlite
        | Driver::BigQuery
        | Driver::Files
        | Driver::ClickHouse => keys = None,
    }
    now.agents = crate::connections::Agents {
        access,
        rows,
        timeout_secs,
        tables,
        masked,
        proposals,
        keys,
    };
    (now, gave_way)
}

#[cfg(test)]
pub(super) mod tests;
