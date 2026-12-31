//! A change a program proposes, as Tabletist checks it, previews it and,
//! once a person approves it, writes it: one table, keyed rows, one
//! transaction (the design's §4 to §9).
//!
//! A proposal is keyed changes (inserts, updates and deletes, each naming
//! its row by its whole primary key), or one statement (`INSERT … VALUES`,
//! `UPDATE … WHERE`, `DELETE … WHERE`) with its values, read by [`sql`].
//!
//! [`preview`] reads, in one read-only snapshot, the table's identity, its
//! shape and its effects (the **pins**) and every row the change touches,
//! and builds the [`ChangePlan`]: every statement that will run, each with
//! its bound values. A statement's rows are found by its own condition,
//! rebuilt with its names quoted and its values bound, and the plan
//! changes each of them by its key: the statement sent never runs.
//! Nothing is written and nothing waits for a person.
//!
//! [`apply`] runs that plan and no other statement, on a session opened for
//! the approval: lock first, the pins read again and compared whole, the
//! rows read again under the lock (by their keys, or by the statement's
//! condition) and compared whole with those reviewed, the keys to insert
//! found absent, the keyed statements, each row read back, then `COMMIT`.
//! Anything that differs rolls everything back and says so. Two
//! admissions, before the first change and before `COMMIT`, ask the caller
//! whether it may go on.
//!
//! Nothing here names a value, a key, a table or a column in what it says:
//! [`Refused`] and [`Applied`] carry closed words and database codes only,
//! and every type that holds values prints counts in `Debug`.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use crate::agent::Hidden;
use crate::{Dialect, ObjectRef, Sql, Value};

mod mysql;
mod pg;
mod session;
pub mod sql;
mod sqlite;

#[cfg(test)]
mod tests;

pub(crate) use session::Session;

/// The most changes one proposal names, or rows one statement touches.
pub const MAX_CHANGES: usize = 100;
/// The longest name a request may give a schema, table or column, in
/// bytes: longer than any the three engines keep (63, 64), with room.
pub const MAX_NAME_BYTES: usize = 256;
/// The most columns one change may name, key and set together.
pub const MAX_COLUMNS_PER_CHANGE: usize = 256;
/// The most a whole plan may hold, statements, values and rows, as its
/// canonical JSON (what is digested and shown).
pub const MAX_PLAN_BYTES: usize = 8 * 1024 * 1024;

/// A value a program sends: JSON's `null`, an integer, or a string.
#[derive(Clone, PartialEq, Eq)]
pub enum Scalar {
    Null,
    Int(i64),
    Text(String),
}

impl std::fmt::Debug for Scalar {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Null => "Null",
            Self::Int(_) => "Int(..)",
            Self::Text(_) => "Text(..)",
        })
    }
}

impl Scalar {
    /// Its bytes, as the limits count them.
    pub fn bytes(&self) -> usize {
        match self {
            Self::Null => 0,
            Self::Int(_) => 8,
            Self::Text(text) => text.len(),
        }
    }

    fn json(&self) -> serde_json::Value {
        match self {
            Self::Null => serde_json::Value::Null,
            Self::Int(number) => (*number).into(),
            Self::Text(text) => text.clone().into(),
        }
    }

    /// As a statement binds it, and as the review shows it.
    pub fn value(&self) -> Value {
        match self {
            Self::Null => Value::Null,
            Self::Int(number) => Value::Int(*number),
            Self::Text(text) => Value::Text(text.as_str().into()),
        }
    }
}

/// What a change does to its table: what a grant allows, table by table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Operation {
    Insert,
    Update,
    Delete,
}

impl Operation {
    /// Its word in a status and the plan's JSON.
    pub fn key(self) -> &'static str {
        match self {
            Self::Insert => "insert",
            Self::Update => "update",
            Self::Delete => "delete",
        }
    }
}

/// A column's name and the value a change gives it.
type Named = (String, Scalar);

/// One change of a proposal, naming its row by its whole primary key.
#[derive(Clone, PartialEq)]
pub enum Change {
    /// One row given new values.
    Update {
        key: Vec<(String, Scalar)>,
        set: Vec<(String, Scalar)>,
    },
    /// One row taken away.
    Delete { key: Vec<(String, Scalar)> },
    /// One row added, every column of the table given its value.
    Insert { values: Vec<(String, Scalar)> },
}

impl std::fmt::Debug for Change {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Update { key, set } => f
                .debug_struct("Update")
                .field("key", &key.len())
                .field("set", &set.len())
                .finish(),
            Self::Delete { key } => f.debug_struct("Delete").field("key", &key.len()).finish(),
            Self::Insert { values } => f
                .debug_struct("Insert")
                .field("values", &values.len())
                .finish(),
        }
    }
}

impl Change {
    pub fn operation(&self) -> Operation {
        match self {
            Self::Update { .. } => Operation::Update,
            Self::Delete { .. } => Operation::Delete,
            Self::Insert { .. } => Operation::Insert,
        }
    }

    /// Every value it names, key included.
    fn scalars(&self) -> impl Iterator<Item = &(String, Scalar)> {
        let (first, second): (&[Named], &[Named]) = match self {
            Self::Update { key, set } => (key, set),
            Self::Delete { key } => (key, &[]),
            Self::Insert { values } => (values, &[]),
        };
        first.iter().chain(second)
    }
}

/// Keyed changes to one table, as a program asked for them.
#[derive(Clone, PartialEq)]
pub struct Request {
    /// `None`: the session's own schema (PostgreSQL's current schema,
    /// MySQL's database, SQLite's `main`).
    pub schema: Option<String>,
    pub table: String,
    pub changes: Vec<Change>,
}

impl std::fmt::Debug for Request {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Request")
            .field("changes", &self.changes.len())
            .finish_non_exhaustive()
    }
}

/// One statement, as a program sent it, with its values in order.
#[derive(Clone, PartialEq)]
pub struct SqlRequest {
    pub text: String,
    pub params: Vec<Scalar>,
}

impl std::fmt::Debug for SqlRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SqlRequest")
            .field("params", &self.params.len())
            .finish_non_exhaustive()
    }
}

/// What a program proposes.
#[derive(Debug, Clone, PartialEq)]
pub enum Proposal {
    Changes(Request),
    Sql(SqlRequest),
}

/// What the plan was made from, as the person is shown it ("As sent"):
/// keyed changes (the plan's own `changes`), or the statement and its
/// values exactly as sent.
#[derive(Clone, PartialEq)]
pub enum Source {
    Changes,
    Sql {
        text: String,
        params: Vec<Scalar>,
        /// For each value, the columns it stands for in the statement.
        columns: Vec<Vec<String>>,
    },
}

impl std::fmt::Debug for Source {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Changes => f.write_str("Changes"),
            Self::Sql { params, .. } => f
                .debug_struct("Sql")
                .field("params", &params.len())
                .finish_non_exhaustive(),
        }
    }
}

/// The limits of a proposal, from the grant in force.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bounds {
    /// The most rows it may touch.
    pub rows: u32,
    /// The most bytes of values, as sent and as previewed.
    pub bytes: u32,
}

/// Why a proposal was not made. The words are the program's, and name no
/// table, column, key or value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// The grant in force allows no such operation on the table.
    NotGranted,
    /// A statement that is not one of the subset, or that does not take
    /// the values sent: as written, whatever the table.
    InvalidStatement(&'static str),
    /// Outside what may be proposed of this table: a key that is not the
    /// primary key, a column set twice, a value of the wrong kind, an
    /// operation the session's user may not run.
    NotAllowed(&'static str),
    /// The table is hidden from programs.
    TableHidden,
    /// The engine, the table's kind or a column's type is not supported,
    /// or a column of the table is masked.
    NotSupported(&'static str),
    /// Writing would do more than the rows named: a trigger, a rule, a
    /// cascade, a generated value, a function of the user's.
    SideEffects(&'static str),
    /// What would rule the effects out cannot be seen by this user.
    MetadataNotVisible(&'static str),
    /// A key names no row, or a statement matches none.
    UnknownRow,
    /// More rows than the grant allows.
    TooManyRows,
    /// More bytes than the grant allows.
    TooLarge,
    /// The database refused a read, or the session was lost.
    Failed(Failure),
}

/// Why a step failed, as far as a program may know it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// A lock was held by another for as long as the plan may wait.
    Busy,
    /// A statement ran out of time.
    Timeout,
    /// Stopped.
    Cancelled,
    /// The session was lost.
    Lost,
    /// The database refused, with its code where it gave one (SQLSTATE,
    /// MySQL's error number, SQLite's extended result code).
    Database(Option<String>),
    /// What a statement did is not what the plan says it does: a count, a
    /// warning, a row read back.
    UnexpectedEffect,
}

/// How a column is read and written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColumnKind {
    /// A signed integer, with its range.
    Integer {
        min: i64,
        max: i64,
    },
    Text,
    /// Carried in the rows and compared, never written or filtered on.
    Other,
}

/// A column of the table, as the preview found it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanColumn {
    pub name: String,
    pub kind: ColumnKind,
    pub nullable: bool,
}

/// The statements a plan runs, in their order, each with its values.
#[derive(Clone, PartialEq)]
pub struct Statements {
    /// What opens the write's transaction and sets its limits.
    pub begin: Vec<String>,
    /// What holds the table before anything else is read.
    pub lock: Vec<Sql>,
    /// The table's identity, shape and effects: read again under the lock
    /// and compared with `pinned`, whole.
    pub pins: Vec<Sql>,
    /// What `pins` read in the preview.
    pub pinned: Vec<Vec<Vec<Value>>>,
    /// How many rows the keys (or the statement's condition) find and the
    /// bytes of their cells, read before the rows themselves, under the
    /// lock: compared with `sized`. `None`: the plan only inserts.
    pub size: Option<Sql>,
    /// What `size` read in the preview.
    pub sized: Vec<Vec<Value>>,
    /// The rows read again, under the lock, in key order. `None`: the plan
    /// only inserts.
    pub reread: Option<Sql>,
    /// The keys the plan inserts, read under the lock: none may be found.
    pub absent: Option<Sql>,
    /// The keyed statements, one row each.
    pub changes: Vec<Sql>,
    /// Each changed row read back by its key, one for each change.
    pub readback: Vec<Sql>,
}

impl std::fmt::Debug for Statements {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Statements")
            .field("lock", &self.lock.len())
            .field("pins", &self.pins.len())
            .field("changes", &self.changes.len())
            .finish_non_exhaustive()
    }
}

