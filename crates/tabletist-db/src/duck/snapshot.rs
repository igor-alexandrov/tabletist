//! A native `.duckdb` file served as it is to programs: the standalone
//! command line's DuckDB connection. Not a Files connection, and none of
//! its code opens one: no file is read as a table, no saved connection is
//! attached, no extension is installed or loaded, and nothing is written.
//!
//! Whoever opens one has checked that only an administrator can change the
//! file, and that none of the files DuckDB would replay is beside it
//! ([`SIDECARS`]). What is held here:
//!
//! - The file is attached read-only to an empty session in memory, whose
//!   settings are fixed and then locked: no file or address but the
//!   snapshot's can be opened, no extension loaded, nothing spilled to
//!   disk, and memory, threads and time are bounded.
//! - Only the snapshot's own tables are served. A view, and a table with a
//!   generated column, hold SQL of their own, and are left out.
//! - A statement is never run as it came: `render` writes another from
//!   the parts of it that it knows, over the tables served.
//! - DuckDB's words are not passed on: they can name the file, a table or
//!   another process. A failure is told as its kind.
//!
//! Like a Files connection it keeps nothing hidden or masked in SQL
//! ([`Refusal::NotKeptOnFiles`]): while a rule hides or masks anything, no
//! statement runs, and what is listed leaves it out.

mod render;

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::{InterruptOnDrop, MAIN, Watch, batch_rows, bound, column_meta, map_error};
use crate::agent::{self, Answer, Catalog, Hidden, Limits, Read, Refusal, Relation, Sources};
use crate::{
    CancelHandle, CancelInner, ColumnInfo, ColumnMeta, Dialect, Error, MAX_LISTED, ObjectInfo,
    ObjectKind, ObjectRef, Result, ScriptOutcome, StatementOutcome, StatementResult, StopFlag,
    Structure, Value,
};
use render::ATTACHED;

/// The files DuckDB keeps changes in beside a database, by what follows its
/// name. A read-only session replays them too, so a snapshot has none.
pub const SIDECARS: [&str; 3] = [".wal", ".wal.checkpoint", ".wal.recovery"];

/// How much of a file [`check_header`] reads.
pub const HEADER_BYTES: usize = 28;

/// The most memory DuckDB's own buffers may take. What it cannot do in it
/// fails: nothing is spilled to disk.
const MEMORY: &str = "512MiB";
const THREADS: i64 = 2;

/// The most bytes of values an answer holds: it ends before the row that
/// would pass them.
const MAX_READ_BYTES: usize = 8 * 1024 * 1024;
/// The largest batch taken apart into values.
const MAX_BATCH_BYTES: usize = 64 * 1024 * 1024;

/// Why the first bytes of a file, `header`, are not a snapshot's, or `None`
/// where they are: a DuckDB database, not encrypted.
pub fn check_header(header: &[u8]) -> Option<&'static str> {
    // A checksum, the four letters, the storage's version and the flags.
    let Some((head, _)) = header.split_at_checked(HEADER_BYTES) else {
        return Some("is not a DuckDB database");
    };
    if &head[8..12] != b"DUCK" {
        return Some("is not a DuckDB database");
    }
    // The lowest bit of the first flag.
    (head[20] & 1 != 0).then_some("is encrypted: a snapshot is served without a key")
}

/// Why `path` is not one a snapshot may have, or `None` where it is: its
/// name ends in `.duckdb`, in letters of either case, and DuckDB can take
/// it for no other than the one file it names. A `?` in it would, since
/// DuckDB puts the names of [`SIDECARS`] before one, and so would a
/// pattern's characters.
pub fn check_path(path: &Path) -> Option<&'static str> {
    let Some(text) = path.to_str() else {
        return Some("is not UTF-8");
    };
    if text.contains(['?', '*', '[', ']']) || text.chars().any(char::is_control) {
        return Some("holds a character DuckDB reads as more than a name: ?, *, [ or ]");
    }
    let named = path
        .extension()
        .is_some_and(|suffix| suffix.eq_ignore_ascii_case("duckdb"));
    (!named).then_some("does not end in .duckdb")
}

/// Whether `sql` is a statement a snapshot runs, as far as can be said
/// without one: its tables and columns are looked up when it runs. It has
/// passed [`agent::analysed`].
///
/// It blocks until a thread of its own has parsed the statement.
pub fn check(sql: &str) -> Result<()> {
    agent::on_a_deep_stack(|| render::render(sql, None, 1).map(drop)).map_err(Error::Agent)?
}

