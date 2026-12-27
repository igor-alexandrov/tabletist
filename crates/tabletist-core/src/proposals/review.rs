//! What the app is given of proposals (spec §12): copies made by the
//! backend for the person's inbox and review, bounded, with no connection
//! spec, secret, command line or held plan in them. A [`Card`] holds no
//! value and no SQL; a [`Review`] holds what the person checks, and the app
//! drops it once the proposal ends. `Debug` prints counts only.

use std::time::{Instant, SystemTime};

use tabletist_access::proposals::{Outcome, ProposalId, Status};
use tabletist_db::{ObjectRef, Value};

use super::Operation;

/// The monotonic clock shared by the review and the action it asks for.
pub fn now() -> Instant {
    #[cfg(any(test, feature = "testing"))]
    if let Some(now) = REVIEW_TIME.get() {
        return now;
    }
    Instant::now()
}

#[cfg(any(test, feature = "testing"))]
thread_local! {
    static REVIEW_TIME: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
}

/// Run UI frames at a fixed time on this test's thread.
#[cfg(any(test, feature = "testing"))]
pub fn at_time<T>(now: Instant, run: impl FnOnce() -> T) -> T {
    struct Restore(Option<Instant>);
    impl Drop for Restore {
        fn drop(&mut self) {
            REVIEW_TIME.set(self.0);
        }
    }
    let _restore = Restore(REVIEW_TIME.replace(Some(now)));
    run()
}

/// What a program said it is, never checked: shown as claimed.
#[derive(Clone, PartialEq, Eq)]
pub struct Claimed {
    pub agent: String,
    pub project: Option<String>,
}

impl std::fmt::Debug for Claimed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Claimed").finish_non_exhaustive()
    }
}

/// One proposal, as the inbox lists it.
#[derive(Clone, PartialEq)]
pub struct Card {
    pub id: ProposalId,
    /// The digest of the plan the person is shown, and approves.
    pub digest: String,
    /// The saved connection's id.
    pub connection: String,
    /// The connection as programs call it.
    pub connection_name: String,
    /// Its environment's word, where it has one.
    pub environment: Option<String>,
    pub table: ObjectRef,
    /// Each operation it holds, once, with its rows, in [`Operation`]'s
    /// order.
    pub operations: Vec<(Operation, u64)>,
    pub rows: u64,
    pub status: Status,
    pub outcome: Option<Outcome>,
    pub rows_written: Option<u64>,
    pub created: SystemTime,
    pub expires: SystemTime,
    /// `None`: no program's words are kept for it.
    pub by: Option<Claimed>,
}

impl std::fmt::Debug for Card {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Card")
            .field("status", &self.status)
            .field("rows", &self.rows)
            .finish_non_exhaustive()
    }
}

/// A column of the reviewed table.
#[derive(Clone, PartialEq, Eq)]
pub struct Column {
    pub name: String,
    /// Part of the primary key.
    pub key: bool,
    /// Some row's value in it changes.
    pub changed: bool,
}

/// One row: every column before, and after the change. An inserted row
/// has no before, a deleted one no after.
#[derive(Clone, PartialEq)]
pub struct Row {
    pub operation: Operation,
    pub before: Option<Vec<Value>>,
    pub after: Option<Vec<Value>>,
}

/// One keyed change, as the plan writes it.
#[derive(Clone, PartialEq)]
pub enum Sent {
    Update {
        key: Vec<(String, Value)>,
        set: Vec<(String, Value)>,
    },
    Delete {
        key: Vec<(String, Value)>,
    },
    /// Every column, in the table's order.
    Insert {
        values: Vec<(String, Value)>,
    },
}

/// The statement a program sent, exactly, with each of its values and the
/// columns that value stands for.
#[derive(Clone, PartialEq)]
pub struct AsSent {
    pub text: String,
    pub params: Vec<(Value, Vec<String>)>,
}

/// What a statement of the plan is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Opens the transaction and sets its limits.
    Begin,
    /// Holds the table.
    Lock,
    /// Reads the table's identity and shape again, to compare.
    Check,
    /// Reads the rows again, to compare.
    Reread,
    /// Finds no row of a key it inserts.
    Absent,
    /// Writes one row.
    Write,
    /// Reads a written row back.
    ReadBack,
}

/// How the engine's statements write their placeholders.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placeholders {
    /// `$1`, `$2`: PostgreSQL.
    Numbered,
    /// `?`, bound in order: MySQL, MariaDB, SQLite.
    Positional,
}

/// A statement the write runs, with the values bound to its placeholders.
#[derive(Clone, PartialEq)]
pub struct Statement {
    pub step: Step,
    pub text: String,
    pub params: Vec<Value>,
}

/// Where the change is written.
#[derive(Clone, PartialEq, Eq)]
pub struct Target {
    /// The engine's name: PostgreSQL, MySQL or MariaDB, SQLite.
    pub engine: String,
    /// The database the preview read, as its session named it.
    pub database: Option<String>,
    /// The role or account it writes as.
    pub role: Option<String>,
    pub table: ObjectRef,
}

/// A pending proposal, whole, for the person to check.
#[derive(Clone, PartialEq)]
pub struct Review {
    pub card: Card,
    /// The program's words.
    pub reason: String,
    pub target: Target,
    pub columns: Vec<Column>,
    pub rows: Vec<Row>,
    /// The keyed changes the plan writes.
    pub sent: Vec<Sent>,
    /// The statement as the program sent it; `None` for keyed changes.
    pub sql: Option<AsSent>,
    /// How [`Review::statements`] write their placeholders.
    pub placeholders: Placeholders,
    pub statements: Vec<Statement>,
}

impl std::fmt::Debug for Review {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Review")
            .field("card", &self.card)
            .field("columns", &self.columns.len())
            .field("rows", &self.rows.len())
            .field("statements", &self.statements.len())
            .finish_non_exhaustive()
    }
}

// Events that carry these compare whole; a float that is not a number is
// the database's, and compares unequal, as it reads.
impl Eq for Card {}
impl Eq for Review {}

impl Review {
    /// How many cells of updated rows change, in all rows.
    pub fn changed_cells(&self) -> usize {
        self.rows
            .iter()
            .filter_map(|row| row.before.as_ref().zip(row.after.as_ref()))
            .map(|(before, after)| {
                before
                    .iter()
                    .zip(after)
                    .filter(|(before, after)| before != after)
                    .count()
            })
            .sum()
    }
}
