//! Running a script typed into the SQL editor: what each statement did,
//! and how a run is told to stop.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::{ColumnMeta, Error, ObjectKind, ObjectRef, Result, Value};

/// How a script's transaction is meant to end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ScriptMode {
    /// One read-only transaction, rolled back whatever the script did.
    #[default]
    ReadOnly,
    /// One read-write transaction: committed when every statement
    /// succeeded, rolled back after the first error, cancel or timeout.
    Write,
    /// One read-write transaction that is always rolled back, whatever
    /// its statements did: what Explain analyze runs a statement that
    /// writes in, to measure it. PostgreSQL only: every other session
    /// refuses it before anything is sent (`ROLLED_BACK_WRITES`).
    WriteRolledBack,
}

impl ScriptMode {
    /// The transaction a run of this mode is in, for a message.
    pub(crate) fn transaction(self) -> &'static str {
        match self {
            Self::ReadOnly => "the read-only transaction",
            Self::Write | Self::WriteRolledBack => "the transaction",
        }
    }
}

/// Why a session other than PostgreSQL's refuses a
/// [`ScriptMode::WriteRolledBack`] run.
pub(crate) const ROLLED_BACK_WRITES: &str =
    "a run that writes and is rolled back runs on PostgreSQL only";

/// Why a statement the guard refused cannot run in a script of `mode`.
pub(crate) fn refusal_sentence(mode: &ScriptMode, what: &str) -> String {
    match mode {
        ScriptMode::ReadOnly => format!(
            "Tabletist runs every query in a read-only transaction, so {what} is not allowed"
        ),
        ScriptMode::Write => format!(
            "Tabletist runs and commits the script in one transaction of its own, so {what} is \
             not allowed"
        ),
        ScriptMode::WriteRolledBack => format!(
            "Tabletist runs the statement in a transaction of its own and rolls it back, so \
             {what} is not allowed"
        ),
    }
}

/// What remains of a script's work once its run is over: of the rows and
/// tables its transaction held. What a database keeps outside its
/// transactions no rollback undoes, here as in any client: a sequence a
/// statement advanced, an auto-increment counter an insert drew from.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum ScriptEnd {
    /// The transaction was rolled back: nothing the run did to a row or a
    /// table remains. Every read-only run ends so.
    #[default]
    RolledBack,
    /// Every statement's work is written.
    Committed,
    /// The database committed on its own before the run failed or was
    /// stopped (MySQL, at DDL): the first `committed` statements are
    /// written, the rest is not.
    Partly { committed: usize },
    /// The commit itself failed, and what it would have kept is rolled
    /// back. `committed` is 0 wherever a transaction holds a whole run: then
    /// nothing is written. On MySQL it counts the statements the database
    /// had committed on its own before that, as `Partly` does.
    CommitFailed { error: Error, committed: usize },
}

/// What a script did: one result per statement that started, in order.
/// After an `Error` or `Cancelled` outcome no further statement runs.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ScriptOutcome {
    pub results: Vec<StatementResult>,
    /// A stop or cancel ended the run.
    pub stopped: bool,
    /// How the run's transaction ended.
    pub end: ScriptEnd,
    /// What the database said when it could not undo everything (MySQL's
    /// non-transactional tables), or why the run cannot say that it did (a
    /// MySQL DDL statement that failed is held by no transaction, and may
    /// be applied in part). With it, `RolledBack` and `Partly` no longer
    /// say that the rest is gone.
    pub rollback_warning: Option<String>,
    /// A run that writes only ([`ScriptMode::Write`] or
    /// [`ScriptMode::WriteRolledBack`]): the session could not be put back
    /// after the run and must be closed. `end` still holds.
    pub broken: Option<Error>,
}

impl ScriptOutcome {
    /// Whether a stop or cancel ended the run: a statement was cancelled,
    /// or the run was stopped before any statement began. A script with no
    /// statements is not cancelled.
    pub fn was_cancelled(&self) -> bool {
        self.stopped
            || self
                .results
                .iter()
                .any(|result| result.outcome == StatementOutcome::Cancelled)
    }

    /// Whether every statement that started ran to its end: what a run
    /// that writes needs before it commits.
    pub(crate) fn succeeded(&self) -> bool {
        !self.stopped
            && self.results.iter().all(|result| {
                matches!(
                    result.outcome,
                    StatementOutcome::Rows { .. } | StatementOutcome::Done { .. }
                )
            })
    }

    /// The outcome of a run that writes, once its transaction has ended
    /// and the session was put back, or could not be. The end is known
    /// either way, so it is told: a run that is committed is never shown
    /// as one that may be. A session that could not be put back is closed
    /// for it (`broken`).
    pub(crate) fn put_back(mut self, session: Result<()>) -> Self {
        if let Err(error) = session {
            self.broken = Some(cleanup_failed(ScriptMode::Write, &error));
        }
        self
    }
}