/// What will be written, exactly, and under which conditions. Built once,
/// never changed; a different change is another plan.
#[derive(Clone)]
pub struct ChangePlan {
    pub dialect: Dialect,
    /// The table, as the catalog spells it.
    pub table: ObjectRef,
    /// Every column of the table, in its order.
    pub columns: Vec<PlanColumn>,
    /// The primary key's columns, in key order.
    pub key: Vec<String>,
    /// What the program sent.
    pub source: Source,
    /// The keyed changes, in the order they run: first each row read
    /// (updated or deleted), in key order, as `rows` holds them; then each
    /// row inserted, in key order, as `inserted` holds them.
    pub changes: Vec<Change>,
    /// Each row updated or deleted, as the preview read it, every column.
    pub rows: Vec<Vec<Value>>,
    /// Each of `rows` as it must read once written: `None` for one deleted.
    pub after: Vec<Option<Vec<Value>>>,
    /// Each row inserted, as it must read once written.
    pub inserted: Vec<Vec<Value>>,
    pub statements: Statements,
    /// SQLite: the file the preview read, which the write must find at
    /// the same path (see `sqlite::file_id` for what it cannot tell).
    file: Option<crate::sqlite::file_id::OpenedFile>,
}

impl std::fmt::Debug for ChangePlan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChangePlan")
            .field("dialect", &self.dialect)
            .field("columns", &self.columns.len())
            .field("rows", &self.rows.len())
            .field("inserted", &self.inserted.len())
            .field("statements", &self.statements)
            .finish_non_exhaustive()
    }
}

impl PartialEq for ChangePlan {
    fn eq(&self, other: &Self) -> bool {
        self.canonical() == other.canonical()
    }
}

/// Where a plan writes, as its preview's session found it: what the
/// person is shown as the target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seen {
    /// The engine's name, as its makers write it.
    pub engine: &'static str,
    /// PostgreSQL's database, MySQL's (the table's schema), or the path
    /// of SQLite's file.
    pub database: Option<String>,
    /// The role or account the write runs as; SQLite has none.
    pub role: Option<String>,
}

impl ChangePlan {
    /// How many rows it writes.
    pub fn row_count(&self) -> usize {
        self.rows.len() + self.inserted.len()
    }

    /// How many rows each operation writes.
    pub fn counts(&self) -> Vec<(Operation, usize)> {
        let mut counts: Vec<(Operation, usize)> = Vec::new();
        for change in &self.changes {
            let operation = change.operation();
            match counts.iter_mut().find(|(each, _)| *each == operation) {
                Some((_, count)) => *count += 1,
                None => counts.push((operation, 1)),
            }
        }
        counts.sort();
        counts
    }

    /// The database and the role the preview read as, from the pins that
    /// the write reads again and compares whole.
    pub fn seen(&self) -> Seen {
        let pinned = |at: usize, column: usize| -> Option<String> {
            match self.statements.pinned.get(at)?.first()?.get(column)? {
                Value::Text(text) => Some(text.to_string()),
                Value::Null
                | Value::Bool(_)
                | Value::Int(_)
                | Value::Float(_)
                | Value::Bytes(_) => None,
            }
        };
        match self.dialect {
            // 1: current_user, the database's OID, its name.
            Dialect::Postgres => Seen {
                engine: "PostgreSQL",
                database: pinned(1, 2),
                role: pinned(1, 0),
            },
            // 1: CURRENT_USER() first, then MySQL's server UUID, or
            // MariaDB's server id and host name.
            Dialect::MySql => Seen {
                engine: match self.statements.pinned.get(1).and_then(|rows| rows.first()) {
                    Some(row) if row.len() == 3 => "MariaDB",
                    Some(_) | None => "MySQL",
                },
                database: Some(self.table.schema.clone()),
                role: pinned(1, 0),
            },
            Dialect::Sqlite => Seen {
                engine: "SQLite",
                database: self
                    .file
                    .as_ref()
                    .map(|file| file.path().display().to_string()),
                role: None,
            },
            Dialect::BigQuery | Dialect::DuckDb | Dialect::ClickHouse => Seen {
                engine: "",
                database: None,
                role: None,
            },
        }
    }

    /// The plan as canonical JSON, statements and values included: what
    /// its digest is taken of. Keys are written in one order, and every
    /// value says its kind.
    pub fn canonical(&self) -> serde_json::Value {
        let sql = |sql: &Sql| {
            serde_json::json!({
                "text": sql.text,
                "params": sql.params.iter().map(value_json).collect::<Vec<_>>(),
            })
        };
        let rows = |rows: &[Vec<Value>]| {
            rows.iter()
                .map(|row| row.iter().map(value_json).collect::<Vec<_>>())
                .collect::<Vec<_>>()
        };
        let statements = &self.statements;
        serde_json::json!({
            "dialect": format!("{:?}", self.dialect),
            "table": [self.table.schema, self.table.name],
            "columns": self.columns.iter().map(|column| serde_json::json!([
                column.name,
                match column.kind {
                    ColumnKind::Integer { min, max } => serde_json::json!(["integer", min, max]),
                    ColumnKind::Text => serde_json::json!(["text"]),
                    ColumnKind::Other => serde_json::json!(["other"]),
                },
                column.nullable,
            ])).collect::<Vec<_>>(),
            "key": self.key,
            "source": match &self.source {
                Source::Changes => serde_json::json!("changes"),
                Source::Sql { text, params, columns } => serde_json::json!({
                    "sql": text,
                    "params": params.iter().map(Scalar::json).collect::<Vec<_>>(),
                    "columns": columns,
                }),
            },
            "changes": self.changes.iter().map(|change| {
                let pairs = |pairs: &[(String, Scalar)]| pairs
                    .iter()
                    .map(|(column, value)| serde_json::json!([column, value.json()]))
                    .collect::<Vec<_>>();
                match change {
                    Change::Update { key, set } => serde_json::json!({
                        "operation": "update", "key": pairs(key), "set": pairs(set),
                    }),
                    Change::Delete { key } => serde_json::json!({
                        "operation": "delete", "key": pairs(key),
                    }),
                    Change::Insert { values } => serde_json::json!({
                        "operation": "insert", "values": pairs(values),
                    }),
                }
            }).collect::<Vec<_>>(),
            "rows": rows(&self.rows),
            "after": self.after.iter().map(|after| after.as_deref().map(|row| row.iter().map(value_json).collect::<Vec<_>>())).collect::<Vec<_>>(),
            "inserted": rows(&self.inserted),
            "statements": {
                "begin": statements.begin,
                "lock": statements.lock.iter().map(sql).collect::<Vec<_>>(),
                "pins": statements.pins.iter().map(sql).collect::<Vec<_>>(),
                "pinned": statements.pinned.iter().map(|rows_of| rows(rows_of)).collect::<Vec<_>>(),
                "size": statements.size.as_ref().map(sql),
                "sized": rows(&statements.sized),
                "reread": statements.reread.as_ref().map(sql),
                "absent": statements.absent.as_ref().map(sql),
                "changes": statements.changes.iter().map(sql).collect::<Vec<_>>(),
                "readback": statements.readback.iter().map(sql).collect::<Vec<_>>(),
            },
        })
    }
}

/// A value in the plan's canonical JSON: its kind and its exact content.
fn value_json(value: &Value) -> serde_json::Value {
    match value {
        Value::Null => serde_json::Value::Null,
        Value::Bool(flag) => serde_json::json!({ "bool": flag }),
        Value::Int(number) => serde_json::json!({ "int": number }),
        Value::Float(number) => serde_json::json!({ "float_bits": number.to_bits() }),
        Value::Text(text) => serde_json::json!({ "text": &**text }),
        Value::Bytes(bytes) => serde_json::json!({
            "bytes": bytes.iter().map(|byte| format!("{byte:02x}")).collect::<String>()
        }),
    }
}

/// A point at which a write asks whether it may go on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Admission {
    /// SQLite's write lock is held by another connection: may the write go
    /// on waiting for it? Asked every [`LOCK_RETRY`] for up to
    /// [`LOCK_WAIT`], since a wait inside SQLite's busy handler cannot be
    /// interrupted. The servers' waits are cancelled by their sessions.
    Waiting,
    /// The rows were read again and match; the first change goes next.
    PreDml,
    /// `COMMIT` goes next. Admitted, nothing stops it.
    Commit,
}

/// How long a write waits for a lock (spec §9).
pub const LOCK_WAIT: std::time::Duration = std::time::Duration::from_secs(5);
/// How often a write waiting for SQLite's lock tries it again.
pub const LOCK_RETRY: std::time::Duration = std::time::Duration::from_millis(20);

/// A step of [`apply`], at which a test hook may pause it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// The table is held.
    Locked,
    /// The rows were read again.
    Reread,
    /// Every change ran and was read back.
    Changed,
    /// Admitted to commit; `COMMIT` goes next.
    Committing,
}

/// What a hook tells the write to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookAction {
    Go,
    /// Sends `COMMIT` and drops its answer, as a connection lost after it
    /// was sent would.
    LoseCommitAnswer,
}

type HookFn = dyn Fn(Step) -> Pin<Box<dyn Future<Output = HookAction> + Send>> + Send + Sync;

/// Hooks a test sets to pause a write between its steps. None in the app.
#[derive(Clone, Default)]
pub struct Hooks(Option<Arc<HookFn>>);

impl Hooks {
    /// For tests alone: an app's write has no pauses.
    #[cfg(any(test, feature = "testing"))]
    pub fn new(
        hook: impl Fn(Step) -> Pin<Box<dyn Future<Output = HookAction> + Send>> + Send + Sync + 'static,
    ) -> Self {
        Self(Some(Arc::new(hook)))
    }

    async fn at(&self, step: Step) -> HookAction {
        match &self.0 {
            Some(hook) => hook(step).await,
            None => HookAction::Go,
        }
    }
}

impl std::fmt::Debug for Hooks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self.0 {
            Some(_) => "Hooks(set)",
            None => "Hooks(none)",
        })
    }
}

