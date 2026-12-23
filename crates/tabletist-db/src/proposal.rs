//! A change a program proposes, as Tabletist checks it, previews it and,
//! once a person approves it, writes it: one table, keyed rows, one
//! transaction (the design's §4 to §9).
//!
//! [`preview`] reads, in one read-only snapshot, the table's identity, its
//! shape and its effects (the **pins**) and every row the change names,
//! and builds the [`ChangePlan`]: every statement that will run, each with
//! its bound values. Nothing is written and nothing waits for a person.
//!
//! [`apply`] runs that plan and no other statement, on a session opened for
//! the approval: lock first, the pins read again and compared whole, the
//! rows read again under the lock and compared whole with those reviewed,
//! the keyed statements, each row read back, then `COMMIT`. Anything that
//! differs rolls everything back and says so. Two admissions, before the
//! first change and before `COMMIT`, ask the caller whether it may go on.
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
mod sqlite;

#[cfg(test)]
mod tests;

pub(crate) use session::Session;

/// The most changes one proposal names.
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
    fn bytes(&self) -> usize {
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
}

/// One change of a proposal.
#[derive(Clone, PartialEq)]
pub enum Change {
    /// One row, found by its whole primary key, given new values.
    Update {
        key: Vec<(String, Scalar)>,
        set: Vec<(String, Scalar)>,
    },
}

impl std::fmt::Debug for Change {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Update { key, set } => f
                .debug_struct("Update")
                .field("key", &key.len())
                .field("set", &set.len())
                .finish(),
        }
    }
}