/// One statement's outcome and how long it took.
#[derive(Debug, Clone, PartialEq)]
pub struct StatementResult {
    pub elapsed: Duration,
    pub outcome: StatementOutcome,
}

/// The table a result column was read from, as the database said of the
/// statement. What deleting a SQL editor's result's rows starts from: the
/// statement's text names a table only as the session read the name then.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TableOrigin {
    /// PostgreSQL: the relation's OID (`RowDescription`), which
    /// [`crate::Connection::result_table`] names.
    Oid(u32),
    /// MySQL, MariaDB and SQLite: the table by its database (or attached
    /// database) and its name.
    Named(ObjectRef),
}

/// Where a result column was read from, as the database said: its table
/// and the table's column.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Origin {
    pub table: TableOrigin,
    pub column: ColumnOrigin,
}

/// The table's column a result column was read from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ColumnOrigin {
    /// PostgreSQL: the column's number in its table (`attnum`).
    Number(i16),
    /// MySQL, MariaDB and SQLite: the column's own name, through an alias.
    ///
    /// MySQL and MariaDB name a derived table's or a CTE's column by its
    /// alias, under the table it reads, and a view's by the view's own
    /// column. The origin proves the column only for a statement that reads
    /// one named table ([`crate::sql::shown_table`]).
    Named(String),
}

/// The table a [`TableOrigin`] names, with its kind, as
/// [`crate::Connection::result_table`] finds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResultTable {
    /// The origin this table was found for, as it was asked: what a
    /// column's origin is compared with ([`crate::sql::shown_key`]).
    pub origin: TableOrigin,
    pub object: ObjectRef,
    pub kind: ObjectKind,
    /// A table a save does not write: a PostgreSQL temporary table, a
    /// MySQL `TEMPORARY` one (no catalog lists it), a table of a SQLite
    /// database other than `main`, and a SQLite `main` table that a `temp`
    /// table or view of the same name shadows.
    pub apart: bool,
    /// PostgreSQL: the relation's columns by number (`attnum`, from 1, not
    /// dropped), to read a [`ColumnOrigin::Number`] by. Empty elsewhere.
    pub columns: Vec<(i16, String)>,
    /// MySQL and MariaDB: the session's database (`DATABASE()`), which a
    /// table the statement names without a database is in. The script
    /// guard refuses `USE`, so on the run's own session it is the one the
    /// run had: the caller asks on that session, never on another
    /// connection, whose database may differ. `None` elsewhere, and on a
    /// MySQL session without a database.
    pub session_schema: Option<String>,
}

/// What one statement of a script did.
#[derive(Debug, Clone, PartialEq)]
pub enum StatementOutcome {
    /// At most `limit` rows; `truncated` says more existed.
    Rows {
        columns: Vec<ColumnMeta>,
        rows: Vec<Vec<Value>>,
        truncated: bool,
        /// Where each column was read from, where the database said: empty,
        /// or as long as `columns`. Ask [`StatementOutcome::origin_of`].
        origins: Vec<Option<Origin>>,
    },
    /// A statement without a result set, with the rows it affected when
    /// the database says (`None` when it has no meaningful count), and the
    /// warnings it raised (MySQL counts them; the others have none).
    Done {
        affected: Option<u64>,
        warnings: u16,
    },
    /// The statement failed. `position` is a 1-based character position in
    /// the statement's text (PostgreSQL reports one).
    Error {
        error: Error,
        position: Option<usize>,
    },
    /// Stopped while this statement ran, or before it began (a stop between
    /// statements records the next statement as `Cancelled`). Its rows are
    /// dropped.
    Cancelled,
}

impl StatementOutcome {
    /// Where the result column `column` was read from, where the database
    /// said. `None` for an expression's column, for an outcome that does
    /// not know, and for every outcome without rows.
    pub fn origin_of(&self, column: usize) -> Option<&Origin> {
        match self {
            Self::Rows {
                columns, origins, ..
            } => {
                debug_assert!(
                    origins.is_empty() || origins.len() == columns.len(),
                    "a result's origins are none, or one a column"
                );
                origins.get(column)?.as_ref()
            }
            Self::Done { .. } | Self::Error { .. } | Self::Cancelled => None,
        }
    }

    /// The table the result column `column` was read from, where the
    /// database said.
    pub fn table_of(&self, column: usize) -> Option<&TableOrigin> {
        self.origin_of(column).map(|origin| &origin.table)
    }
}

/// Tells a running script or save to stop: checked between statements,
/// and by SQLite while a script's statement runs. The backend sets it
/// together with the session's cancel.
///
/// One flag per run: a stop cannot be undone, and dropping the run sets it.
#[derive(Debug, Clone, Default)]
pub struct StopFlag(Arc<Flags>);