/// How a write ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Applied {
    /// Committed: `rows` rows written.
    Committed { rows: u64 },
    /// Rolled back: the table (`table` true) or the rows differ from the
    /// preview's.
    Stale { table: bool },
    /// Rolled back: an admission said no.
    NotAdmitted,
    /// Rolled back: a step failed.
    Failed(Failure),
    /// `COMMIT` was sent and its answer did not come: it may have been
    /// written. Never sent again.
    Uncertain,
}

/// PostgreSQL's search path for a plan's statements: the catalog's own
/// names only, so no function, operator or type of a user's answers for
/// one of the catalog's. Temporary objects come last, never first.
const SAFE_SEARCH_PATH: &str = "SET LOCAL search_path TO pg_catalog, pg_temp";

/// The most bytes the pins of one table may read: a definition larger is
/// refused rather than held.
const MAX_METADATA_BYTES: usize = 1024 * 1024;

/// The engine's part, chosen by the session's dialect.
fn engine(dialect: Dialect) -> Option<Engine> {
    match dialect {
        Dialect::Postgres => Some(Engine::Postgres),
        Dialect::MySql => Some(Engine::MySql),
        Dialect::Sqlite => Some(Engine::Sqlite),
        Dialect::BigQuery | Dialect::DuckDb | Dialect::ClickHouse => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Engine {
    Postgres,
    MySql,
    Sqlite,
}

/// The table a request names, as the catalog spells it, with what the
/// engine needs to pin it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Resolved {
    object: ObjectRef,
    /// PostgreSQL's `pg_class.oid`, as text; the name MySQL's InnoDB
    /// tables are listed by; empty on SQLite.
    id: String,
}

/// What the pins say of the table.
#[derive(Debug, Clone, Default)]
struct Facts {
    columns: Vec<PlanColumn>,
    key: Vec<String>,
    /// Columns an update may not set, with why: a reference with an `ON
    /// UPDATE` action names it.
    refuse_set: Vec<(String, &'static str)>,
    /// Why no row may be deleted, where one may not: a reference that
    /// acts on delete, or one that cannot be seen.
    refuse_delete: Option<&'static str>,
    /// Why no row may be inserted, where one may not: a counter an
    /// explicit key moves.
    refuse_insert: Option<&'static str>,
    /// The operations the session's user may run on the table, where the
    /// engine says so before the write: PostgreSQL's privileges.
    refuse_operation: Vec<(Operation, &'static str)>,
}

impl Facts {
    fn refuses(&self, operation: Operation) -> Option<Refused> {
        let effect = match operation {
            Operation::Insert => self.refuse_insert,
            Operation::Delete => self.refuse_delete,
            Operation::Update => None,
        };
        if let Some(why) = effect {
            return Some(Refused::SideEffects(why));
        }
        self.refuse_operation
            .iter()
            .find(|(refused, _)| *refused == operation)
            .map(|(_, why)| Refused::NotAllowed(why))
    }

    fn column(&self, name: &str) -> Option<(usize, &PlanColumn)> {
        self.columns
            .iter()
            .enumerate()
            .find(|(_, column)| column.name == name)
    }
}

impl Engine {
    fn placeholder(self, at: usize) -> String {
        match self {
            Self::Postgres => format!("${at}"),
            Self::MySql | Self::Sqlite => "?".to_owned(),
        }
    }

    fn dialect(self) -> Dialect {
        match self {
            Self::Postgres => Dialect::Postgres,
            Self::MySql => Dialect::MySql,
            Self::Sqlite => Dialect::Sqlite,
        }
    }

    /// A column as a row is read for the plan: exactly, as text on the
    /// servers (every type's text is exact), as stored on SQLite.
    fn read(self, column: &str) -> String {
        self.exact(&self.dialect().quote_ident(column))
    }

    /// `expression` read exactly, as [`Engine::read`] reads a column.
    fn exact(self, expression: &str) -> String {
        match self {
            Self::Postgres => format!("CAST({expression} AS pg_catalog.text)"),
            Self::MySql => format!("CAST({expression} AS CHAR)"),
            Self::Sqlite => expression.to_owned(),
        }
    }

    /// The bytes of a column's cell as it is read, `0` for `NULL`.
    fn cell_bytes(self, column: &str) -> String {
        let quoted = self.dialect().quote_ident(column);
        match self {
            Self::Postgres => {
                format!("COALESCE(pg_catalog.octet_length(CAST({quoted} AS pg_catalog.text)), 0)")
            }
            Self::MySql => format!("COALESCE(OCTET_LENGTH(CAST({quoted} AS CHAR)), 0)"),
            Self::Sqlite => format!("COALESCE(length(CAST({quoted} AS BLOB)), 0)"),
        }
    }

    /// What holds the table for the preview's snapshot, run before its
    /// first read: PostgreSQL's catalog is read at each statement, not in
    /// the snapshot, so no definition may change while it is read.
    fn hold_for_preview(self, table: &str) -> Vec<String> {
        match self {
            Self::Postgres => vec![
                SAFE_SEARCH_PATH.to_owned(),
                "SET LOCAL lock_timeout = '5s'".to_owned(),
                "SET LOCAL statement_timeout = '30s'".to_owned(),
                format!("LOCK TABLE ONLY {table} IN ACCESS SHARE MODE"),
            ],
            // MySQL holds a table's definition (its metadata lock) from
            // the transaction's first use of it to its end: taken before
            // the catalog is read, so no DDL lands between the pins and
            // the rows. A definition changed since the snapshot fails the
            // read (1412, busy). Waits for that lock end in 5 s.
            Self::MySql => vec![
                "SET SESSION lock_wait_timeout = 5".to_owned(),
                format!("SELECT 1 FROM {table} LIMIT 0"),
            ],
            // SQLite's read transaction holds the whole file.
            Self::Sqlite => Vec::new(),
        }
    }

    /// A value as [`Engine::read`] gives it back.
    fn read_form(self, scalar: &Scalar) -> Value {
        match (self, scalar) {
            (_, Scalar::Null) => Value::Null,
            (Self::Postgres | Self::MySql, Scalar::Int(number)) => {
                Value::Text(number.to_string().into())
            }
            (Self::Sqlite, Scalar::Int(number)) => Value::Int(*number),
            (_, Scalar::Text(text)) => Value::Text(text.as_str().into()),
        }
    }

    fn update_verb(self) -> &'static str {
        match self {
            // A table's `ON CONFLICT REPLACE` would delete other rows.
            Self::Sqlite => "UPDATE OR ABORT",
            Self::Postgres | Self::MySql => "UPDATE",
        }
    }

    fn insert_verb(self) -> &'static str {
        match self {
            // Never REPLACE, whatever the table's conflict clause says.
            Self::Sqlite => "INSERT OR ABORT INTO",
            Self::Postgres | Self::MySql => "INSERT INTO",
        }
    }

    /// The table as the plan's reads under the lock name it.
    fn locking_from(self, table: &str) -> String {
        match self {
            // A scan of the primary key, whose next-key locks cover what it
            // passes, whatever index the optimizer would choose.
            Self::MySql => format!("{table} FORCE INDEX (PRIMARY)"),
            Self::Postgres | Self::Sqlite => table.to_owned(),
        }
    }

    fn locking_suffix(self) -> &'static str {
        match self {
            Self::Postgres | Self::MySql => " FOR UPDATE",
            Self::Sqlite => "",
        }
    }
}

/// A proposal as checked before the database is asked: its table, the
/// operations it may need, and what it is made of.
enum Asked<'a> {
    Changes(&'a Request),
    Sql {
        request: &'a SqlRequest,
        parsed: sql::Parsed,
    },
}

impl Asked<'_> {
    fn target(&self) -> (Option<&str>, &str) {
        match self {
            Self::Changes(request) => (request.schema.as_deref(), &request.table),
            Self::Sql { parsed, .. } => (parsed.schema.as_deref(), &parsed.table),
        }
    }

    fn operations(&self) -> Vec<Operation> {
        let mut operations: Vec<Operation> = match self {
            Self::Changes(request) => request.changes.iter().map(Change::operation).collect(),
            Self::Sql { parsed, .. } => vec![match parsed.kind {
                sql::Kind::Insert { .. } => Operation::Insert,
                sql::Kind::Update { .. } => Operation::Update,
                sql::Kind::Delete { .. } => Operation::Delete,
            }],
        };
        operations.sort();
        operations.dedup();
        operations
    }
}

/// Checks `proposal`, reads what it would touch in one read-only snapshot
/// on `conn`, and builds its plan. `allows` says whether the grant in
/// force allows an operation on the table as the catalog names it: asked
/// for every operation the proposal holds, once the name is resolved,
/// before anything of the table is read. `hidden` is what programs may not
/// read of the connection.
pub async fn preview(
    conn: &crate::Connection,
    proposal: &Proposal,
    hidden: &Hidden,
    allows: &(dyn Fn(&ObjectRef, Operation) -> bool + Send + Sync),
    bounds: Bounds,
) -> Result<ChangePlan, Refused> {
    let engine = conn
        .dialect()
        .and_then(engine)
        .ok_or(Refused::NotSupported(
            "this type of connection takes no proposals",
        ))?;
    let asked = match proposal {
        Proposal::Changes(request) => {
            check_request(request, bounds)?;
            Asked::Changes(request)
        }
        Proposal::Sql(request) => Asked::Sql {
            parsed: check_sql(engine.dialect(), request, bounds).await?,
            request,
        },
    };
    let mut session = Session::of(conn).await.ok_or(Refused::NotSupported(
        "this type of connection takes no proposals",
    ))?;
    let file = session.file_identity().map_err(Refused::Failed)?;
    // First the name, in a transaction of its own that reads the catalog
    // alone: the grant and the guards are asked of the table it names
    // before anything of the table is read or held.
    let (schema, table) = asked.target();
    let named = in_read(&mut session, &[], async |session| {
        resolve(session, engine, schema, table).await
    })
    .await?;
    // Every operation the proposal holds, each granted on its own.
    if !asked
        .operations()
        .into_iter()
        .all(|operation| allows(&named.object, operation))
    {
        return Err(Refused::NotGranted);
    }
    let object = &named.object;
    if hidden.hides(&object.schema, &object.name) {
        return Err(Refused::TableHidden);
    }
    if hidden
        .masks_table(Some(&object.schema), &object.name)
        .is_some()
    {
        return Err(Refused::NotSupported("a column of the table is masked"));
    }
    // Then the table, held, in one snapshot, under the name found.
    let hold = engine.hold_for_preview(&engine.dialect().qualified(object));
    let mut plan = in_read(&mut session, &hold, async |session| {
        let resolved = resolve(session, engine, Some(&object.schema), &object.name).await?;
        if resolved != named {
            // Dropped, renamed or made again in between.
            return Err(Refused::Failed(Failure::Busy));
        }
        let plan = plan(session, engine, &asked, &resolved, bounds).await?;
        // The rows read are the file's at the path still.
        match session.file_still(file.as_ref()).await {
            Ok(true) => Ok(plan),
            Ok(false) => Err(Refused::Failed(Failure::Busy)),
            Err(failure) => Err(Refused::Failed(failure)),
        }
    })
    .await?;
    plan.file = file;
    Ok(plan)
}