/// A table of the snapshot, as it is served.
#[derive(Debug, Clone, PartialEq, Default)]
struct Table {
    schema: String,
    name: String,
    rows: Option<u64>,
    columns: Vec<ColumnInfo>,
    primary_key: Vec<String>,
}

/// What the snapshot's catalog holds.
#[derive(Debug, Default)]
struct Held {
    /// The tables served, by schema and name.
    tables: Vec<Table>,
    /// Every table and view with its columns, those left out too: what a
    /// rule's names are looked up in, so that one that names a view still
    /// names something.
    catalog: Catalog,
}

/// An open snapshot, read-only.
pub struct Snapshot {
    inner: Arc<Mutex<duckdb::Connection>>,
    interrupt: Arc<duckdb::InterruptHandle>,
    running: Arc<AtomicU64>,
    calls: AtomicU64,
    held: Arc<Held>,
}

/// The snapshot could not be opened, for a reason said without DuckDB's
/// words.
fn unopened(why: &str) -> Error {
    Error::Connect(format!("the DuckDB snapshot {why}"))
}

fn opened(path: &Path, timeout: Duration) -> Result<(duckdb::Connection, Held)> {
    if let Some(why) = check_path(path) {
        return Err(unopened(&format!("has a path that {why}")));
    }
    let Some(file) = path.to_str() else {
        return Err(unopened("has a path that is not UTF-8"));
    };
    let failed = |_: duckdb::Error| unopened("could not be opened");
    let config = duckdb::Config::default()
        .enable_autoload_extension(false)
        .and_then(|config| config.with("autoinstall_known_extensions", "false"))
        .and_then(|config| config.with("allow_community_extensions", "false"))
        .and_then(|config| config.with("allow_persistent_secrets", "false"))
        .and_then(|config| config.max_memory(MEMORY))
        .and_then(|config| config.threads(THREADS))
        .map_err(failed)?;
    let connection = duckdb::Connection::open_in_memory_with_flags(config).map_err(failed)?;
    let millis = timeout.as_millis().clamp(1, 3_600_000);
    connection
        .execute_batch(&format!(
            "SET http_proxy = '';
             SET temp_directory = '';
             SET max_temp_directory_size = '0B';
             SET max_execution_time = {millis};
             ATTACH {} AS {ATTACHED} (TYPE duckdb, READ_ONLY);
             SET enable_external_access = false;
             SET lock_configuration = true;",
            Dialect::DuckDb.literal(file)
        ))
        .map_err(failed)?;
    // Each asked for again: a setting that did not take is no snapshot.
    let fenced: bool = connection
        .query_row(
            &format!(
                "SELECT current_setting('lock_configuration')
                    AND NOT current_setting('enable_external_access')
                    AND NOT current_setting('autoload_known_extensions')
                    AND NOT current_setting('autoinstall_known_extensions')
                    AND current_setting('temp_directory') = ''
                    AND current_setting('threads') = {THREADS}
                    AND (SELECT count(*) = 1 AND bool_and(readonly AND NOT encrypted)
                         FROM duckdb_databases() WHERE database_name = '{ATTACHED}')"
            ),
            [],
            |row| row.get(0),
        )
        .map_err(failed)?;
    if !fenced {
        return Err(unopened("could not be opened read-only and apart"));
    }
    let held = held(&connection).map_err(|_| unopened("could not be read"))?;
    Ok((connection, held))
}