#[derive(Debug, Default)]
struct Flags {
    stopped: AtomicBool,
    finishing: AtomicBool,
}

impl StopFlag {
    /// A flag that is not stopped.
    pub fn new() -> Self {
        Self::default()
    }

    /// Stops every run holding this flag or a clone of it. Says whether
    /// this call was the first to stop it, so of a user's cancel and a
    /// timeout only one is the reason the run stopped.
    pub fn stop(&self) -> bool {
        !self.0.stopped.swap(true, Ordering::SeqCst)
    }

    /// Whether [`StopFlag::stop`] was called.
    pub fn is_stopped(&self) -> bool {
        self.0.stopped.load(Ordering::SeqCst)
    }

    /// Set by the driver when the run's cleanup begins: a cancel sent after
    /// this could land on the cleanup instead of a statement, so the backend
    /// stops repeating its cancel.
    pub fn finish(&self) {
        self.0.finishing.store(true, Ordering::SeqCst);
    }

    /// Whether the run's cleanup has begun (see [`StopFlag::finish`]).
    pub fn is_finishing(&self) -> bool {
        self.0.finishing.load(Ordering::SeqCst)
    }
}

/// A statement's failure as its outcome: a cancel is `Cancelled`, a lost
/// session ends the whole run, anything else is the statement's error.
pub(crate) fn statement_failed(error: Error, position: Option<usize>) -> Result<StatementOutcome> {
    match error {
        Error::Cancelled => Ok(StatementOutcome::Cancelled),
        error if error.is_connection_lost() => Err(error),
        error => Ok(StatementOutcome::Error { error, position }),
    }
}

/// A cleanup failure closes the session: it may still be inside the
/// script's transaction.
pub(crate) fn cleanup_failed(mode: ScriptMode, error: &Error) -> Error {
    Error::ConnectionLost(format!("could not end {}: {error}", mode.transaction()))
}

/// A transaction that could not start closes the session: the next run
/// would fail the same way.
pub(crate) fn cannot_start(mode: ScriptMode, error: &Error) -> Error {
    Error::ConnectionLost(format!("could not start {}: {error}", mode.transaction()))
}

/// What a `COMMIT` answered with a cancel means for a run that writes,
/// from whether the session is still inside the run's transaction. Inside
/// it, nothing was committed, and the rollback that follows undoes the
/// run: `Ok`. Outside it, the database does not say which way the commit
/// went, and neither does the run: its error, which closes the session. So
/// does not knowing where the session stands.
pub(crate) fn cancelled_commit(inside: Result<bool>) -> Result<()> {
    match inside {
        Ok(true) => Ok(()),
        Ok(false) => Err(Error::ConnectionLost(
            "a cancel landed on the commit, and the database does not say whether it went through"
                .into(),
        )),
        Err(error) if error.is_connection_lost() => Err(error),
        Err(error) => Err(cleanup_failed(ScriptMode::Write, &error)),
    }
}