/// Runs `reads` in a read-only transaction opened with `hold` after its
/// start, and rolls it back whatever they answer. The session is closed by
/// its owner after the preview.
async fn in_read<T>(
    session: &mut Session<'_>,
    hold: &[String],
    reads: impl AsyncFnOnce(&mut Session<'_>) -> Result<T, Refused>,
) -> Result<T, Refused> {
    let mut begun = Ok(());
    for text in &session.begin_read() {
        begun = session.batch(text).await;
        if begun.is_err() {
            break;
        }
    }
    for text in hold {
        if begun.is_ok() {
            begun = session.batch(text).await;
        }
    }
    let read = match begun {
        Ok(()) => reads(session).await,
        Err(failure) => Err(Refused::Failed(failure)),
    };
    // A read-only transaction: nothing to keep.
    let _ = session.batch("ROLLBACK").await;
    read
}

async fn resolve(
    session: &mut Session<'_>,
    engine: Engine,
    schema: Option<&str>,
    table: &str,
) -> Result<Resolved, Refused> {
    match engine {
        Engine::Postgres => pg::resolve(session, schema, table).await,
        Engine::MySql => mysql::resolve(session, schema, table).await,
        Engine::Sqlite => sqlite::resolve(session, schema, table).await,
    }
}

/// A count or a sum as an engine reads it: an integer, or its text.
fn count(value: Option<&Value>) -> Option<u64> {
    match value {
        Some(Value::Int(number)) => u64::try_from(*number).ok(),
        Some(Value::Text(text)) => text.parse().ok(),
        _ => None,
    }
}

/// The checks of keyed changes that need no database: counts, names,
/// values, bytes.
fn check_request(request: &Request, bounds: Bounds) -> Result<(), Refused> {
    if request.changes.is_empty() {
        return Err(Refused::NotAllowed("a proposal names at least one change"));
    }
    if request.changes.len() > MAX_CHANGES || request.changes.len() > bounds.rows as usize {
        return Err(Refused::TooManyRows);
    }
    check_target(request.schema.as_deref(), &request.table)?;
    let too_long = |name: &str| name.len() > MAX_NAME_BYTES;
    let mut bytes = 0usize;
    for change in &request.changes {
        let named = match change {
            Change::Update { key, set } => {
                if key.is_empty() || set.is_empty() {
                    return Err(Refused::NotAllowed(
                        "an update names its row's key and at least one column to set",
                    ));
                }
                key.len() + set.len()
            }
            Change::Delete { key } => {
                if key.is_empty() {
                    return Err(Refused::NotAllowed("a delete names its row's key"));
                }
                key.len()
            }
            Change::Insert { values } => {
                if values.is_empty() {
                    return Err(Refused::NotAllowed("an insert names every column"));
                }
                values.len()
            }
        };
        if named > MAX_COLUMNS_PER_CHANGE {
            return Err(Refused::NotAllowed("a change names too many columns"));
        }
        for (name, value) in change.scalars() {
            if too_long(name) {
                return Err(Refused::NotAllowed("a name is longer than any column's"));
            }
            check_text(value)?;
            bytes += value.bytes();
        }
    }
    if bytes > bounds.bytes as usize {
        return Err(Refused::TooLarge);
    }
    Ok(())
}

fn check_target(schema: Option<&str>, table: &str) -> Result<(), Refused> {
    if table.is_empty() || schema == Some("") {
        return Err(Refused::NotAllowed("a table is named by its name"));
    }
    let too_long = |name: &str| name.len() > MAX_NAME_BYTES;
    if too_long(table) || schema.is_some_and(too_long) {
        return Err(Refused::NotAllowed("a name is longer than any table's"));
    }
    Ok(())
}

fn check_text(value: &Scalar) -> Result<(), Refused> {
    match value {
        Scalar::Text(text) if text.contains('\0') => {
            Err(Refused::NotAllowed("a text value holds a NUL character"))
        }
        Scalar::Null | Scalar::Int(_) | Scalar::Text(_) => Ok(()),
    }
}

/// The checks of a statement that need no database: its size, its
/// values, its shape, and its values' bytes as often as it uses them.
async fn check_sql(
    dialect: Dialect,
    request: &SqlRequest,
    bounds: Bounds,
) -> Result<sql::Parsed, Refused> {
    if request.text.len() > sql::MAX_SQL_BYTES {
        return Err(Refused::TooLarge);
    }
    if request.params.len() > sql::MAX_PLACEHOLDERS {
        return Err(Refused::TooLarge);
    }
    for value in &request.params {
        check_text(value)?;
    }
    // The parse checks the statement with sqlparser too, on a thread of its
    // own: never on the runtime's.
    let text = request.text.clone();
    let parsed = tokio::task::spawn_blocking(move || sql::parse(dialect, &text))
        .await
        .map_err(|_| Refused::Failed(Failure::Cancelled))??;
    if parsed.params != request.params.len() {
        return Err(Refused::InvalidStatement(
            "the statement takes as many values as are sent",
        ));
    }
    check_target(parsed.schema.as_deref(), &parsed.table)?;
    // A value used twice is held twice in the plan.
    let mut bytes = 0usize;
    for slot in &parsed.uses {
        if let sql::Slot::Param(at) = slot {
            bytes += request.params.get(*at).map_or(0, Scalar::bytes);
            if bytes > bounds.bytes as usize {
                return Err(Refused::TooLarge);
            }
        }
    }
    if let sql::Kind::Insert { rows, .. } = &parsed.kind
        && (rows.len() > bounds.rows as usize || rows.len() > MAX_CHANGES)
    {
        return Err(Refused::TooManyRows);
    }
    Ok(parsed)
}

/// Whether `value` may be written to or compared with `column`: of its
/// kind, in its range, and `NULL` only where it is nullable (`null_ok`:
/// where `NULL` is compared, never written).
fn fits(column: &PlanColumn, value: &Scalar, null_ok: bool) -> bool {
    match (column.kind, value) {
        (_, Scalar::Null) => null_ok || column.nullable,
        (ColumnKind::Integer { min, max }, Scalar::Int(number)) => (min..=max).contains(number),
        (ColumnKind::Text, Scalar::Text(_)) => true,
        (ColumnKind::Integer { .. } | ColumnKind::Text | ColumnKind::Other, _) => false,
    }
}

/// A column a change writes, compares or finds by: integer or text.
fn plain(column: &PlanColumn) -> bool {
    match column.kind {
        ColumnKind::Integer { .. } | ColumnKind::Text => true,
        ColumnKind::Other => false,
    }
}

/// A change as checked, with its key's numbers to order it by.
#[derive(Clone)]
struct Keyed {
    numbers: Vec<i64>,
    change: Change,
}

/// `key` checked against the table's primary key: every column of it,
/// once, each an integer of its range, in key order.
fn checked_key(facts: &Facts, key: &[(String, Scalar)]) -> Result<Keyed, Refused> {
    let whole = || Refused::NotAllowed("a row is found by its whole primary key");
    if key.len() != facts.key.len() {
        return Err(whole());
    }
    let mut ordered = Vec::with_capacity(key.len());
    let mut numbers = Vec::with_capacity(key.len());
    for name in &facts.key {
        let mut named = key.iter().filter(|(column, _)| column == name);
        let (Some((_, value)), None) = (named.next(), named.next()) else {
            return Err(whole());
        };
        let (_, info) = facts.column(name).ok_or_else(whole)?;
        let Scalar::Int(number) = value else {
            return Err(Refused::NotAllowed("a key's value is an integer"));
        };
        if !fits(info, value, false) {
            return Err(Refused::NotAllowed(
                "a key's value is out of its column's range",
            ));
        }
        numbers.push(*number);
        ordered.push((name.clone(), value.clone()));
    }
    Ok(Keyed {
        numbers,
        change: Change::Delete { key: ordered },
    })
}

/// What an update sets, checked: integer or text columns of the table,
/// never a key column nor one a reference acts on, each once, in the
/// table's order.
fn checked_set(facts: &Facts, set: &[(String, Scalar)]) -> Result<Vec<(String, Scalar)>, Refused> {
    let mut ordered: Vec<(usize, String, Scalar)> = Vec::with_capacity(set.len());
    for (name, value) in set {
        let Some((at, info)) = facts.column(name) else {
            return Err(Refused::NotAllowed("a column it sets is not the table's"));
        };
        if facts.key.contains(name) {
            return Err(Refused::NotAllowed("a key column is not set"));
        }
        if !plain(info) {
            return Err(Refused::NotAllowed("only integer and text columns are set"));
        }
        // SQLite and MySQL take a name in other letters: a reference
        // that names the column in any spelling holds it.
        if let Some((_, why)) = facts
            .refuse_set
            .iter()
            .find(|(column, _)| column.eq_ignore_ascii_case(name))
        {
            return Err(Refused::SideEffects(why));
        }
        if ordered.iter().any(|(_, column, _)| column == name) {
            return Err(Refused::NotAllowed("a column is set twice in one row"));
        }
        if !fits(info, value, false) {
            return Err(Refused::NotAllowed(
                "a value is not of its column's kind, or out of its range, or null where the column is not nullable",
            ));
        }
        ordered.push((at, name.clone(), value.clone()));
    }
    ordered.sort_by_key(|(at, _, _)| *at);
    Ok(ordered
        .into_iter()
        .map(|(_, name, value)| (name, value))
        .collect())
}

/// An insert's values, checked: every column of the table once, each
/// integer or text, of its kind and range; in the table's order.
fn checked_insert(facts: &Facts, values: &[(String, Scalar)]) -> Result<Keyed, Refused> {
    if values.len() != facts.columns.len() {
        return Err(Refused::NotAllowed(
            "an insert names every column of the table, once",
        ));
    }
    let mut ordered = Vec::with_capacity(values.len());
    for column in &facts.columns {
        let mut named = values.iter().filter(|(name, _)| *name == column.name);
        let (Some((_, value)), None) = (named.next(), named.next()) else {
            return Err(Refused::NotAllowed(
                "an insert names every column of the table, once",
            ));
        };
        if !plain(column) {
            return Err(Refused::NotAllowed(
                "only tables of integer and text columns take inserts",
            ));
        }
        if !fits(column, value, false) {
            return Err(Refused::NotAllowed(
                "a value is not of its column's kind, or out of its range, or null where the column is not nullable",
            ));
        }
        ordered.push((column.name.clone(), value.clone()));
    }
    let key: Vec<(String, Scalar)> = facts
        .key
        .iter()
        .filter_map(|name| ordered.iter().find(|(column, _)| column == name).cloned())
        .collect();
    let numbers = checked_key(facts, &key)?.numbers;
    Ok(Keyed {
        numbers,
        change: Change::Insert { values: ordered },
    })
}

/// Keyed changes checked against the table: those that read a row (updates
/// and deletes) and those that insert one, each in key order, no key named
/// twice whatever its operation.
fn checked_changes(request: &Request, facts: &Facts) -> Result<(Vec<Keyed>, Vec<Keyed>), Refused> {
    let mut read = Vec::new();
    let mut inserts = Vec::new();
    for change in &request.changes {
        match change {
            Change::Update { key, set } => {
                let keyed = checked_key(facts, key)?;
                let Change::Delete { key } = keyed.change else {
                    return Err(Refused::Failed(Failure::UnexpectedEffect));
                };
                read.push(Keyed {
                    numbers: keyed.numbers,
                    change: Change::Update {
                        key,
                        set: checked_set(facts, set)?,
                    },
                });
            }
            Change::Delete { key } => read.push(checked_key(facts, key)?),
            Change::Insert { values } => inserts.push(checked_insert(facts, values)?),
        }
    }
    no_key_twice(&read, &inserts)?;
    read.sort_by(|a, b| a.numbers.cmp(&b.numbers));
    inserts.sort_by(|a, b| a.numbers.cmp(&b.numbers));
    Ok((read, inserts))
}

fn no_key_twice(read: &[Keyed], inserts: &[Keyed]) -> Result<(), Refused> {
    let mut keys: Vec<&Vec<i64>> = read
        .iter()
        .chain(inserts)
        .map(|keyed| &keyed.numbers)
        .collect();
    keys.sort();
    if keys.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err(Refused::NotAllowed("a row is named twice"));
    }
    Ok(())
}