/// Reads the snapshot's catalog, once: nobody changes it.
fn held(connection: &duckdb::Connection) -> Result<Held> {
    let mut held = Held::default();
    let mut statement = connection
        .prepare(&format!(
            "SELECT schema_name, table_name, estimated_size, false
             FROM duckdb_tables() WHERE database_name = '{ATTACHED}' AND NOT internal
             UNION ALL
             SELECT schema_name, view_name, NULL, true
             FROM duckdb_views() WHERE database_name = '{ATTACHED}' AND NOT internal
             ORDER BY 1, 2"
        ))
        .map_err(map_error)?;
    let mut relations = statement.query([]).map_err(map_error)?;
    while let Some(row) = relations.next().map_err(map_error)? {
        let (schema, name): (String, String) = (
            row.get(0).map_err(map_error)?,
            row.get(1).map_err(map_error)?,
        );
        let rows: Option<i64> = row.get(2).map_err(map_error)?;
        let view: bool = row.get(3).map_err(map_error)?;
        held.catalog.relations.push(Relation {
            schema: schema.clone(),
            name: name.clone(),
            depends_on: Vec::new(),
            opaque: false,
            part: false,
            view,
        });
        if !view {
            held.tables.push(Table {
                schema,
                name,
                rows: rows.and_then(|rows| u64::try_from(rows).ok()),
                ..Table::default()
            });
        }
    }
    let mut statement = connection
        .prepare(&format!(
            "SELECT schema_name, table_name, column_name, data_type, is_nullable,
                    coalesce(is_generated, true)
             FROM duckdb_columns() WHERE database_name = '{ATTACHED}' AND NOT internal
             ORDER BY schema_name, table_name, column_index"
        ))
        .map_err(map_error)?;
    let mut columns = statement.query([]).map_err(map_error)?;
    let mut generating = Vec::new();
    while let Some(row) = columns.next().map_err(map_error)? {
        let text = |at: usize| row.get::<_, String>(at).map_err(map_error);
        let (schema, table, name) = (text(0)?, text(1)?, text(2)?);
        let at = held
            .tables
            .iter()
            .position(|each| each.schema == schema && each.name == table);
        if let Some(at) = at {
            if row.get::<_, bool>(5).map_err(map_error)? {
                generating.push(at);
            }
            // Its default is not told: it is SQL, and may name a sequence, a
            // hidden table or anything else its author wrote.
            held.tables[at].columns.push(ColumnInfo {
                name: name.clone(),
                type_name: type_shown(&text(3)?),
                nullable: row.get(4).map_err(map_error)?,
                ..ColumnInfo::default()
            });
        }
        held.catalog.columns.push((schema, table, name));
    }
    let mut statement = connection
        .prepare(&format!(
            "SELECT schema_name, table_name, unnest(constraint_column_names)
             FROM duckdb_constraints()
             WHERE database_name = '{ATTACHED}' AND constraint_type = 'PRIMARY KEY'"
        ))
        .map_err(map_error)?;
    let mut keys = statement.query([]).map_err(map_error)?;
    while let Some(row) = keys.next().map_err(map_error)? {
        let text = |at: usize| row.get::<_, String>(at).map_err(map_error);
        let (schema, table, column) = (text(0)?, text(1)?, text(2)?);
        if let Some(table) = held
            .tables
            .iter_mut()
            .find(|each| each.schema == schema && each.name == table)
        {
            table.primary_key.push(column);
        }
    }
    let mut at = 0;
    held.tables.retain(|_| {
        at += 1;
        !generating.contains(&(at - 1))
    });
    Ok(held)
}

/// A column's type without the values an `ENUM` lists: they are data, and
/// the column may be masked.
fn type_shown(name: &str) -> String {
    match name.find("ENUM(") {
        None => name.to_owned(),
        Some(0) => "ENUM".to_owned(),
        Some(_) => name.split('(').next().unwrap_or_default().to_owned(),
    }
}

/// DuckDB's error as its kind. Its words quote values, name the file and
/// suggest tables.
fn told(error: duckdb::Error) -> Error {
    let error = map_error(error);
    let Error::Query { message, .. } = &error else {
        return error;
    };
    let kind = message.split_once(" Error").map_or("", |(kind, _)| kind);
    Error::query(match kind {
        "Conversion" => "A value could not be read as the type the statement asks for.",
        "Out of Range" => "A number is out of its type's range.",
        "Out of Memory" => {
            "The statement needs more memory than a snapshot's reads may take. Read fewer rows \
             or columns, or group by less."
        }
        "Binder" => {
            "The statement does not fit the types of its columns, or selects a column that is \
             neither grouped by nor in an aggregate."
        }
        _ => "DuckDB could not run the statement.",
    })
}

/// How much memory `values` take, about.
fn weight(values: &[Value]) -> usize {
    values
        .iter()
        .map(|value| match value {
            Value::Text(text) => text.len(),
            Value::Bytes(bytes) => bytes.len(),
            Value::Null | Value::Bool(_) | Value::Int(_) | Value::Float(_) => 8,
        })
        .sum()
}

