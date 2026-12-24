//! Changes programs propose and the person approves once
//! (`docs/superpowers/specs/2026-12-22-proposed-changes-design.md`).
//!
//! Here: what the person lets programs propose on a connection (the
//! tables, the operations on each, and the limits), as the files ask it
//! and as the approval record grants it ([`crate::approvals::ProposeGrant`]);
//! each proposal's life ([`state`]); and the bounded store that holds
//! proposals in memory and nowhere else ([`store`]). Nothing here reaches
//! a database, and nothing here writes.

use std::fmt;

use serde::{Deserialize, Serialize};
use tabletist_db::agent::TableName;

pub mod review;
pub mod state;
pub mod store;

/// The most rows one proposal may touch, and what a grant starts with.
pub const MAX_ROWS: u32 = tabletist_runtime::access::MAX_PROPOSAL_ROWS;
/// The most bytes of one proposal's values and preview, counted as they
/// come and as they are read.
pub const MAX_BYTES: u32 = 1024 * 1024;
pub const DEFAULT_BYTES: u32 = 256 * 1024;
/// The most proposals pending at once on one connection.
pub const MAX_PENDING: u32 = tabletist_runtime::access::MAX_PROPOSALS_PENDING;
/// How long a proposal waits for the person, at least and at most.
pub const MIN_EXPIRY_SECS: u32 = 60;
pub const MAX_EXPIRY_SECS: u32 = 3_600;
pub const DEFAULT_EXPIRY_SECS: u32 = 900;
/// The most tables one connection's grant names.
pub const MAX_TABLES: usize = 100;

/// A kind of change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Operation {
    Insert,
    Update,
    Delete,
}

impl Operation {
    pub const ALL: [Self; 3] = [Self::Insert, Self::Update, Self::Delete];

    pub fn key(self) -> &'static str {
        match self {
            Self::Insert => "insert",
            Self::Update => "update",
            Self::Delete => "delete",
        }
    }
}

/// One table programs may propose changes to, and which.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "WrittenTable", into = "WrittenTable")]
pub struct AllowedTable {
    /// With its schema (`main` on SQLite, the database on MySQL): a name
    /// without one would be looked up wherever the session looks.
    pub table: TableName,
    /// At least one, each once, in [`Operation`]'s order.
    pub operations: Vec<Operation>,
}

/// An [`AllowedTable`] as the files and the record write it.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct WrittenTable {
    table: String,
    operations: Vec<Operation>,
}

impl TryFrom<WrittenTable> for AllowedTable {
    type Error = String;

    fn try_from(written: WrittenTable) -> Result<Self, String> {
        let table: TableName = written
            .table
            .parse()
            .map_err(|why: String| format!("a table {why}"))?;
        let allowed = Self {
            table,
            operations: written.operations,
        };
        allowed.check()?;
        Ok(allowed)
    }
}

impl From<AllowedTable> for WrittenTable {
    fn from(allowed: AllowedTable) -> Self {
        Self {
            table: allowed.table.to_string(),
            operations: allowed.operations,
        }
    }
}

impl AllowedTable {
    fn check(&self) -> Result<(), String> {
        if self.table.schema.is_none() {
            return Err(format!(
                "the table {} names no schema; a table programs may propose changes to is \
                 named with its schema",
                self.table
            ));
        }
        if self.operations.is_empty() {
            return Err(format!("the table {} allows no operation", self.table));
        }
        if !self.operations.windows(2).all(|pair| pair[0] < pair[1]) {
            return Err(format!(
                "the table {}'s operations are not insert, update and delete in that order, \
                 each at most once",
                self.table
            ));
        }
        Ok(())
    }

    pub fn allows(&self, operation: Operation) -> bool {
        self.operations.contains(&operation)
    }
}

/// How much proposals on a connection may take.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    pub rows: u32,
    pub bytes: u32,
    pub pending: u32,
    pub expiry_secs: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            rows: MAX_ROWS,
            bytes: DEFAULT_BYTES,
            pending: MAX_PENDING,
            expiry_secs: DEFAULT_EXPIRY_SECS,
        }
    }
}

impl Limits {
    /// What is wrong with them, where something is.
    pub fn check(self) -> Result<(), String> {
        let within =
            |key: &str, value: u32, least: u32, most: u32| match (least..=most).contains(&value) {
                true => Ok(()),
                false => Err(format!("{key} is out of its range, {least} to {most}")),
            };
        within("rows", self.rows, 1, MAX_ROWS)?;
        within("bytes", self.bytes, 1, MAX_BYTES)?;
        within("pending", self.pending, 1, MAX_PENDING)?;
        within(
            "expiry_secs",
            self.expiry_secs,
            MIN_EXPIRY_SECS,
            MAX_EXPIRY_SECS,
        )
    }

    /// The least of both, limit by limit.
    pub fn least(self, other: Self) -> Self {
        Self {
            rows: self.rows.min(other.rows),
            bytes: self.bytes.min(other.bytes),
            pending: self.pending.min(other.pending),
            expiry_secs: self.expiry_secs.min(other.expiry_secs),
        }
    }