/// A statement's values bound to the columns they stand for: each must
/// fit every column it stands for, and the columns must be integer or text.
struct Bound<'a> {
    facts: &'a Facts,
    params: &'a [Scalar],
}

impl Bound<'_> {
    fn scalar(&self, slot: sql::Slot) -> Scalar {
        match slot {
            sql::Slot::Param(at) => self.params.get(at).cloned().unwrap_or(Scalar::Null),
            sql::Slot::Null => Scalar::Null,
        }
    }

    fn column(&self, name: &str) -> Result<&PlanColumn, Refused> {
        let (_, column) = self
            .facts
            .column(name)
            .ok_or(Refused::NotAllowed("a column it names is not the table's"))?;
        if !plain(column) {
            return Err(Refused::NotAllowed(
                "only integer and text columns are written or compared",
            ));
        }
        Ok(column)
    }

    /// Every condition's column and value checked, and each placeholder
    /// standing for columns of one kind.
    fn check_filter(&self, filter: &sql::Pred, set: &[(String, sql::Slot)]) -> Result<(), Refused> {
        let mut leaves = Vec::new();
        filter.leaves(&mut leaves);
        let mut kinds: Vec<(usize, bool)> = Vec::new();
        // What an update sets counts too: `SET a = $1 WHERE b = $1` types
        // `$1` by both columns.
        for (name, slot) in set {
            let column = self.column(name)?;
            if let sql::Slot::Param(at) = slot {
                kinds.push((*at, matches!(column.kind, ColumnKind::Integer { .. })));
            }
        }
        for (name, slots) in leaves {
            let column = self.column(&name)?;
            let integer = matches!(column.kind, ColumnKind::Integer { .. });
            for slot in slots {
                if !fits(column, &self.scalar(slot), true) {
                    return Err(Refused::NotAllowed(
                        "a value is not of the kind of the column it is compared with, or out of its range",
                    ));
                }
                if let sql::Slot::Param(at) = slot {
                    kinds.push((at, integer));
                }
            }
        }
        if kinds.iter().any(|(at, integer)| {
            kinds
                .iter()
                .any(|(other, kind)| other == at && kind != integer)
        }) {
            return Err(Refused::InvalidStatement(
                "a placeholder stands for columns of different kinds",
            ));
        }
        Ok(())
    }

    /// The condition as the plan writes it: every name quoted, every value
    /// a placeholder of its own, every part in parentheses.
    fn filter_sql(&self, engine: Engine, filter: &sql::Pred, params: &mut Vec<Value>) -> String {
        let quote = |name: &str| engine.dialect().quote_ident(name);
        let bind = |slot: sql::Slot, params: &mut Vec<Value>| {
            params.push(self.scalar(slot).value());
            engine.placeholder(params.len())
        };
        match filter {
            sql::Pred::And(all) | sql::Pred::Or(all) => {
                let joint = match filter {
                    sql::Pred::And(_) => " AND ",
                    _ => " OR ",
                };
                let parts: Vec<String> = all
                    .iter()
                    .map(|each| self.filter_sql(engine, each, params))
                    .collect();
                format!("({})", parts.join(joint))
            }
            sql::Pred::Not(inner) => format!("(NOT {})", self.filter_sql(engine, inner, params)),
            sql::Pred::Compare { column, op, value } => {
                format!("({} {} {})", quote(column), op.text(), bind(*value, params))
            }
            sql::Pred::IsNull { column, negated } => format!(
                "({} IS {}NULL)",
                quote(column),
                if *negated { "NOT " } else { "" }
            ),
            sql::Pred::In {
                column,
                negated,
                values,
            } => {
                let list: Vec<String> = values.iter().map(|slot| bind(*slot, params)).collect();
                format!(
                    "({} {}IN ({}))",
                    quote(column),
                    if *negated { "NOT " } else { "" },
                    list.join(", ")
                )
            }
            sql::Pred::Between {
                column,
                negated,
                low,
                high,
            } => {
                let low = bind(*low, params);
                let high = bind(*high, params);
                format!(
                    "({} {}BETWEEN {low} AND {high})",
                    quote(column),
                    if *negated { "NOT " } else { "" }
                )
            }
        }
    }
}

/// For each of `params` values, the columns the statement compares it
/// with or writes it to, each once, in the order it names them.
fn stands_for(parsed: &sql::Parsed, params: usize) -> Vec<Vec<String>> {
    let mut columns: Vec<Vec<String>> = vec![Vec::new(); params];
    let mut note = |column: &str, slot: sql::Slot| {
        if let sql::Slot::Param(at) = slot
            && let Some(names) = columns.get_mut(at)
            && !names.iter().any(|name| name == column)
        {
            names.push(column.to_owned());
        }
    };
    let mut leaves = Vec::new();
    match &parsed.kind {
        sql::Kind::Insert {
            columns: named,
            rows,
        } => {
            for row in rows {
                for (column, slot) in named.iter().zip(row) {
                    note(column, *slot);
                }
            }
        }
        sql::Kind::Update { set, filter } => {
            for (column, slot) in set {
                note(column, *slot);
            }
            filter.leaves(&mut leaves);
        }
        sql::Kind::Delete { filter } => filter.leaves(&mut leaves),
    }
    for (column, slots) in &leaves {
        for slot in slots {
            note(column, *slot);
        }
    }
    columns
}

/// The rows a plan reads: by keys (keyed changes), or by a statement's
/// condition.
enum Found {
    Keys(Vec<Keyed>),
    Filter {
        filter: sql::Pred,
        /// Updates: what each row found is set to.
        set: Option<Vec<(String, Scalar)>>,
    },
}