/// What a read brings back: its columns, its rows, and whether there were
/// more.
type Rows = (Vec<ColumnMeta>, Vec<Vec<Value>>, bool);

/// Runs `text` and reads at most `limit` rows and [`MAX_READ_BYTES`] of it.
fn rows(
    connection: &duckdb::Connection,
    text: &str,
    params: Vec<duckdb::types::Value>,
    limit: usize,
) -> Result<Rows> {
    let mut statement = connection.prepare(text).map_err(told)?;
    let stream = statement
        .stream_arrow(duckdb::params_from_iter(params))
        .map_err(told)?;
    let columns = stream
        .get_schema()
        .fields()
        .iter()
        .map(|field| column_meta(field))
        .collect();
    let too_large = || {
        Error::query(
            "The answer's values are too large to read. Select fewer columns or rows, or a part \
             of each text.",
        )
    };
    let (mut rows, mut bytes) = (Vec::new(), 0);
    for batch in stream {
        let batch = batch.map_err(told)?;
        if batch.get_array_memory_size() > MAX_BATCH_BYTES {
            return Err(too_large());
        }
        let read = batch_rows(&batch)
            .map_err(|_| Error::query("A value of the answer could not be read."))?;
        for row in read {
            bytes += weight(&row);
            // This row is one more than fits, so there is more, and nothing
            // further is asked of DuckDB, which could fail.
            if rows.len() == limit || bytes > MAX_READ_BYTES {
                return match rows.is_empty() && limit > 0 {
                    true => Err(too_large()),
                    false => Ok((columns, rows, true)),
                };
            }
            rows.push(row);
        }
    }
    Ok((columns, rows, false))
}

impl Snapshot {
    /// Opens the snapshot at `path`, whose statements DuckDB itself ends
    /// after `timeout`. The caller has checked who may write the file and
    /// what is beside it, and checks both again once this is open.
    pub async fn open(path: &Path, timeout: Duration) -> Result<Self> {
        let path = path.to_owned();
        let (connection, held) = tokio::task::spawn_blocking(move || opened(&path, timeout))
            .await
            .map_err(|error| Error::Io(error.to_string()))??;
        Ok(Self {
            interrupt: connection.interrupt_handle(),
            inner: Arc::new(Mutex::new(connection)),
            running: Arc::default(),
            calls: AtomicU64::new(0),
            held: Arc::new(held),
        })
    }

    /// A handle that ends the statement this runs, from any task.
    pub fn cancel_handle(&self) -> CancelHandle {
        CancelHandle(CancelInner::Files(Arc::clone(&self.interrupt)))
    }

    /// `main`, then the other schemas with a table that is served.
    pub fn list_schemas(&self) -> Vec<String> {
        let mut schemas = vec![MAIN.to_owned()];
        for table in &self.held.tables {
            if !schemas.contains(&table.schema) {
                schemas.push(table.schema.clone());
            }
        }
        schemas.truncate(MAX_LISTED as usize);
        schemas
    }

    /// See [`crate::Connection::schema_context`]: a name is one of
    /// `main`'s, or is written with another schema.
    pub fn schema_context(&self) -> Option<String> {
        Some(serde_json::json!(self.list_schemas()).to_string())
    }

    /// The tables of `schema` that are served.
    pub fn list_objects(&self, schema: &str) -> Vec<ObjectInfo> {
        self.held
            .tables
            .iter()
            .filter(|table| table.schema == schema)
            .take(MAX_LISTED as usize)
            .map(|table| ObjectInfo {
                name: table.name.clone(),
                kind: ObjectKind::Table,
                estimated_rows: table.rows,
            })
            .collect()
    }

    /// The columns and the primary key of a table that is served.
    pub fn describe(&self, object: &ObjectRef) -> Result<Structure> {
        self.held
            .tables
            .iter()
            .find(|table| table.schema == object.schema && table.name == object.name)
            .map(|table| Structure {
                columns: table.columns.clone(),
                primary_key: table.primary_key.clone(),
                ..Structure::default()
            })
            .ok_or_else(|| Error::query(format!("no such table or view: {}", object.name)))
    }

    /// What `sources` hide and mask of the snapshot, for what is listed.
    pub fn agent_hidden(&self, sources: &Sources) -> Hidden {
        Hidden::of(Dialect::DuckDb, &self.held.catalog, sources)
    }