    /// Whether none is above `other`'s.
    pub fn within(self, other: Self) -> bool {
        self.least(other) == self
    }
}

/// What programs may propose on one connection: the tables, the
/// operations on each, and the limits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Proposals {
    pub tables: Vec<AllowedTable>,
    pub limits: Limits,
}

impl Proposals {
    /// Every rule: at least one table, at most [`MAX_TABLES`], none twice,
    /// each with its schema and operations, and limits in their ranges.
    pub fn check(&self) -> Result<(), String> {
        if self.tables.is_empty() {
            return Err("it names no table".into());
        }
        if self.tables.len() > MAX_TABLES {
            return Err(format!("it names more than {MAX_TABLES} tables"));
        }
        for (at, allowed) in self.tables.iter().enumerate() {
            allowed.check()?;
            if self.tables[..at]
                .iter()
                .any(|earlier| earlier.table == allowed.table)
            {
                return Err(format!("it names the table {} twice", allowed.table));
            }
        }
        self.limits.check()
    }

    /// The table's entry, compared exactly (schema and name as written).
    pub fn table(&self, table: &TableName) -> Option<&AllowedTable> {
        self.tables.iter().find(|allowed| allowed.table == *table)
    }

    /// Whether `operation` on `table` may be proposed.
    pub fn allows(&self, table: &TableName, operation: Operation) -> bool {
        self.table(table)
            .is_some_and(|allowed| allowed.allows(operation))
    }

    /// Whether `operation` may be proposed on `object`, a table as the
    /// catalog names it. An entry with its schema names that schema
    /// exactly; one without names the table a request found in the
    /// connection's own schema (`home`, where the request named none), and
    /// no other. Names are the catalog's, compared exactly: an entry in
    /// other letters allows nothing.
    pub fn allows_resolved(
        &self,
        object: &tabletist_db::ObjectRef,
        home: bool,
        operation: Operation,
    ) -> bool {
        self.tables.iter().any(|allowed| {
            allowed.allows(operation)
                && allowed.table.name == object.name
                && match &allowed.table.schema {
                    Some(schema) => *schema == object.schema,
                    None => home,
                }
        })
    }

    /// Whether these ask nothing `other` does not give: each table's
    /// operations among its operations there, and each limit no higher.
    pub fn within(&self, other: &Self) -> bool {
        self.limits.within(other.limits)
            && self.tables.iter().all(|allowed| {
                allowed
                    .operations
                    .iter()
                    .all(|operation| other.allows(&allowed.table, *operation))
            })
    }

    /// What both give: the tables and operations of both, and the least of
    /// the limits. `None` where no operation of any table is left.
    pub fn narrowed_to(&self, other: &Self) -> Option<Self> {
        let tables: Vec<AllowedTable> = self
            .tables
            .iter()
            .filter_map(|allowed| {
                let operations: Vec<Operation> = allowed
                    .operations
                    .iter()
                    .copied()
                    .filter(|operation| other.allows(&allowed.table, *operation))
                    .collect();
                (!operations.is_empty()).then(|| AllowedTable {
                    table: allowed.table.clone(),
                    operations,
                })
            })
            .collect();
        (!tables.is_empty()).then(|| Self {
            tables,
            limits: self.limits.least(other.limits),
        })
    }
}

/// Why programs may not propose changes on a connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotProposable {
    /// Off for programs: the connection does not exist to them.
    Unknown,
    /// Published queries only.
    OperationsOnly,
    /// Read, and proposals are off, for this reason.
    Off(Off),
    /// The engine takes no proposals.
    NotSupported,
}

/// Why proposals are off on a connection that programs may read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Off {
    /// The files do not ask for them.
    NotAsked,
    /// The record is not anchored in the keyring: proposals are granted
    /// only by a verified record, never by what a session kept.
    Unanchored,
    /// The record grants none, or none for the target, guards,
    /// environment or writable state the connection has now.
    NotGranted,
    /// Production, or no environment.
    Environment,
    /// Read-only, by the person's setting, the environment's default or a
    /// rule of the administrator's.
    ReadOnly,
    /// The administrator's policy forbids them, or could not be read.
    Administrator,
}

impl NotProposable {
    /// The refusal's code, as a program is told it.
    pub fn code(self) -> &'static str {
        match self {
            Self::Unknown => tabletist_access::code::UNKNOWN_CONNECTION,
            Self::OperationsOnly => tabletist_access::code::OPERATIONS_ONLY,
            Self::Off(_) => "proposals_off",
            Self::NotSupported => tabletist_access::code::NOT_SUPPORTED,
        }
    }
}

impl fmt::Display for Off {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NotAsked => "proposals are not turned on for this connection",
            Self::Unanchored => {
                "proposals need approvals kept in the system keyring, which could not be read"
            }
            Self::NotGranted => "proposals on this connection are not approved as it is now",
            Self::Environment => {
                "proposals are taken only on a connection labelled local, dev or staging"
            }
            Self::ReadOnly => "the connection is read-only",
            Self::Administrator => "your administrator's policy does not allow proposals here",
        })
    }
}

#[cfg(test)]
mod tests;