/// The preview's reads of a table its grant and guards allow, inside its
/// snapshot.
async fn plan(
    session: &mut Session<'_>,
    engine: Engine,
    asked: &Asked<'_>,
    resolved: &Resolved,
    bounds: Bounds,
) -> Result<ChangePlan, Refused> {
    let pins = match engine {
        Engine::Postgres => pg::pins(resolved),
        Engine::MySql => mysql::pins(session, resolved).await?,
        Engine::Sqlite => sqlite::pins(resolved),
    };
    let mut pinned = Vec::with_capacity(pins.len());
    let mut metadata = 0usize;
    for sql in &pins {
        let rows = session.rows(sql).await.map_err(|failure| match engine {
            // InnoDB's own tables need `PROCESS`; without it they are not
            // there to read.
            Engine::MySql => match failure {
                Failure::Database(_) => Refused::MetadataNotVisible(
                    "the table's identity and references need the PROCESS privilege",
                ),
                other => Refused::Failed(other),
            },
            Engine::Postgres | Engine::Sqlite => Refused::Failed(failure),
        })?;
        // Each row and each cell counts, NULLs too: a pin of many empty
        // rows is no smaller than it reads.
        metadata += rows
            .iter()
            .map(|row| {
                16 + row
                    .iter()
                    .map(|cell| value_bytes(cell).max(1))
                    .sum::<usize>()
            })
            .sum::<usize>();
        if metadata > MAX_METADATA_BYTES {
            return Err(Refused::TooLarge);
        }
        pinned.push(rows);
    }
    let facts = match engine {
        Engine::Postgres => pg::facts(&pinned),
        Engine::MySql => mysql::facts(&pinned),
        Engine::Sqlite => sqlite::facts(&pinned),
    }?;
    for operation in asked.operations() {
        if let Some(refused) = facts.refuses(operation) {
            return Err(refused);
        }
    }
    let (found, inserts, source) = match asked {
        Asked::Changes(request) => {
            let (read, inserts) = checked_changes(request, &facts)?;
            (Found::Keys(read), inserts, Source::Changes)
        }
        Asked::Sql { request, parsed } => {
            let bound = Bound {
                facts: &facts,
                params: &request.params,
            };
            let source = Source::Sql {
                text: request.text.clone(),
                params: request.params.clone(),
                columns: stands_for(parsed, request.params.len()),
            };
            match &parsed.kind {
                sql::Kind::Insert { columns, rows } => {
                    // Each placeholder stands for columns of one kind.
                    let uses: Vec<(String, sql::Slot)> = rows
                        .iter()
                        .flat_map(|row| columns.iter().cloned().zip(row.iter().copied()))
                        .collect();
                    bound.check_filter(&sql::Pred::And(Vec::new()), &uses)?;
                    let mut inserts = Vec::with_capacity(rows.len());
                    for row in rows {
                        let values: Vec<(String, Scalar)> = columns
                            .iter()
                            .zip(row)
                            .map(|(column, slot)| (column.clone(), bound.scalar(*slot)))
                            .collect();
                        inserts.push(checked_insert(&facts, &values)?);
                    }
                    no_key_twice(&[], &inserts)?;
                    inserts.sort_by(|a, b| a.numbers.cmp(&b.numbers));
                    (Found::Keys(Vec::new()), inserts, source)
                }
                sql::Kind::Update { set, filter } => {
                    bound.check_filter(filter, set)?;
                    let set: Vec<(String, Scalar)> = set
                        .iter()
                        .map(|(column, slot)| (column.clone(), bound.scalar(*slot)))
                        .collect();
                    let set = checked_set(&facts, &set)?;
                    (
                        Found::Filter {
                            filter: filter.clone(),
                            set: Some(set),
                        },
                        Vec::new(),
                        source,
                    )
                }
                sql::Kind::Delete { filter } => {
                    bound.check_filter(filter, &[])?;
                    (
                        Found::Filter {
                            filter: filter.clone(),
                            set: None,
                        },
                        Vec::new(),
                        source,
                    )
                }
            }
        }
    };
    let params_of = match asked {
        Asked::Sql { request, .. } => request.params.as_slice(),
        Asked::Changes(_) => &[],
    };
    let bound = Bound {
        facts: &facts,
        params: params_of,
    };
    let table = engine.dialect().qualified(&resolved.object);
    let reads = Reads::new(engine, &facts, &table);
    // The rows the plan reads, by their keys or by the condition.
    let condition: Option<(String, Vec<Value>)> = match &found {
        Found::Keys(read) if read.is_empty() => None,
        Found::Keys(read) => {
            let mut params = Vec::new();
            let text = reads.keyed(read, &mut params);
            Some((text, params))
        }
        Found::Filter { filter, .. } => {
            let mut params = Vec::new();
            let text = bound.filter_sql(engine, filter, &mut params);
            Some((text, params))
        }
    };
    let mut rows: Vec<Vec<Value>> = Vec::new();
    let mut sized = Vec::new();
    if let Some((condition, params)) = &condition {
        // How many rows and how many bytes, before a cell is read.
        sized = session
            .rows(&reads.size_now(condition, params))
            .await
            .map_err(Refused::Failed)?;
        let found_count = sized.first().and_then(|row| count(row.first()));
        let bytes = sized.first().and_then(|row| count(row.get(1)));
        let (Some(found_count), Some(bytes)) = (found_count, bytes) else {
            return Err(Refused::Failed(Failure::UnexpectedEffect));
        };
        match &found {
            Found::Keys(read) if found_count != read.len() as u64 => {
                return Err(Refused::UnknownRow);
            }
            Found::Keys(_) => {}
            Found::Filter { .. } if found_count == 0 => return Err(Refused::UnknownRow),
            Found::Filter { .. } => {}
        }
        let total = found_count + inserts.len() as u64;
        if total > u64::from(bounds.rows) || total > MAX_CHANGES as u64 {
            return Err(Refused::TooManyRows);
        }
        if bytes > u64::from(bounds.bytes) {
            return Err(Refused::TooLarge);
        }
        // A statement's SET is written into every row it finds: the values
        // count once per row, against the grant and against what the plan
        // may hold, before a row is read or a value copied.
        if let Found::Filter { set: Some(set), .. } = &found {
            let each: u64 = set.iter().map(|(_, value)| value.bytes() as u64).sum();
            let written = each.saturating_mul(found_count).saturating_add(bytes);
            if written > u64::from(bounds.bytes) {
                return Err(Refused::TooLarge);
            }
            let held = (update_cost(engine, &reads, set) as u64).saturating_mul(found_count);
            if held > MAX_PLAN_BYTES as u64 {
                return Err(Refused::TooLarge);
            }
        }
        rows = session
            .rows(&reads.read_now(condition, params, found_count))
            .await
            .map_err(|failure| match failure {
                // SQLite text that is not UTF-8 (see `session::sqlite_rows`).
                Failure::UnexpectedEffect => {
                    Refused::NotSupported("a cell holds text that is not UTF-8")
                }
                other => Refused::Failed(other),
            })?;
        if rows.len() as u64 != found_count {
            return Err(Refused::UnknownRow);
        }
    }
    // Each row read, as the change that touches it.
    let key_at: Vec<usize> = facts
        .key
        .iter()
        .filter_map(|name| facts.column(name).map(|(at, _)| at))
        .collect();
    let read: Vec<Keyed> = match &found {
        Found::Keys(read) => {
            for (row, keyed) in rows.iter().zip(read) {
                // In key order, as the keys are: each row is the one its
                // key names.
                let found: Vec<Value> = key_at.iter().map(|at| row[*at].clone()).collect();
                let named: Vec<Value> = keyed
                    .numbers
                    .iter()
                    .map(|number| engine.read_form(&Scalar::Int(*number)))
                    .collect();
                if !found
                    .iter()
                    .zip(&named)
                    .all(|(a, b)| crate::write::same(a, b))
                {
                    return Err(Refused::UnknownRow);
                }
            }
            read.clone()
        }
        Found::Filter { set, .. } => {
            let mut read = Vec::with_capacity(rows.len());
            for row in &rows {
                let mut numbers = Vec::with_capacity(key_at.len());
                let mut key = Vec::with_capacity(key_at.len());
                for (name, at) in facts.key.iter().zip(&key_at) {
                    let number = match &row[*at] {
                        Value::Int(number) => Some(*number),
                        Value::Text(text) => text.parse().ok(),
                        Value::Null | Value::Bool(_) | Value::Float(_) | Value::Bytes(_) => None,
                    }
                    .ok_or(Refused::Failed(Failure::UnexpectedEffect))?;
                    numbers.push(number);
                    key.push((name.clone(), Scalar::Int(number)));
                }
                let change = match set {
                    Some(set) => Change::Update {
                        key,
                        set: set.clone(),
                    },
                    None => Change::Delete { key },
                };
                read.push(Keyed { numbers, change });
            }
            read
        }
    };
    if read.len() + inserts.len() > bounds.rows as usize || read.len() + inserts.len() > MAX_CHANGES
    {
        return Err(Refused::TooManyRows);
    }
    no_key_twice(&read, &inserts)?;
    // What the plan will hold, as its canonical JSON writes it, escapes
    // included, before the after images, the changes and the statements
    // are made: each row read twice (before, and after), each update's
    // values and names as often as the plan repeats them.
    let mut held = 0usize;
    for (row, keyed) in rows.iter().zip(&read) {
        let cells: usize = row.iter().map(|cell| value_json_len(cell) + 1).sum();
        held = held.saturating_add(cells.saturating_mul(2));
        held = held.saturating_add(match &keyed.change {
            Change::Update { set, .. } => update_cost(engine, &reads, set),
            Change::Delete { .. } | Change::Insert { .. } => 2 * (reads.table.len() * 6 + 64),
        });
        if held > MAX_PLAN_BYTES {
            return Err(Refused::TooLarge);
        }
    }
    // The keys to insert are no row's now.
    if !inserts.is_empty() {
        let mut params = Vec::new();
        let text = reads.keyed(&inserts, &mut params);
        let present = session
            .rows(&reads.count_now(&text, &params))
            .await
            .map_err(Refused::Failed)?;
        match present.first().and_then(|row| count(row.first())) {
            Some(0) => {}
            Some(_) => {
                return Err(Refused::NotAllowed(
                    "a row of a key it inserts is there already",
                ));
            }
            None => return Err(Refused::Failed(Failure::UnexpectedEffect)),
        }
    }
    // The grant's bytes: each row's cells as they are, and every value
    // written over them, as the statements' path counts them (a SET once
    // per row it reaches), an update's as an insert's.
    let mut after = Vec::with_capacity(rows.len());
    let mut bytes = 0usize;
    for (row, keyed) in rows.iter().zip(&read) {
        bytes += row.iter().map(value_bytes).sum::<usize>();
        after.push(match &keyed.change {
            Change::Update { set, .. } => {
                bytes += set.iter().map(|(_, value)| value.bytes()).sum::<usize>();
                let mut written = row.clone();
                for (column, value) in set {
                    if let Some((at, _)) = facts.column(column) {
                        written[at] = engine.read_form(value);
                    }
                }
                Some(written)
            }
            Change::Delete { .. } | Change::Insert { .. } => None,
        });
    }
    let inserted: Vec<Vec<Value>> = inserts
        .iter()
        .map(|keyed| match &keyed.change {
            Change::Insert { values } => values
                .iter()
                .map(|(_, value)| engine.read_form(value))
                .collect(),
            Change::Update { .. } | Change::Delete { .. } => Vec::new(),
        })
        .collect();
    bytes += inserted.iter().flatten().map(value_bytes).sum::<usize>();
    if bytes > bounds.bytes as usize {
        return Err(Refused::TooLarge);
    }
    let changes: Vec<Change> = read
        .iter()
        .chain(&inserts)
        .map(|keyed| keyed.change.clone())
        .collect();
    let mut statements = reads.statements(&changes, condition.as_ref(), &inserts, rows.len());
    statements.pins = pins;
    statements.pinned = pinned;
    statements.sized = sized;
    let plan = ChangePlan {
        dialect: engine.dialect(),
        table: resolved.object.clone(),
        columns: facts.columns.clone(),
        key: facts.key.clone(),
        source,
        changes,
        rows,
        after,
        inserted,
        statements,
        file: None,
    };
    // Its statements repeat names and values; what is held, digested and
    // shown is bounded whole.
    let held = serde_json::to_vec(&plan.canonical()).map_or(usize::MAX, |bytes| bytes.len());
    if held > MAX_PLAN_BYTES {
        return Err(Refused::TooLarge);
    }
    Ok(plan)
}