/// Runs a cleanup step again once when a cancel meant for a statement
/// landed on it instead: `retry_cancelled!(rollback(&client))` evaluates
/// the expression (a future of `Result<T>`) a second time. A macro, not a
/// function taking an async closure: a closure borrowing the connection
/// makes the run's future not `Send`, and the backend spawns it.
macro_rules! retry_cancelled {
    ($step:expr) => {
        match $step.await {
            Err($crate::Error::Cancelled) => $step.await,
            other => other,
        }
    };
}
pub(crate) use retry_cancelled;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stopping_and_finishing_are_separate_and_shared_by_clones() {
        let flag = StopFlag::new();
        let clone = flag.clone();
        assert!(!flag.is_stopped() && !flag.is_finishing());
        clone.finish();
        assert!(flag.is_finishing());
        assert!(!flag.is_stopped());
        clone.stop();
        assert!(flag.is_stopped());
        assert!(flag.is_finishing());
    }

    #[test]
    fn an_outcome_starts_rolled_back_and_whole() {
        let outcome = ScriptOutcome::default();
        assert_eq!(outcome.end, ScriptEnd::RolledBack);
        assert_eq!(outcome.rollback_warning, None);
        assert_eq!(outcome.broken, None);
        assert_eq!(ScriptMode::default(), ScriptMode::ReadOnly);
    }

    #[test]
    fn a_run_whose_session_could_not_be_put_back_keeps_its_end() {
        let committed = ScriptOutcome {
            end: ScriptEnd::Committed,
            ..ScriptOutcome::default()
        };
        assert_eq!(committed.clone().put_back(Ok(())), committed);
        let told = committed.put_back(Err(Error::query("no")));
        assert_eq!(told.end, ScriptEnd::Committed);
        let broken = told.broken.expect("the session is to be closed");
        assert!(broken.is_connection_lost());
        assert_eq!(
            broken.to_string(),
            "the connection was lost: could not end the transaction: no"
        );
    }

    #[test]
    fn a_run_succeeded_when_every_statement_ran_to_its_end() {
        let result = |outcome| StatementResult {
            elapsed: Duration::ZERO,
            outcome,
        };
        let done = StatementOutcome::Done {
            affected: Some(1),
            warnings: 0,
        };
        let failed = StatementOutcome::Error {
            error: Error::query("no"),
            position: None,
        };
        let of = |outcomes: Vec<StatementOutcome>, stopped| ScriptOutcome {
            results: outcomes.into_iter().map(result).collect(),
            stopped,
            ..ScriptOutcome::default()
        };
        assert!(of(vec![done.clone(), done.clone()], false).succeeded());
        assert!(of(Vec::new(), false).succeeded());
        assert!(!of(vec![done.clone(), failed], false).succeeded());
        assert!(!of(vec![done.clone(), StatementOutcome::Cancelled], true).succeeded());
        // Stopped after its last statement.
        assert!(!of(vec![done], true).succeeded());
    }

    #[test]
    fn a_cancelled_commit_is_rolled_back_only_while_its_transaction_is_open() {
        // Still inside: nothing was committed, and the rollback undoes it.
        assert_eq!(cancelled_commit(Ok(true)), Ok(()));
        // Outside: committed or not, the database does not say. The run
        // must not say either, so it ends as an error that closes the
        // session.
        let unknown = cancelled_commit(Ok(false)).unwrap_err();
        assert!(unknown.is_connection_lost());
        assert_eq!(
            unknown.to_string(),
            "the connection was lost: a cancel landed on the commit, and the database does not \
             say whether it went through"
        );
        // Not knowing where the session stands is no better.
        let unasked = cancelled_commit(Err(Error::query("no"))).unwrap_err();
        assert!(unasked.is_connection_lost());
        assert_eq!(
            unasked.to_string(),
            "the connection was lost: could not end the transaction: no"
        );
        let lost = Error::ConnectionLost("reset".into());
        assert_eq!(cancelled_commit(Err(lost.clone())), Err(lost));
    }

    #[test]
    fn a_failed_start_or_end_names_the_modes_transaction() {
        let error = Error::query("no");
        for (mode, start, end) in [
            (
                ScriptMode::ReadOnly,
                "the connection was lost: could not start the read-only transaction: no",
                "the connection was lost: could not end the read-only transaction: no",
            ),
            (
                ScriptMode::Write,
                "the connection was lost: could not start the transaction: no",
                "the connection was lost: could not end the transaction: no",
            ),
        ] {
            assert_eq!(cannot_start(mode, &error).to_string(), start);
            assert_eq!(cleanup_failed(mode, &error).to_string(), end);
        }
    }

    #[test]
    fn only_the_first_stop_says_it_stopped_the_run() {
        let flag = StopFlag::new();
        let clone = flag.clone();
        assert!(clone.stop());
        assert!(!flag.stop());
        assert!(!clone.stop());
        assert!(flag.is_stopped());
    }
}

#[cfg(test)]
mod origin_tests {
    use super::*;
    use crate::{ColumnMeta, ObjectRef, ValueKind};

    fn column(name: &str) -> ColumnMeta {
        ColumnMeta {
            name: name.into(),
            type_name: String::new(),
            kind: ValueKind::Other,
        }
    }

    #[test]
    fn a_column_says_where_it_was_read_from_only_where_the_database_said_it() {
        let users = TableOrigin::Named(ObjectRef::new("main", "users"));
        let origin = Origin {
            table: users.clone(),
            column: ColumnOrigin::Named("email".into()),
        };
        let rows = StatementOutcome::Rows {
            columns: vec![column("id"), column("next")],
            rows: Vec::new(),
            truncated: false,
            origins: vec![Some(origin.clone()), None],
        };
        assert_eq!(rows.origin_of(0), Some(&origin));
        assert_eq!(rows.table_of(0), Some(&users));
        assert_eq!(rows.origin_of(1), None);
        assert_eq!(rows.table_of(1), None);
        assert_eq!(rows.origin_of(2), None);
        assert_eq!(rows.table_of(2), None);
        // An outcome that does not know says nothing of any column.
        let unknown = StatementOutcome::Rows {
            columns: vec![column("id")],
            rows: Vec::new(),
            truncated: false,
            origins: Vec::new(),
        };
        assert_eq!(unknown.origin_of(0), None);
        assert_eq!(unknown.table_of(0), None);
        assert_eq!(StatementOutcome::Cancelled.origin_of(0), None);
        assert_eq!(StatementOutcome::Cancelled.table_of(0), None);
    }
}