/// What a program asked for: changes to one table.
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
    /// Outside what may be proposed: the table or operation not granted,
    /// a key that is not the primary key, a column set twice, a value of
    /// the wrong kind.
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
    /// A key names no row.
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
    /// How many rows the keys find and the bytes of their cells, read
    /// before the rows themselves, under the lock: compared with `sized`.
    pub size: Sql,
    /// What `size` read in the preview.
    pub sized: Vec<Vec<Value>>,
    /// The rows read again, under the lock, in key order.
    pub reread: Sql,
    /// The keyed statements, one row each.
    pub changes: Vec<Sql>,
    /// Each changed row read back by its key.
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
    /// The changes as the program sent them, after their check.
    pub changes: Vec<Change>,
    /// Each row as the preview read it, every column, in key order.
    pub rows: Vec<Vec<Value>>,
    /// Each row as it must read once written, in the same order.
    pub after: Vec<Vec<Value>>,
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
        self.rows.len()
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
            Dialect::BigQuery | Dialect::DuckDb => Seen {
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
            "changes": self.changes.iter().map(|change| match change {
                Change::Update { key, set } => serde_json::json!({
                    "operation": "update",
                    "key": key.iter().map(|(column, value)| serde_json::json!([column, value.json()])).collect::<Vec<_>>(),
                    "set": set.iter().map(|(column, value)| serde_json::json!([column, value.json()])).collect::<Vec<_>>(),
                }),
            }).collect::<Vec<_>>(),
            "rows": rows(&self.rows),
            "after": rows(&self.after),
            "statements": {
                "begin": statements.begin,
                "lock": statements.lock.iter().map(sql).collect::<Vec<_>>(),
                "pins": statements.pins.iter().map(sql).collect::<Vec<_>>(),
                "pinned": statements.pinned.iter().map(|rows_of| rows(rows_of)).collect::<Vec<_>>(),
                "size": sql(&statements.size),
                "sized": rows(&statements.sized),
                "reread": sql(&statements.reread),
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
        Dialect::BigQuery | Dialect::DuckDb => None,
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

    /// A value as a statement binds it.
    fn bind(scalar: &Scalar) -> Value {
        match scalar {
            Scalar::Null => Value::Null,
            Scalar::Int(number) => Value::Int(*number),
            Scalar::Text(text) => Value::Text(text.as_str().into()),
        }
    }

    fn update_verb(self) -> &'static str {
        match self {
            // A table's `ON CONFLICT REPLACE` would delete other rows.
            Self::Sqlite => "UPDATE OR ABORT",
            Self::Postgres | Self::MySql => "UPDATE",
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

/// Checks `request`, reads what it would touch in one read-only snapshot
/// on `conn`, and builds its plan. `allows` says whether the grant in
/// force allows updates of the table as the catalog names it: asked once
/// the name is resolved, before anything of the table is read. `hidden` is
/// what programs may not read of the connection.
pub async fn preview(
    conn: &crate::Connection,
    request: &Request,
    hidden: &Hidden,
    allows: &(dyn Fn(&ObjectRef) -> bool + Send + Sync),
    bounds: Bounds,
) -> Result<ChangePlan, Refused> {
    let engine = conn
        .dialect()
        .and_then(engine)
        .ok_or(Refused::NotSupported(
            "this type of connection takes no proposals",
        ))?;
    check_request(request, bounds)?;
    let mut session = Session::of(conn).await.ok_or(Refused::NotSupported(
        "this type of connection takes no proposals",
    ))?;
    let file = session.file_identity().map_err(Refused::Failed)?;
    // First the name, in a transaction of its own that reads the catalog
    // alone: the grant and the guards are asked of the table it names
    // before anything of the table is read or held.
    let named = in_read(&mut session, &[], async |session| {
        resolve(session, engine, request.schema.as_deref(), &request.table).await
    })
    .await?;
    if !allows(&named.object) {
        return Err(Refused::NotAllowed(
            "the table or the operation is not granted",
        ));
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
        let plan = plan(session, engine, request, &resolved, bounds).await?;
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
    for text in session.begin_read() {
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

/// The checks that need no database: counts, names, values, bytes.
fn check_request(request: &Request, bounds: Bounds) -> Result<(), Refused> {
    if request.changes.is_empty() {
        return Err(Refused::NotAllowed("a proposal names at least one change"));
    }
    if request.changes.len() > MAX_CHANGES || request.changes.len() > bounds.rows as usize {
        return Err(Refused::TooManyRows);
    }
    if request.table.is_empty() || request.schema.as_deref() == Some("") {
        return Err(Refused::NotAllowed("a table is named by its name"));
    }
    let too_long = |name: &str| name.len() > MAX_NAME_BYTES;
    if too_long(&request.table) || request.schema.as_deref().is_some_and(too_long) {
        return Err(Refused::NotAllowed("a name is longer than any table's"));
    }
    let mut bytes = 0usize;
    for change in &request.changes {
        match change {
            Change::Update { key, set } => {
                if key.is_empty() || set.is_empty() {
                    return Err(Refused::NotAllowed(
                        "an update names its row's key and at least one column to set",
                    ));
                }
                if key.len() + set.len() > MAX_COLUMNS_PER_CHANGE {
                    return Err(Refused::NotAllowed("a change names too many columns"));
                }
                if key.iter().chain(set).any(|(name, _)| too_long(name)) {
                    return Err(Refused::NotAllowed("a name is longer than any column's"));
                }
                for (_, value) in key.iter().chain(set) {
                    if let Scalar::Text(text) = value
                        && text.contains('\0')
                    {
                        return Err(Refused::NotAllowed("a text value holds a NUL character"));
                    }
                    bytes += value.bytes();
                }
            }
        }
    }
    if bytes > bounds.bytes as usize {
        return Err(Refused::TooLarge);
    }
    Ok(())
}

/// The preview's reads of a table its grant and guards allow, inside its
/// snapshot.
async fn plan(
    session: &mut Session<'_>,
    engine: Engine,
    request: &Request,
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
    let updates = checked_updates(request, &facts)?;
    let mut statements = statements(engine, resolved, &facts, &updates, pins, pinned);
    // How many rows and how many bytes, before a cell is read.
    let sized = session
        .rows(&statements.size_now)
        .await
        .map_err(Refused::Failed)?;
    let found = sized.first().and_then(|row| count(row.first()));
    let bytes = sized.first().and_then(|row| count(row.get(1)));
    match (found, bytes) {
        (Some(found), _) if found != updates.len() as u64 => return Err(Refused::UnknownRow),
        (Some(_), Some(bytes)) if bytes > u64::from(bounds.bytes) => {
            return Err(Refused::TooLarge);
        }
        (Some(_), Some(_)) => {}
        (None, _) | (_, None) => return Err(Refused::Failed(Failure::UnexpectedEffect)),
    }
    statements.plan.sized = sized;
    let rows = session
        .rows(&statements.read_now)
        .await
        .map_err(|failure| match failure {
            // SQLite text that is not UTF-8 (see `session::sqlite_rows`).
            Failure::UnexpectedEffect => {
                Refused::NotSupported("a cell holds text that is not UTF-8")
            }
            other => Refused::Failed(other),
        })?;
    if rows.len() != updates.len() {
        return Err(Refused::UnknownRow);
    }
    let key_at: Vec<usize> = facts
        .key
        .iter()
        .filter_map(|name| facts.columns.iter().position(|column| &column.name == name))
        .collect();
    let mut after = Vec::with_capacity(rows.len());
    let mut bytes = 0usize;
    for (row, update) in rows.iter().zip(&updates) {
        // In key order, as `updates` are: each row is the one its key names.
        let found: Vec<Value> = key_at.iter().map(|at| row[*at].clone()).collect();
        let named: Vec<Value> = update
            .key
            .iter()
            .map(|(_, value)| engine.read_form(value))
            .collect();
        if !found
            .iter()
            .zip(&named)
            .all(|(a, b)| crate::write::same(a, b))
        {
            return Err(Refused::UnknownRow);
        }
        bytes += row.iter().map(value_bytes).sum::<usize>();
        let mut written = row.clone();
        for (column, value) in &update.set {
            if let Some(at) = facts.columns.iter().position(|each| &each.name == column) {
                written[at] = engine.read_form(value);
            }
        }
        after.push(written);
    }
    if bytes > bounds.bytes as usize {
        return Err(Refused::TooLarge);
    }
    let plan = ChangePlan {
        dialect: engine.dialect(),
        table: resolved.object.clone(),
        columns: facts.columns.clone(),
        key: facts.key.clone(),
        changes: updates
            .iter()
            .map(|update| Change::Update {
                key: update.key.clone(),
                set: update.set.clone(),
            })
            .collect(),
        rows,
        after,
        statements: statements.plan,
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

fn value_bytes(value: &Value) -> usize {
    match value {
        Value::Null => 0,
        Value::Bool(_) => 1,
        Value::Int(_) | Value::Float(_) => 8,
        Value::Text(text) => text.len(),
        Value::Bytes(bytes) => bytes.len(),
    }
}

/// An update as checked: its key in key order, its set in the table's
/// column order.
#[derive(Clone)]
struct Update {
    key: Vec<(String, Scalar)>,
    set: Vec<(String, Scalar)>,
}

/// Each update checked against the table, in key order.
fn checked_updates(request: &Request, facts: &Facts) -> Result<Vec<Update>, Refused> {
    let column = |name: &str| facts.columns.iter().find(|column| column.name == name);
    let fits = |column: &PlanColumn, value: &Scalar| match (column.kind, value) {
        (_, Scalar::Null) => column.nullable,
        (ColumnKind::Integer { min, max }, Scalar::Int(number)) => (min..=max).contains(number),
        (ColumnKind::Text, Scalar::Text(_)) => true,
        (ColumnKind::Integer { .. } | ColumnKind::Text | ColumnKind::Other, _) => false,
    };
    let mut updates: Vec<(Vec<i64>, Update)> = Vec::with_capacity(request.changes.len());
    for change in &request.changes {
        let Change::Update { key, set } = change;
        // The whole primary key, each column once, nothing else.
        if key.len() != facts.key.len() {
            return Err(Refused::NotAllowed(
                "a row is found by its whole primary key",
            ));
        }
        let mut ordered_key = Vec::with_capacity(key.len());
        let mut numbers = Vec::with_capacity(key.len());
        for name in &facts.key {
            let mut named = key.iter().filter(|(column, _)| column == name);
            let (Some((_, value)), None) = (named.next(), named.next()) else {
                return Err(Refused::NotAllowed(
                    "a row is found by its whole primary key",
                ));
            };
            let Some(info) = column(name) else {
                return Err(Refused::NotAllowed(
                    "a row is found by its whole primary key",
                ));
            };
            let Scalar::Int(number) = value else {
                return Err(Refused::NotAllowed("a key's value is an integer"));
            };
            if !fits(info, value) {
                return Err(Refused::NotAllowed(
                    "a key's value is out of its column's range",
                ));
            }
            numbers.push(*number);
            ordered_key.push((name.clone(), value.clone()));
        }
        let mut ordered_set: Vec<(usize, String, Scalar)> = Vec::with_capacity(set.len());
        for (name, value) in set {
            let Some(at) = facts.columns.iter().position(|column| &column.name == name) else {
                return Err(Refused::NotAllowed("a column it sets is not the table's"));
            };
            let info = &facts.columns[at];
            if facts.key.contains(name) {
                return Err(Refused::NotAllowed("a key column is not set"));
            }
            match info.kind {
                ColumnKind::Integer { .. } | ColumnKind::Text => {}
                ColumnKind::Other => {
                    return Err(Refused::NotAllowed("only integer and text columns are set"));
                }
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
            if ordered_set.iter().any(|(_, column, _)| column == name) {
                return Err(Refused::NotAllowed("a column is set twice in one row"));
            }
            if !fits(info, value) {
                return Err(Refused::NotAllowed(
                    "a value is not of its column's kind, or out of its range, or null where the column is not nullable",
                ));
            }
            ordered_set.push((at, name.clone(), value.clone()));
        }
        ordered_set.sort_by_key(|(at, _, _)| *at);
        if updates.iter().any(|(other, _)| *other == numbers) {
            return Err(Refused::NotAllowed("a row is named twice"));
        }
        updates.push((
            numbers,
            Update {
                key: ordered_key,
                set: ordered_set
                    .into_iter()
                    .map(|(_, name, value)| (name, value))
                    .collect(),
            },
        ));
    }
    updates.sort_by(|(a, _), (b, _)| a.cmp(b));
    Ok(updates.into_iter().map(|(_, update)| update).collect())
}

/// The plan's statements, and the preview's own reads.
struct Built {
    plan: Statements,
    /// The count and bytes as the preview reads them: no lock.
    size_now: Sql,
    /// The rows as the preview reads them: no lock, the snapshot.
    read_now: Sql,
}

fn statements(
    engine: Engine,
    resolved: &Resolved,
    facts: &Facts,
    updates: &[Update],
    pins: Vec<Sql>,
    pinned: Vec<Vec<Vec<Value>>>,
) -> Built {
    let dialect = engine.dialect();
    let table = dialect.qualified(&resolved.object);
    let quote = |name: &str| dialect.quote_ident(name);
    let read_list: Vec<String> = facts
        .columns
        .iter()
        .map(|column| engine.read(&column.name))
        .collect();
    let read_list = read_list.join(", ");
    let order: Vec<String> = facts.key.iter().map(|name| quote(name)).collect();
    let order = order.join(", ");
    // `(k1 = ? AND k2 = ?) OR (…)`, in key order.
    let keyed = |updates: &[Update], params: &mut Vec<Value>| -> String {
        let rows: Vec<String> = updates
            .iter()
            .map(|update| {
                let parts: Vec<String> = update
                    .key
                    .iter()
                    .map(|(column, value)| {
                        params.push(Engine::bind(value));
                        format!("{} = {}", quote(column), engine.placeholder(params.len()))
                    })
                    .collect();
                format!("({})", parts.join(" AND "))
            })
            .collect();
        rows.join(" OR ")
    };
    let mut params = Vec::new();
    let where_all = keyed(updates, &mut params);
    let read_now = Sql {
        text: format!("SELECT {read_list} FROM {table} WHERE {where_all} ORDER BY {order}"),
        params: params.clone(),
    };
    let row_bytes: Vec<String> = facts
        .columns
        .iter()
        .map(|column| engine.cell_bytes(&column.name))
        .collect();
    let sizes = format!(
        "{}, {}",
        engine.exact("COUNT(*)"),
        engine.exact(&format!("COALESCE(SUM({}), 0)", row_bytes.join(" + ")))
    );
    let size_now = Sql {
        text: format!("SELECT {sizes} FROM {table} WHERE {where_all}"),
        params: params.clone(),
    };
    let size = Sql {
        text: match engine {
            // Under the table's lock, and reading what is committed.
            Engine::Postgres | Engine::Sqlite => size_now.text.clone(),
            // A locking read, which reads the latest rows, not the
            // snapshot's.
            Engine::MySql => format!(
                "SELECT {sizes} FROM {} WHERE {where_all}{}",
                engine.locking_from(&table),
                engine.locking_suffix()
            ),
        },
        params: params.clone(),
    };
    let reread = Sql {
        text: format!(
            "SELECT {read_list} FROM {} WHERE {where_all} ORDER BY {order}{}",
            engine.locking_from(&table),
            engine.locking_suffix()
        ),
        params,
    };
    let mut changes = Vec::with_capacity(updates.len());
    let mut readback = Vec::with_capacity(updates.len());
    for update in updates {
        let mut params = Vec::new();
        let set: Vec<String> = update
            .set
            .iter()
            .map(|(column, value)| {
                params.push(Engine::bind(value));
                format!("{} = {}", quote(column), engine.placeholder(params.len()))
            })
            .collect();
        let found = keyed(std::slice::from_ref(update), &mut params);
        changes.push(Sql {
            text: format!(
                "{} {table} SET {} WHERE {found}",
                engine.update_verb(),
                set.join(", ")
            ),
            params,
        });
        let mut params = Vec::new();
        let found = keyed(std::slice::from_ref(update), &mut params);
        readback.push(Sql {
            text: format!(
                "SELECT {read_list} FROM {table} WHERE {found}{}",
                engine.locking_suffix()
            ),
            params,
        });
    }
    let begin = match engine {
        Engine::Postgres => vec![
            "BEGIN ISOLATION LEVEL READ COMMITTED".to_owned(),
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
    Built {
        plan: Statements {
            begin,
            lock,
            pins,
            pinned,
            size,
            sized: Vec::new(),
            reread,
            changes,
            readback,
        },
        size_now,
        read_now,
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
    // The rows' count and bytes first: a row grown since is never read.
    match session.rows(&statements.size).await {
        Ok(sized) if same_rows(&sized, &statements.sized) => {}
        Ok(_) => return Applied::Stale { table: false },
        Err(failure) => return Applied::Failed(failure),
    }
    match session.rows(&statements.reread).await {
        Ok(rows) if same_rows(&rows, &plan.rows) => {}
        Ok(_) => return Applied::Stale { table: false },
        Err(failure) => return Applied::Failed(failure),
    }
    let _ = hooks.at(Step::Reread).await;
    if !admit(Admission::PreDml) {
        return Applied::NotAdmitted;
    }
    let mut written = 0u64;
    for sql in &statements.changes {
        match session.execute(sql).await {
            Ok(done) => {
                let counted = match engine {
                    // MySQL counts rows changed, not found: an update that
                    // sets what the row holds counts none.
                    Engine::MySql => done.rows <= 1,
                    Engine::Postgres | Engine::Sqlite => done.rows == 1,
                };
                if !counted || done.warnings > 0 {
                    return Applied::Failed(Failure::UnexpectedEffect);
                }
                written += 1;
            }
            Err(failure) => return Applied::Failed(failure),
        }
    }
    for (sql, expected) in statements.readback.iter().zip(&plan.after) {
        match session.rows(sql).await {
            Ok(rows) if same_rows(&rows, std::slice::from_ref(expected)) => {}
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
        (Ok(()) | Err(_), HookAction::LoseCommitAnswer) | (Err(_), HookAction::Go) => {
            Applied::Uncertain
        }
    }
}

/// Whether two reads hold the same rows, cell for cell, exactly.
fn same_rows(a: &[Vec<Value>], b: &[Vec<Value>]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| crate::write::same(a, b))
        })
}