/// The most one row's update adds to the plan's canonical JSON beyond the
/// row itself: its values three times (the change, the after image, the
/// statement's parameters), its names in the change and, quoted, in the
/// statement, and the table named by the statement and its read back. A
/// character JSON escapes counts as the six it may take.
fn update_cost(engine: Engine, reads: &Reads<'_>, set: &[(String, Scalar)]) -> usize {
    let values: usize = set
        .iter()
        .map(|(_, value)| {
            let read = value_json_len(&engine.read_form(value));
            let sent = value_json_len(&value.value());
            read + 2 * sent + 2
        })
        .sum();
    let names: usize = set
        .iter()
        .map(|(column, _)| str_json_len(column) + str_json_len(&reads.quote(column)) + 16)
        .sum();
    values
        .saturating_add(names)
        .saturating_add(2 * str_json_len(reads.table))
        .saturating_add(256)
}

/// The bytes `value_json(value)` takes, written.
fn value_json_len(value: &Value) -> usize {
    match value {
        Value::Null => 4,
        Value::Bool(_) => 14,
        // `{"int":` and a sign and 19 digits.
        Value::Int(_) => 29,
        Value::Float(_) => 34,
        Value::Text(text) => 9 + str_json_len(text),
        Value::Bytes(bytes) => 12 + 2 * bytes.len(),
    }
}

/// The bytes a string takes as JSON, quotes and escapes included: as
/// `serde_json` writes it.
fn str_json_len(text: &str) -> usize {
    2 + text
        .chars()
        .map(|c| match c {
            '"' | '\\' | '\u{8}' | '\u{c}' | '\n' | '\r' | '\t' => 2,
            c if (c as u32) < 0x20 => 6,
            c => c.len_utf8(),
        })
        .sum::<usize>()
}

fn value_bytes(value: &Value) -> usize {
    match value {
        Value::Null => 0,
        Value::Bool(_) => 1,
        Value::Int(_) | Value::Float(_) => 8,
        Value::Text(text) => text.len(),
        Value::Bytes(bytes) => bytes.len(),
    }
}

/// What a plan's reads and writes are built from: the engine, the table
/// and its columns.
struct Reads<'a> {
    engine: Engine,
    facts: &'a Facts,
    table: &'a str,
    /// Every column, read exactly.
    read_list: String,
    /// `ORDER BY` the key.
    order: String,
    /// The count and the bytes of the rows a condition finds.
    sizes: String,
}

impl<'a> Reads<'a> {
    fn new(engine: Engine, facts: &'a Facts, table: &'a str) -> Self {
        let quote = |name: &str| engine.dialect().quote_ident(name);
        let read_list: Vec<String> = facts
            .columns
            .iter()
            .map(|column| engine.read(&column.name))
            .collect();
        let order: Vec<String> = facts.key.iter().map(|name| quote(name)).collect();
        let row_bytes: Vec<String> = facts
            .columns
            .iter()
            .map(|column| engine.cell_bytes(&column.name))
            .collect();
        Self {
            engine,
            facts,
            table,
            read_list: read_list.join(", "),
            order: order.join(", "),
            sizes: format!(
                "{}, {}",
                engine.exact("COUNT(*)"),
                engine.exact(&format!("COALESCE(SUM({}), 0)", row_bytes.join(" + ")))
            ),
        }
    }

    fn quote(&self, name: &str) -> String {
        self.engine.dialect().quote_ident(name)
    }

    /// `(k1 = ? AND k2 = ?) OR (…)`, in key order.
    fn keyed(&self, rows: &[Keyed], params: &mut Vec<Value>) -> String {
        let rows: Vec<String> = rows
            .iter()
            .map(|keyed| {
                let parts: Vec<String> = self
                    .facts
                    .key
                    .iter()
                    .zip(&keyed.numbers)
                    .map(|(column, number)| {
                        params.push(Value::Int(*number));
                        format!(
                            "{} = {}",
                            self.quote(column),
                            self.engine.placeholder(params.len())
                        )
                    })
                    .collect();
                format!("({})", parts.join(" AND "))
            })
            .collect();
        rows.join(" OR ")
    }

    fn size_now(&self, condition: &str, params: &[Value]) -> Sql {
        Sql {
            text: format!(
                "SELECT {} FROM {} WHERE {condition}",
                self.sizes, self.table
            ),
            params: params.to_vec(),
        }
    }

    fn count_now(&self, condition: &str, params: &[Value]) -> Sql {
        Sql {
            text: format!(
                "SELECT {} FROM {} WHERE {condition}",
                self.engine.exact("COUNT(*)"),
                self.table
            ),
            params: params.to_vec(),
        }
    }

    /// The rows as the preview reads them, at most `rows`: no lock, the
    /// snapshot.
    fn read_now(&self, condition: &str, params: &[Value], rows: u64) -> Sql {
        Sql {
            text: format!(
                "SELECT {} FROM {} WHERE {condition} ORDER BY {} LIMIT {}",
                self.read_list,
                self.table,
                self.order,
                rows + 1
            ),
            params: params.to_vec(),
        }
    }

    /// The plan's statements but its pins: the transaction, the lock, the
    /// count and the rows read again under it, the keys to insert found
    /// absent, each change and each read back.
    fn statements(
        &self,
        changes: &[Change],
        condition: Option<&(String, Vec<Value>)>,
        inserts: &[Keyed],
        rows: usize,
    ) -> Statements {
        let engine = self.engine;
        let table = self.table;
        let size = condition.map(|(condition, params)| Sql {
            text: match engine {
                // Under the table's lock, and reading what is committed.
                Engine::Postgres | Engine::Sqlite => {
                    format!("SELECT {} FROM {table} WHERE {condition}", self.sizes)
                }
                // A locking read, which reads the latest rows, not the
                // snapshot's.
                Engine::MySql => format!(
                    "SELECT {} FROM {} WHERE {condition}{}",
                    self.sizes,
                    engine.locking_from(table),
                    engine.locking_suffix()
                ),
            },
            params: params.clone(),
        });
        let reread = condition.map(|(condition, params)| Sql {
            text: format!(
                "SELECT {} FROM {} WHERE {condition} ORDER BY {} LIMIT {}{}",
                self.read_list,
                engine.locking_from(table),
                self.order,
                rows + 1,
                engine.locking_suffix()
            ),
            params: params.clone(),
        });
        let absent = (!inserts.is_empty()).then(|| {
            let mut params = Vec::new();
            let condition = self.keyed(inserts, &mut params);
            Sql {
                text: format!(
                    "SELECT {} FROM {} WHERE {condition}{}",
                    self.read_list,
                    engine.locking_from(table),
                    engine.locking_suffix()
                ),
                params,
            }
        });
        let mut written = Vec::with_capacity(changes.len());
        let mut readback = Vec::with_capacity(changes.len());
        for change in changes {
            let (key, statement) = match change {
                Change::Update { key, set } => {
                    let mut params = Vec::new();
                    let set: Vec<String> = set
                        .iter()
                        .map(|(column, value)| {
                            params.push(value.value());
                            format!(
                                "{} = {}",
                                self.quote(column),
                                engine.placeholder(params.len())
                            )
                        })
                        .collect();
                    let found = self.where_key(key, &mut params);
                    (
                        key.clone(),
                        Sql {
                            text: format!(
                                "{} {table} SET {} WHERE {found}",
                                engine.update_verb(),
                                set.join(", ")
                            ),
                            params,
                        },
                    )
                }
                Change::Delete { key } => {
                    let mut params = Vec::new();
                    let found = self.where_key(key, &mut params);
                    (
                        key.clone(),
                        Sql {
                            text: format!("DELETE FROM {table} WHERE {found}"),
                            params,
                        },
                    )
                }
                Change::Insert { values } => {
                    let mut params = Vec::new();
                    let names: Vec<String> = values
                        .iter()
                        .map(|(column, _)| self.quote(column))
                        .collect();
                    let slots: Vec<String> = values
                        .iter()
                        .map(|(_, value)| {
                            params.push(value.value());
                            engine.placeholder(params.len())
                        })
                        .collect();
                    let key: Vec<(String, Scalar)> = self
                        .facts
                        .key
                        .iter()
                        .filter_map(|name| {
                            values.iter().find(|(column, _)| column == name).cloned()
                        })
                        .collect();
                    (
                        key,
                        Sql {
                            text: format!(
                                "{} {table} ({}) VALUES ({})",
                                engine.insert_verb(),
                                names.join(", "),
                                slots.join(", ")
                            ),
                            params,
                        },
                    )
                }
            };
            written.push(statement);
            let mut params = Vec::new();
            let found = self.where_key(&key, &mut params);
            readback.push(Sql {
                text: format!(
                    "SELECT {} FROM {table} WHERE {found}{}",
                    self.read_list,
                    engine.locking_suffix()
                ),
                params,
            });
        }
        let begin = match engine {
            Engine::Postgres => vec![
                crate::pg::with_local_settings("BEGIN ISOLATION LEVEL READ COMMITTED"),
                SAFE_SEARCH_PATH.to_owned(),
                "SET LOCAL lock_timeout = '5s'".to_owned(),
                "SET LOCAL statement_timeout = '30s'".to_owned(),
            ],
            Engine::MySql => vec![
                "SET SESSION TRANSACTION ISOLATION LEVEL REPEATABLE READ".to_owned(),
                "SET SESSION innodb_lock_wait_timeout = 5, lock_wait_timeout = 5, foreign_key_checks = 1"
                    .to_owned(),
                "START TRANSACTION READ WRITE".to_owned(),
            ],
            Engine::Sqlite => vec![
                "PRAGMA query_only = 0".to_owned(),
                "PRAGMA recursive_triggers = 0".to_owned(),
                // Never a wait in SQLite's busy handler, which nothing
                // interrupts: `apply` tries the lock again (`LOCK_RETRY`).
                "PRAGMA busy_timeout = 0".to_owned(),
            ],
        };
        let lock = match engine {
            // Conflicts with every insert, update and delete of the table,
            // and with itself and DDL; reads go on.
            Engine::Postgres => vec![Sql {
                text: format!("LOCK TABLE ONLY {table} IN SHARE ROW EXCLUSIVE MODE"),
                params: Vec::new(),
            }],
            // The table's metadata lock until the end, before the pins are
            // read again.
            Engine::MySql => vec![Sql {
                text: format!("SELECT 1 FROM {table} LIMIT 0 FOR UPDATE"),
                params: Vec::new(),
            }],
            // `BEGIN IMMEDIATE` holds the file.
            Engine::Sqlite => vec![Sql {
                text: "BEGIN IMMEDIATE".to_owned(),
                params: Vec::new(),
            }],
        };
        Statements {
            begin,
            lock,
            pins: Vec::new(),
            pinned: Vec::new(),
            size,
            sized: Vec::new(),
            reread,
            absent,
            changes: written,
            readback,
        }
    }