    /// Runs a statement that passed [`agent::check_read`], written again by
    /// `render`, as [`crate::Connection::run_agent_read`] runs one on a
    /// Files connection: refused while `sources` hide or mask anything.
    pub async fn run_agent_read(
        &self,
        read: &Read,
        limits: Limits,
        sources: &Sources,
        stop: &StopFlag,
    ) -> Result<Answer> {
        let Dialect::DuckDb = read.dialect() else {
            return Err(Error::query(
                "the statement was checked for another kind of database",
            ));
        };
        if sources.policy_unread {
            return Err(Error::Agent(Refusal::PolicyNeedsFixing));
        }
        if sources.guards_anything() {
            return Err(Error::Agent(Refusal::NotKeptOnFiles));
        }
        let (held, stopped) = (Arc::clone(&self.held), stop.clone());
        let (text, params) = (read.text().to_owned(), read.params().to_vec());
        let interrupt = Arc::clone(&self.interrupt);
        let outcome = self
            .run(move |connection| {
                let most = u64::from(limits.rows) + 1;
                let rendered =
                    agent::on_a_deep_stack(|| render::render(&text, Some(&held.tables), most))
                        .map_err(Error::Agent)??;
                let sent = rendered
                    .order
                    .iter()
                    .map(|at| params.get(*at).map(bound))
                    .collect::<Option<Vec<_>>>()
                    .filter(|sent| sent.len() == params.len())
                    .ok_or(Error::Agent(Refusal::NotParsed))?;
                let deadline = Instant::now().checked_add(limits.timeout);
                let watch = Watch::start(interrupt, stopped.clone(), deadline);
                in_a_read(connection, &stopped, watch, |connection| {
                    rows(connection, &rendered.text, sent, limits.rows as usize)
                })
            })
            .await?;
        agent::answer(outcome, stop)
    }

    /// Runs `work` on the blocking pool with the session. Dropped before
    /// it is over, its statement is interrupted, and no other call's.
    async fn run<T: Send + 'static>(
        &self,
        work: impl FnOnce(&duckdb::Connection) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let call = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
        let given_up = Arc::new(AtomicBool::new(false));
        let guard = InterruptOnDrop {
            interrupt: Arc::clone(&self.interrupt),
            running: Arc::clone(&self.running),
            given_up: Arc::clone(&given_up),
            call,
            armed: true,
        };
        let (inner, running) = (Arc::clone(&self.inner), Arc::clone(&self.running));
        let result = tokio::task::spawn_blocking(move || {
            let connection = inner
                .lock()
                .map_err(|_| Error::ConnectionLost("the DuckDB session was poisoned".into()))?;
            running.store(call, Ordering::SeqCst);
            let result = match given_up.load(Ordering::SeqCst) {
                true => Err(Error::Cancelled),
                false => work(&connection),
            };
            running.store(0, Ordering::SeqCst);
            result
        })
        .await;
        guard.disarm();
        result.map_err(|_| Error::ConnectionLost("the DuckDB worker panicked".into()))?
    }
}

/// Runs `work` in a read-only transaction that is rolled back, and gives
/// what it came to as a script of one statement. `watch` ends before the
/// rollback, so no interrupt reaches it.
fn in_a_read(
    connection: &duckdb::Connection,
    stop: &StopFlag,
    watch: Watch,
    work: impl FnOnce(&duckdb::Connection) -> Result<Rows>,
) -> Result<ScriptOutcome> {
    let mut outcome = ScriptOutcome::default();
    if stop.is_stopped() {
        outcome.stopped = true;
        return Ok(outcome);
    }
    connection
        .execute_batch("BEGIN TRANSACTION READ ONLY")
        .map_err(told)?;
    let started = Instant::now();
    let result = work(connection);
    let elapsed = started.elapsed();
    drop(watch);
    stop.finish();
    connection.execute_batch("ROLLBACK").map_err(told)?;
    outcome.results.push(StatementResult {
        elapsed,
        outcome: match result {
            Ok((columns, rows, truncated)) => StatementOutcome::Rows {
                columns,
                rows,
                truncated,
                origins: Vec::new(),
            },
            Err(Error::Cancelled) => StatementOutcome::Cancelled,
            Err(error) => StatementOutcome::Error {
                error,
                position: None,
            },
        },
    });
    Ok(outcome)
}

#[cfg(test)]
#[path = "snapshot/tests.rs"]
mod tests;