    /// `k1 = ? AND k2 = ?` for one row's key.
    fn where_key(&self, key: &[(String, Scalar)], params: &mut Vec<Value>) -> String {
        let parts: Vec<String> = key
            .iter()
            .map(|(column, value)| {
                params.push(value.value());
                format!(
                    "{} = {}",
                    self.quote(column),
                    self.engine.placeholder(params.len())
                )
            })
            .collect();
        parts.join(" AND ")
    }
}

/// Writes `plan` on `conn`, a session opened writable for it alone and
/// closed by the caller after, whatever this answers. `admit` is asked
/// before the first change and before `COMMIT`; a no rolls back.
pub async fn apply(
    conn: &crate::Connection,
    plan: &ChangePlan,
    admit: &(dyn Fn(Admission) -> bool + Send + Sync),
    hooks: &Hooks,
) -> Applied {
    let Some(engine) = engine(plan.dialect) else {
        return Applied::Failed(Failure::Database(None));
    };
    if conn.dialect() != Some(plan.dialect) || conn.access() != crate::Access::Writable {
        return Applied::Failed(Failure::Database(None));
    }
    let Some(mut session) = Session::of(conn).await else {
        return Applied::Failed(Failure::Database(None));
    };
    let applied = run(&mut session, engine, plan, admit, hooks).await;
    match applied {
        Applied::Committed { .. } | Applied::Uncertain => {}
        Applied::Stale { .. } | Applied::NotAdmitted | Applied::Failed(_) => {
            // The session is closed after: a rollback that fails leaves
            // nothing the server keeps.
            let _ = session.batch("ROLLBACK").await;
        }
    }
    applied
}

async fn run(
    session: &mut Session<'_>,
    engine: Engine,
    plan: &ChangePlan,
    admit: &(dyn Fn(Admission) -> bool + Send + Sync),
    hooks: &Hooks,
) -> Applied {
    let statements = &plan.statements;
    // Another file at the same path is another database.
    match session.file_identity() {
        Ok(found) => {
            let same = match (&found, &plan.file) {
                (Some(found), Some(planned)) => found.same(planned),
                (None, None) => true,
                (Some(_), None) | (None, Some(_)) => false,
            };
            if !same {
                return Applied::Stale { table: true };
            }
        }
        Err(failure) => return Applied::Failed(failure),
    }
    for text in &statements.begin {
        if let Err(failure) = session.batch(text).await {
            return Applied::Failed(failure);
        }
    }
    if let Some(check) = session.isolation_check().await {
        match check {
            Ok(true) => {}
            Ok(false) => return Applied::Failed(Failure::UnexpectedEffect),
            Err(failure) => return Applied::Failed(failure),
        }
    }
    let waiting_since = std::time::Instant::now();
    for sql in &statements.lock {
        loop {
            match session.rows(sql).await {
                Ok(_) => break,
                // SQLite's lock, held by another: tried again while the
                // write may wait, never from inside SQLite's busy handler.
                Err(Failure::Busy)
                    if session.is_sqlite() && waiting_since.elapsed() < LOCK_WAIT =>
                {
                    if !admit(Admission::Waiting) {
                        return Applied::NotAdmitted;
                    }
                    tokio::time::sleep(LOCK_RETRY).await;
                }
                Err(failure) => return Applied::Failed(failure),
            }
        }
    }
    // Under the lock: the file held is the one previewed, at its path.
    match session.file_still(plan.file.as_ref()).await {
        Ok(true) => {}
        Ok(false) => return Applied::Stale { table: true },
        Err(failure) => return Applied::Failed(failure),
    }
    let _ = hooks.at(Step::Locked).await;
    for (sql, expected) in statements.pins.iter().zip(&statements.pinned) {
        match session.rows(sql).await {
            Ok(rows) if same_rows(&rows, expected) => {}
            Ok(_) => return Applied::Stale { table: true },
            Err(failure) => return Applied::Failed(failure),
        }
    }
    // The rows' count and bytes first: a row grown or added since is
    // never read.
    if let Some(size) = &statements.size {
        match session.rows(size).await {
            Ok(sized) if same_rows(&sized, &statements.sized) => {}
            Ok(_) => return Applied::Stale { table: false },
            Err(failure) => return Applied::Failed(failure),
        }
    }
    if let Some(reread) = &statements.reread {
        match session.rows(reread).await {
            Ok(rows) if same_rows(&rows, &plan.rows) => {}
            Ok(_) => return Applied::Stale { table: false },
            Err(failure) => return Applied::Failed(failure),
        }
    }
    // The keys to insert are still no row's, and stay so: the lock (and
    // on MySQL the locking read's gap locks) keeps them free.
    if let Some(absent) = &statements.absent {
        match session.rows(absent).await {
            Ok(rows) if rows.is_empty() => {}
            Ok(_) => return Applied::Stale { table: false },
            Err(failure) => return Applied::Failed(failure),
        }
    }
    let _ = hooks.at(Step::Reread).await;
    if !admit(Admission::PreDml) {
        return Applied::NotAdmitted;
    }
    let mut written = 0u64;
    for (sql, change) in statements.changes.iter().zip(&plan.changes) {
        match session.execute(sql).await {
            Ok(done) => {
                let counted = match (engine, change) {
                    // MySQL counts rows changed, not found: an update that
                    // sets what the row holds counts none.
                    (Engine::MySql, Change::Update { .. }) => done.rows <= 1,
                    (Engine::MySql, Change::Delete { .. } | Change::Insert { .. })
                    | (Engine::Postgres | Engine::Sqlite, _) => done.rows == 1,
                };
                if !counted || done.warnings > 0 {
                    return Applied::Failed(Failure::UnexpectedEffect);
                }
                written += 1;
            }
            Err(failure) => return Applied::Failed(failure),
        }
    }
    // Each row as it must read now: updated, gone, or inserted.
    let expected = plan
        .after
        .iter()
        .map(|after| after.iter().cloned().collect::<Vec<_>>())
        .chain(plan.inserted.iter().map(|row| vec![row.clone()]));
    for (sql, expected) in statements.readback.iter().zip(expected) {
        match session.rows(sql).await {
            Ok(rows) if same_rows(&rows, &expected) => {}
            Ok(_) => return Applied::Failed(Failure::UnexpectedEffect),
            Err(failure) => return Applied::Failed(failure),
        }
    }
    // And still, once every row is changed and read back: then the commit
    // is asked for.
    match session.file_still(plan.file.as_ref()).await {
        Ok(true) => {}
        Ok(false) => return Applied::Failed(Failure::UnexpectedEffect),
        Err(failure) => return Applied::Failed(failure),
    }
    let _ = hooks.at(Step::Changed).await;
    if !admit(Admission::Commit) {
        return Applied::NotAdmitted;
    }
    let lose = hooks.at(Step::Committing).await;
    let committed = session.batch("COMMIT").await;
    match (committed, lose) {
        (Ok(()), HookAction::Go) => Applied::Committed { rows: written },
        // The database answered that a constraint checked at the commit
        // refused it, or (SQLite) that another holds the file: nothing was
        // written, and the caller rolls back what SQLite keeps open. Never
        // asked again.
        (Err(failure), HookAction::Go) if refused_at_commit(plan.dialect, &failure) => {
            Applied::Failed(failure)
        }
        (Ok(()) | Err(_), HookAction::LoseCommitAnswer) | (Err(_), HookAction::Go) => {
            Applied::Uncertain
        }
    }
}

/// Whether `COMMIT`'s failure is the database's own answer that it did
/// not keep the transaction: a deferred constraint refused it
/// (PostgreSQL's integrity class, SQLSTATE 23; SQLite's
/// `SQLITE_CONSTRAINT` and its extended codes), or SQLite could not take
/// the file from a reader (`SQLITE_BUSY` or `SQLITE_LOCKED`, extended
/// codes too: on SQLite, [`Failure::Busy`] is made only from its answer),
/// which leaves the transaction open and unwritten. Anything else, a lost
/// session above all, may have come after the commit took.
fn refused_at_commit(dialect: Dialect, failure: &Failure) -> bool {
    match dialect {
        Dialect::Postgres => match failure {
            Failure::Database(Some(code)) => code.len() == 5 && code.starts_with("23"),
            _ => false,
        },
        Dialect::Sqlite => match failure {
            Failure::Busy => true,
            Failure::Database(Some(code)) => {
                code.parse::<i64>().is_ok_and(|code| code & 0xff == 19)
            }
            _ => false,
        },
        Dialect::MySql | Dialect::BigQuery | Dialect::DuckDb | Dialect::ClickHouse => false,
    }
}

/// Whether two reads hold the same rows, cell for cell, exactly.
fn same_rows(a: &[Vec<Value>], b: &[Vec<Value>]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| crate::write::same(a, b))
        })
}
