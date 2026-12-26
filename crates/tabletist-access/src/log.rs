//! The log of calls: one entry for each call a tool answered or refused,
//! in a SQLite file of the person's own. It holds what was asked and what
//! came of it, and never a row's value.
//!
//! The file is opened once and written from the runtime's blocking pool,
//! by one task at a time, which writes together the entries that wait.

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use rusqlite::{
    Connection, ErrorCode, OpenFlags, OptionalExtension, Row, Transaction, TransactionBehavior,
    params,
};
use tokio::sync::oneshot;

use crate::tracked::{self, Permit, Reference, Tracking, Withheld};

/// The schema's version, in `PRAGMA user_version`.
const VERSION: i64 = 1;

/// How long a write waits for another connection's lock on the file. This
/// process is the log's one writer, bar a second Tabletist that is open at
/// the same time, and an entry is written in an instant.
const LOCK_WAIT: Duration = Duration::from_secs(2);

/// How long a process waits for another's write to a shared log
/// ([`Log::open_shared`]).
pub const SHARED_LOCK_WAIT: Duration = Duration::from_secs(5);

/// Why a shared log's setup did not finish: a lock another process held,
/// which is worth another try, or anything else, which is not.
enum Laid {
    Busy(LogError),
    Other(LogError),
}

impl From<rusqlite::Error> for Laid {
    fn from(error: rusqlite::Error) -> Self {
        let busy = matches!(
            error.sqlite_error_code(),
            Some(rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked)
        );
        if busy {
            Self::Busy(error.into())
        } else {
            Self::Other(error.into())
        }
    }
}

/// Every column the plan gives the log. Those a write's approval fills
/// (`reason`, `note`, `decided_ms`) and the masked columns are here from
/// the start, so that the file is not changed for them.
const SCHEMA: &str = "
CREATE TABLE calls (
  id            INTEGER PRIMARY KEY,
  at_ms         INTEGER NOT NULL,
  session       TEXT    NOT NULL,
  agent         TEXT    NOT NULL,
  project       TEXT,
  transport     TEXT    NOT NULL,
  connection_id TEXT,
  connection    TEXT,
  tool          TEXT    NOT NULL,
  sql           TEXT,
  params        TEXT,
  reason        TEXT,
  request       TEXT,
  result        TEXT    NOT NULL,
  code          TEXT,
  message       TEXT,
  note          TEXT,
  ran_as        TEXT,
  rows          INTEGER,
  matched       INTEGER,
  columns       INTEGER,
  bytes         INTEGER,
  masked        TEXT,
  took_ms       INTEGER,
  decided_ms    INTEGER
);
CREATE INDEX calls_at         ON calls (at_ms);
CREATE INDEX calls_agent      ON calls (agent, at_ms);
CREATE INDEX calls_connection ON calls (connection_id, at_ms);
CREATE INDEX calls_result     ON calls (result, at_ms);
";

/// The columns a tracked call fills ([`Tracking`]), which a log made
/// before there were any gains as it is opened to be written: each may be
/// null, and [`VERSION`] stays what it is, so that an older Tabletist still
/// reads the file, writes to it and forgets its old calls. A reference is
/// a column and not a table of its own: it goes when its call goes.
const TRACKING: [&str; 4] = ["reference", "investigation", "replay", "seal"];

const TRACKING_INDEXES: &str = "
CREATE UNIQUE INDEX IF NOT EXISTS calls_reference ON calls (reference)
  WHERE reference IS NOT NULL;
CREATE INDEX IF NOT EXISTS calls_investigation ON calls (connection_id, investigation, id)
  WHERE investigation IS NOT NULL;
";

/// One call.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Entry {
    /// When the call arrived, in milliseconds of Unix time.
    pub at_ms: i64,
    pub session: String,
    /// What the client calls itself. A label, not an identity.
    pub agent: String,
    pub project: Option<String>,
    pub transport: String,
    /// `None` for a call that named no connection, or none an agent may
    /// see.
    pub connection_id: Option<String>,
    /// The connection's name as it was then.
    pub connection: Option<String>,
    pub tool: String,
    pub sql: Option<String>,
    /// The statement's values, as JSON: the list as it came, or, where
    /// that is more than 100 kB, `{"cut": its start, "bytes": its length}`.
    pub params: Option<String>,
    /// The tables `describe_schema` was asked for.
    pub request: Option<String>,
    /// `ok`, `refused`, `error`, `timeout`, `cancelled` or `stopped`.
    pub result: String,
    pub code: Option<String>,
    /// The refusal's sentence. For a database's own error, its code and
    /// not its words, which can quote a row.
    pub message: Option<String>,
    pub ran_as: Option<String>,
    /// The rows the agent was sent.
    pub rows: Option<i64>,
    /// The statement's rows, where that is known.
    pub matched: Option<i64>,
    pub columns: Option<i64>,
    /// The answer's size as JSON.
    pub bytes: Option<i64>,
    /// The answer's masked columns, by name, as a JSON list: the call
    /// answered `•••` for each of their values.
    pub masked: Option<String>,
    pub took_ms: Option<i64>,
    /// What a tracked call has beside the rest. A page of the log gives its
    /// reference and its label, and never what a replay needs, which only
    /// [`Log::by_reference`] reads.
    pub tracking: Tracking,
}

/// Why the log could not be read or written. Its words name the file and
/// SQLite's own error, never a call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogError(String);

impl fmt::Display for LogError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for LogError {}

impl From<rusqlite::Error> for LogError {
    fn from(error: rusqlite::Error) -> Self {
        Self(error.to_string())
    }
}

/// A call as the log has it, with its place there: what the next page is
/// read from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Logged {
    pub id: i64,
    pub entry: Entry,
}

/// A page of the log, the newest first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Page {
    pub calls: Vec<Logged>,
    /// How many calls the log holds of what was asked: those that pass
    /// the filter.
    pub total: u64,
    /// Whether there are older ones.
    pub more: bool,
    /// The agents that called, on the filter's connection or on every one,
    /// whatever else it asks: what the agent filter offers. Read with a
    /// first page alone; empty with a later one.
    pub agents: Vec<String>,
    /// Whether the reference asked for is another connection's call, which
    /// is not in the page: for whoever asks to be told to look there.
    pub elsewhere: bool,
}

/// The calls under one label on one connection. The same label on another
/// connection is another group, whatever the two are called.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub connection_id: String,
    /// The connection's name as its latest call has it.
    pub connection: Option<String>,
    pub investigation: String,
    pub calls: u64,
    /// When its first and its last call came, in milliseconds.
    pub first_ms: i64,
    pub last_ms: i64,
    /// Who called and from which projects, by name: at most
    /// `GROUP_NAMES` of each. One label is no sign that they are one
    /// piece of work.
    pub agents: Vec<String>,
    pub projects: Vec<String>,
}

/// The most agents, and projects, a [`Group`] names.
pub const GROUP_NAMES: usize = 8;

/// The groups of a log, the one called last first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Groups {
    pub groups: Vec<Group>,
    /// Whether there are more than were asked for.
    pub more: bool,
}

/// Which calls a page of the log holds: those on one connection or on
/// every one, of one agent or any, that ended one way or any, and whose
/// request holds a text or not.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LogFilter {
    /// The connection's id.
    pub connection: Option<String>,
    /// The agent, as it names itself.
    pub agent: Option<String>,
    /// How the call ended, as [`Entry::result`] says it.
    pub result: Option<String>,
    /// Text the request holds: the statement, or the tables
    /// `describe_schema` was asked for. English letters match in either
    /// case.
    pub search: Option<String>,
    /// The label its call was given, exactly.
    pub investigation: Option<String>,
    /// The one call with this reference.
    pub reference: Option<Reference>,
}

impl LogFilter {
    /// The filter of every call on `connection`, or on every connection.
    pub fn on(connection: Option<String>) -> Self {
        Self {
            connection,
            ..Self::default()
        }
    }

    /// The conditions a call passes, and the values they are bound to, in
    /// order. One for each part asked: a part that may be nothing, bound
    /// as a value, would plan the statement without its index. With a
    /// connection, the agent and the result are written so that no index
    /// of theirs is taken (a `+` before the column): one connection's
    /// calls are read through its own, not every connection's that ended
    /// one way.
    fn conditions(&self) -> (Vec<&'static str>, Vec<String>) {
        let mut conditions = Vec::new();
        let mut values = Vec::new();
        let one = self.connection.is_some();
        if let Some(connection) = &self.connection {
            conditions.push("connection_id = ?");
            values.push(connection.clone());
        }
        if let Some(agent) = &self.agent {
            conditions.push(if one { "+agent = ?" } else { "agent = ?" });
            values.push(agent.clone());
        }
        if let Some(result) = &self.result {
            conditions.push(if one { "+result = ?" } else { "result = ?" });
            values.push(result.clone());
        }
        if let Some(search) = self.search.as_deref().filter(|search| !search.is_empty()) {
            // The text as it is: `%`, `_` and the escape match themselves.
            let escaped = search
                .replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_");
            let pattern = format!("%{escaped}%");
            conditions.push("(sql LIKE ? ESCAPE '\\' OR request LIKE ? ESCAPE '\\')");
            values.push(pattern.clone());
            values.push(pattern);
        }
        if let Some(investigation) = &self.investigation {
            conditions.push("investigation = ?");
            values.push(investigation.clone());
        }
        if let Some(reference) = &self.reference {
            conditions.push("reference = ?");
            values.push(reference.as_str().to_owned());
        }
        (conditions, values)
    }

    /// `WHERE` and the conditions, or nothing for every call.
    fn clause(conditions: &[&str]) -> String {
        match conditions.is_empty() {
            true => String::new(),
            false => format!(" WHERE {}", conditions.join(" AND ")),
        }
    }
}

/// The log, open. A clone writes to the same file.
#[derive(Debug, Clone)]
pub struct Log {
    connection: Arc<Mutex<Connection>>,
    queue: Arc<Mutex<Queue>>,
    /// Whether its file has [`TRACKING`]'s columns: a file only read is
    /// not changed for them, and a file they could not be added to keeps
    /// every other call as before.
    tracks: bool,
}

/// An entry to write, and what a published run's values in it are kept by.
#[derive(Debug)]
struct ToWrite {
    entry: Entry,
    permit: Option<Permit>,
    /// Whether the values were left out by a write of it, which may have
    /// failed since: `entry` has them no more, whatever `permit` says now.
    withheld: bool,
}

/// An entry the log has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Placed {
    /// Its place ([`Logged::id`]).
    pub id: i64,
    /// Whether its values were left out, the owner having taken back the
    /// consent they were to be kept by.
    pub withheld: bool,
}

/// The entries waiting to be written, each with who waits for its place.
#[derive(Debug, Default)]
struct Queue {
    entries: Vec<(ToWrite, oneshot::Sender<Result<Placed, LogError>>)>,
    /// Whether a task of the blocking pool is writing them.
    writing: bool,
}

/// The task that writes what waits in the queue, until nothing does.
struct Writer {
    connection: Arc<Mutex<Connection>>,
    queue: Arc<Mutex<Queue>>,
    /// Whether it left an empty queue to the next entry's task.
    finished: bool,
}

impl Writer {
    fn write(mut self) {
        let connection = self
            .connection
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        loop {
            let waiting = {
                let mut queue = self.queue.lock().unwrap_or_else(PoisonError::into_inner);
                if queue.entries.is_empty() {
                    queue.writing = false;
                    self.finished = true;
                    return;
                }
                std::mem::take(&mut queue.entries)
            };
            let (mut entries, written): (Vec<_>, Vec<_>) = waiting.into_iter().unzip();
            let places = insert_all(&connection, &mut entries);
            for (place, written) in places.into_iter().zip(written) {
                // Whoever waited may have stopped waiting.
                let _ = written.send(place);
            }
        }
    }
}

impl Drop for Writer {
    /// A task that ended half way, or never ran, leaves the queue to the
    /// next entry's: those that waited are told it failed.
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        let mut queue = self.queue.lock().unwrap_or_else(PoisonError::into_inner);
        queue.writing = false;
        queue.entries.clear();
    }
}

/// Writes `entries` in one transaction, and says the place of each. Where
/// that fails, each is written alone, and says what came of it.
fn insert_all(connection: &Connection, entries: &mut [ToWrite]) -> Vec<Result<Placed, LogError>> {
    if entries.len() > 1
        && let Ok(places) = insert_together(connection, entries, || ())
    {
        return places.into_iter().map(Ok).collect();
    }
    entries
        .iter_mut()
        .map(|entry| {
            let places = insert_together(connection, std::slice::from_mut(entry), || ())?;
            Ok(places[0])
        })
        .collect()
}

/// Writes `entries` in one transaction. A published run's values are written
/// only by a permit that stands, and that is held until they are committed:
/// a change of the consent comes before the look at it, or after the commit.
///
/// The permits are held once the file is locked against readers too, so that
/// a change waits for the disk and never for another's lock on the file.
/// `committing` is called before the commit.
fn insert_together(
    connection: &Connection,
    entries: &mut [ToWrite],
    committing: impl FnOnce(),
) -> Result<Vec<Placed>, rusqlite::Error> {
    // Before the transaction, to be let go after it, however it ends.
    let mut held = Vec::new();
    let lock = match entries.iter().any(|one| one.permit.is_some()) {
        true => TransactionBehavior::Exclusive,
        false => TransactionBehavior::Immediate,
    };
    let transaction = Transaction::new_unchecked(connection, lock)?;
    let mut places = Vec::with_capacity(entries.len());
    for one in entries {
        let ToWrite {
            entry,
            permit,
            withheld,
        } = one;
        let holds = permit.as_ref().map(Permit::hold);
        *withheld |= matches!(holds, Some(None));
        if *withheld {
            entry.tracking.replay = Some(tracked::withheld(Withheld::NotAllowed));
            entry.tracking.seal = None;
        }
        held.extend(holds.flatten());
        let id = insert(&transaction, entry)?;
        places.push(Placed {
            id,
            withheld: *withheld,
        });
    }
    committing();
    transaction.commit()?;
    Ok(places)
}

/// Writes `entry`, and says its place. A tracked call's columns are named
/// only for one: any other is written alike to a file that has them and to
/// one that does not, and a tracked call the file cannot keep whole is an
/// error, never a call without its reference.
fn insert(connection: &Connection, entry: &Entry) -> Result<i64, rusqlite::Error> {
    let Tracking {
        reference,
        investigation,
        replay,
        seal,
    } = &entry.tracking;
    let mut values: Vec<&dyn rusqlite::ToSql> = vec![
        &entry.at_ms,
        &entry.session,
        &entry.agent,
        &entry.project,
        &entry.transport,
        &entry.connection_id,
        &entry.connection,
        &entry.tool,
        &entry.sql,
        &entry.params,
        &entry.request,
        &entry.result,
        &entry.code,
        &entry.message,
        &entry.ran_as,
        &entry.rows,
        &entry.matched,
        &entry.columns,
        &entry.bytes,
        &entry.masked,
        &entry.took_ms,
    ];
    let tracked = match entry.tracking.is_empty() {
        true => String::new(),
        false => {
            let columns: [&dyn rusqlite::ToSql; TRACKING.len()] =
                [reference, investigation, replay, seal];
            values.extend(columns);
            format!(", {}", TRACKING.join(", "))
        }
    };
    let places = vec!["?"; values.len()].join(", ");
    connection.execute(
        &format!("INSERT INTO calls ({COLUMNS}{tracked}) VALUES ({places})"),
        values.as_slice(),
    )?;
    Ok(connection.last_insert_rowid())
}

/// Which of [`TRACKING`]'s columns the file has.
fn tracking_columns(connection: &Connection) -> Result<Vec<String>, rusqlite::Error> {
    let mut statement = connection.prepare("SELECT name FROM pragma_table_info('calls')")?;
    let names = statement
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(names
        .into_iter()
        .filter(|name| TRACKING.contains(&name.as_str()))
        .collect())
}

/// Whether the file has every one of them.
fn tracks(connection: &Connection) -> Result<bool, rusqlite::Error> {
    Ok(tracking_columns(connection)?.len() == TRACKING.len())
}

/// Gives the file [`TRACKING`]'s columns where it has them not, all in one
/// transaction. What it has is read again once the write lock is held: of
/// two Tabletists that start together, the second finds them there.
fn add_tracking(connection: &mut Connection) -> Result<(), rusqlite::Error> {
    if tracks(connection)? {
        return Ok(());
    }
    let adding = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let there = tracking_columns(&adding)?;
    for column in TRACKING {
        if !there.iter().any(|name| name == column) {
            adding.execute_batch(&format!("ALTER TABLE calls ADD COLUMN {column} TEXT"))?;
        }
    }
    adding.execute_batch(TRACKING_INDEXES)?;
    adding.commit()
}

/// Why a file was not opened as a log.
enum Unread {
    /// It is no log this version reads: not a database, a damaged one, or
    /// one of another schema. It is kept aside.
    NotALog(String),
    /// It could not be told what the file is: it is locked, or cannot be
    /// reached. It is left where it is. A log that is only busy must not
    /// be taken for a broken one.
    Failed(LogError),
}

impl From<rusqlite::Error> for Unread {
    fn from(error: rusqlite::Error) -> Self {
        let no_database = matches!(
            &error,
            rusqlite::Error::SqliteFailure(failure, _)
                if matches!(failure.code, ErrorCode::NotADatabase | ErrorCode::DatabaseCorrupt)
        );
        match no_database {
            true => Self::NotALog(error.to_string()),
            false => Self::Failed(error.into()),
        }
    }
}

impl From<LogError> for Unread {
    fn from(error: LogError) -> Self {
        Self::Failed(error)
    }
}

/// A log that was opened, and the name a file that could not be read was
/// kept under, for whoever tells the person.
#[derive(Debug)]
pub struct Opened {
    pub log: Log,
    pub kept_aside: Option<PathBuf>,
}

impl Log {
    /// Opens the log at `path`, making it when it is not there, private to
    /// the user. A file that is not a log this version reads is kept
    /// aside as `<name>.bad` and a new one is made: a log that cannot be
    /// read must not keep the server from starting. A file that could not
    /// be looked into (it is locked, or the disk failed) is an error, and
    /// stays where it is.
    ///
    /// It blocks on the disk. A caller on a runtime uses `spawn_blocking`.
    pub fn open(path: &Path) -> Result<Opened, LogError> {
        match Self::open_as_it_is(path) {
            Ok(log) => Ok(Opened {
                log,
                kept_aside: None,
            }),
            Err(Unread::Failed(error)) => Err(error),
            Err(Unread::NotALog(problem)) => {
                let aside = keep_aside(path)
                    .map_err(|error| LogError(format!("{problem}, and {error}")))?;
                match Self::open_as_it_is(path) {
                    Ok(log) => Ok(Opened {
                        log,
                        kept_aside: Some(aside),
                    }),
                    Err(Unread::Failed(error)) => Err(error),
                    Err(Unread::NotALog(problem)) => Err(LogError(problem)),
                }
            }
        }
    }

    /// Opens the log at `path` to write to it, making it when it is not
    /// there, private to the user, as [`Log::open`] does. A file that is
    /// not a log this version reads is an error, and is left where it is:
    /// only the agent server, which knows whether another Tabletist's has
    /// it open, sets a log aside.
    ///
    /// It blocks on the disk. A caller on a runtime uses `spawn_blocking`.
    pub fn open_to_write(path: &Path) -> Result<Self, LogError> {
        Self::open_as_it_is(path).map_err(|unread| match unread {
            Unread::Failed(error) => error,
            Unread::NotALog(problem) => LogError(problem),
        })
    }

    /// Opens the log at `path`, which is there already, for processes that
    /// write it at once: the standalone command line's, of which several
    /// may start together. Nothing is made, moved or protected here: the
    /// caller made the file, or found it as it must be, and a link at the
    /// path is refused. In WAL, waiting `SHARED_LOCK_WAIT` for another
    /// writer; the schema is made under `BEGIN IMMEDIATE`, its version read
    /// again inside, so two first runs do not both make it. A file that is
    /// not a log this version reads is an error, and is left as it is.
    ///
    /// It blocks on the disk. A caller on a runtime uses `spawn_blocking`.
    pub fn open_shared(path: &Path) -> Result<Self, LogError> {
        let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_NOFOLLOW;
        let mut connection = Connection::open_with_flags(path, flags)?;
        connection.busy_timeout(SHARED_LOCK_WAIT)?;
        // Taking a lock up from a shared one, as turning WAL on does, is
        // refused at once rather than waited for (two such waits would
        // wait for each other): on a cold start of many processes the
        // whole setup is tried again, until the same bound.
        let deadline = std::time::Instant::now() + SHARED_LOCK_WAIT;
        let mut tries: u64 = 0;
        loop {
            match Self::lay_out(&mut connection) {
                Err(Laid::Busy(_)) if std::time::Instant::now() < deadline => {
                    tries += 1;
                    // 5 to 35 ms, varied by the process and the try so
                    // that the waiting do not wake together.
                    let spread = (u64::from(std::process::id()) ^ tries.wrapping_mul(7919)) % 31;
                    std::thread::sleep(Duration::from_millis(5 + spread));
                }
                Err(Laid::Busy(error) | Laid::Other(error)) => return Err(error),
                Ok(()) => break,
            }
        }
        Ok(Self {
            connection: Arc::new(Mutex::new(connection)),
            queue: Arc::default(),
            // The standalone command line's: it tracks no call, and
            // nothing else opens the file.
            tracks: false,
        })
    }

    /// Puts a shared log's file in WAL mode and makes its tables, where
    /// no process has yet; checks them where one has.
    fn lay_out(connection: &mut Connection) -> Result<(), Laid> {
        // What the file is, before anything about it changes: a file that
        // is not a log this version reads is left as it was, in its own
        // journal mode. Its version and its tables are read in one
        // transaction, one snapshot: another process makes both in one
        // transaction too, so no read can see one made and not the other.
        // Busy stays busy, to be tried again; read again inside the write
        // transaction below, for two first runs.
        {
            let looked = connection.transaction_with_behavior(TransactionBehavior::Deferred)?;
            Self::shared_as_it_is(&looked)?;
            looked.rollback()?;
        }
        let mode: String = connection.query_row("PRAGMA journal_mode", [], |row| row.get(0))?;
        if !mode.eq_ignore_ascii_case("wal") {
            // Decides the layout only while there is no table; a no-op after.
            connection.execute_batch("PRAGMA auto_vacuum = INCREMENTAL")?;
            let mode: String =
                connection.query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))?;
            if !mode.eq_ignore_ascii_case("wal") {
                return Err(Laid::Other(LogError(format!(
                    "the log could not be put in WAL mode ({mode})"
                ))));
            }
        }
        let made = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let version: i64 = made.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        let tables: i64 =
            made.query_row("SELECT count(*) FROM sqlite_master", [], |row| row.get(0))?;
        match (version, tables) {
            (0, 0) => made.execute_batch(&format!("{SCHEMA} PRAGMA user_version = {VERSION};"))?,
            (VERSION, _) => {
                made.prepare("SELECT id, at_ms, tool, result FROM calls LIMIT 1")?;
            }
            (other, _) => {
                return Err(Laid::Other(LogError(format!(
                    "the log is of version {other}, and this Tabletist reads version {VERSION}"
                ))));
            }
        }
        made.commit()?;
        Ok(())
    }

    /// Whether `connection`'s file is a shared log this version reads, or
    /// one not yet made (no version, no table), changing nothing. A lock
    /// that is held is [`Laid::Busy`]; anything else that fails, or a file
    /// that is not such a log, is [`Laid::Other`].
    fn shared_as_it_is(connection: &Connection) -> Result<(), Laid> {
        let version: i64 = connection.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        let tables: i64 =
            connection.query_row("SELECT count(*) FROM sqlite_master", [], |row| row.get(0))?;
        match (version, tables) {
            (0, 0) => Ok(()),
            (VERSION, _) => {
                connection.prepare("SELECT id, at_ms, tool, result FROM calls LIMIT 1")?;
                Ok(())
            }
            (0, _) => Err(Laid::Other(LogError(
                "the file is a database, and not a log".into(),
            ))),
            (other, _) => Err(Laid::Other(LogError(format!(
                "the log is of version {other}, and this Tabletist reads version {VERSION}"
            )))),
        }
    }

    /// A log in memory, gone with the process: for a standalone call whose
    /// profile does not require its audit, when the audit file cannot be
    /// opened.
    pub fn in_memory() -> Result<Self, LogError> {
        let connection = Connection::open_in_memory()?;
        connection.execute_batch(&format!(
            "BEGIN; {SCHEMA} PRAGMA user_version = {VERSION}; COMMIT;"
        ))?;
        Ok(Self {
            connection: Arc::new(Mutex::new(connection)),
            queue: Arc::default(),
            tracks: false,
        })
    }

    fn open_as_it_is(path: &Path) -> Result<Self, Unread> {
        make_private(path)?;
        let mut connection = Connection::open(path)?;
        connection.busy_timeout(LOCK_WAIT)?;
        let version: i64 = connection.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        let tables: i64 =
            connection.query_row("SELECT count(*) FROM sqlite_master", [], |row| row.get(0))?;
        match (version, tables) {
            (0, 0) => {
                // Before the first table: it decides how the file is laid
                // out, and without it what retention deletes is never
                // given back to the disk.
                connection.execute_batch("PRAGMA auto_vacuum = INCREMENTAL")?;
                connection.execute_batch(&format!(
                    "BEGIN; {SCHEMA} PRAGMA user_version = {VERSION}; COMMIT;"
                ))?;
            }
            (VERSION, _) => {
                // Reads the table's definition, so a file with the version
                // and without the table is found out here.
                connection
                    .prepare("SELECT id, at_ms, tool, result FROM calls LIMIT 1")
                    .map_err(|error| Unread::NotALog(error.to_string()))?;
            }
            (other, _) => {
                return Err(Unread::NotALog(format!(
                    "the log is of version {other}, and this Tabletist reads version {VERSION}"
                )));
            }
        }
        // A file they cannot be added to is a log all the same: its calls
        // are written as before, and none is given a reference.
        let tracks = match add_tracking(&mut connection) {
            Ok(()) => true,
            Err(error) => {
                log::warn!("the log of calls cannot keep references: {error}");
                false
            }
        };
        Ok(Self {
            connection: Arc::new(Mutex::new(connection)),
            queue: Arc::default(),
            tracks,
        })
    }

    /// Whether the file keeps references and labels: one that could not be
    /// given their columns, and the standalone audit, do not.
    pub fn tracks(&self) -> bool {
        self.tracks
    }

    /// Writes `entry`, and says its place in the log ([`Logged::id`]).
    ///
    /// Entries that come while another is being written wait for it, and
    /// are then written together, in one transaction: a disk that takes
    /// long over each one takes it once for all that came at once, as the
    /// calls of a session that was stopped do.
    pub async fn record(&self, entry: Entry) -> Result<i64, LogError> {
        Ok(self.record_by(entry, None).await?.id)
    }

    /// [`Log::record`] of an entry whose [`Tracking`] holds a published
    /// run's values, kept by `permit`: where that has ended by the time they
    /// would be written, the call is written without them. It is so also
    /// where nobody waits for this any more: the entry is written all the
    /// same.
    pub async fn record_by(
        &self,
        entry: Entry,
        permit: Option<Permit>,
    ) -> Result<Placed, LogError> {
        let (written, recorded) = oneshot::channel();
        let start = {
            let mut queue = self.queue.lock().unwrap_or_else(PoisonError::into_inner);
            let entry = ToWrite {
                entry,
                permit,
                withheld: false,
            };
            queue.entries.push((entry, written));
            !std::mem::replace(&mut queue.writing, true)
        };
        if start {
            let writer = Writer {
                connection: self.connection.clone(),
                queue: self.queue.clone(),
                finished: false,
            };
            tokio::task::spawn_blocking(move || writer.write());
        }
        recorded
            .await
            .map_err(|_| LogError("the log's task did not end".to_owned()))?
    }

    /// Which of `calls` the log still holds, each named by its place and
    /// the time it arrived (`Entry::at_ms`), with the agent that made it.
    /// The query history keeps a call's place and reads its agent here, as
    /// the log keeps what an agent sent and nothing else does. The time is
    /// asked too: a place is not a call's for good, since SQLite gives the
    /// next call the place after the highest, and once every call is
    /// forgotten (or the file is made again) a place comes back.
    pub async fn holds(&self, calls: Vec<(i64, i64)>) -> Result<Vec<(i64, String)>, LogError> {
        self.blocking(move |connection| {
            let mut statement =
                connection.prepare("SELECT agent FROM calls WHERE id = ?1 AND at_ms = ?2")?;
            let mut held = Vec::new();
            for (id, at_ms) in calls {
                let agent: Option<String> = statement
                    .query_row([id, at_ms], |row| row.get(0))
                    .optional()?;
                if let Some(agent) = agent {
                    held.push((id, agent));
                }
            }
            Ok(held)
        })
        .await
    }

    /// The last `limit` entries, the newest first.
    pub async fn latest(&self, limit: u32) -> Result<Vec<Entry>, LogError> {
        let page = self.page(LogFilter::default(), None, limit).await?;
        Ok(page.calls.into_iter().map(|logged| logged.entry).collect())
    }

    /// The log at `path`, to read it as it is: nothing is made and nothing
    /// is set aside, so that reading it while the server is off changes
    /// nothing. `None` where there is no log yet. A write that a crash left
    /// half done is rolled back as the file is read, which SQLite does on
    /// any open, and which a connection that may not write cannot do: it
    /// is opened to write, and never writes.
    pub fn open_to_read(path: &Path) -> Result<Option<Self>, LogError> {
        if !path.exists() {
            return Ok(None);
        }
        let connection = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        connection.busy_timeout(LOCK_WAIT)?;
        let version: i64 = connection.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        let tables: i64 =
            connection.query_row("SELECT count(*) FROM sqlite_master", [], |row| row.get(0))?;
        match (version, tables) {
            // Made, and not written yet.
            (0, 0) => Ok(None),
            (VERSION, _) => {
                let tracks = tracks(&connection)?;
                Ok(Some(Self {
                    connection: Arc::new(Mutex::new(connection)),
                    queue: Arc::default(),
                    tracks,
                }))
            }
            (other, _) => Err(LogError(format!(
                "the log is of version {other}, and this Tabletist reads version {VERSION}"
            ))),
        }
    }

    /// A page of the log, the newest first: `limit` calls that pass
    /// `filter`, from before the one `before` names. A first page says the
    /// agents of the filter's connection too.
    pub async fn page(
        &self,
        filter: LogFilter,
        before: Option<i64>,
        limit: u32,
    ) -> Result<Page, LogError> {
        let tracks = self.tracks;
        self.blocking(move |db| {
            let before = before.unwrap_or(i64::MAX);
            // A file without the columns holds no tracked call.
            if !tracks && (filter.investigation.is_some() || filter.reference.is_some()) {
                return Ok(Page {
                    agents: match before == i64::MAX {
                        true => agents_of(db, filter.connection.as_deref())?,
                        false => Vec::new(),
                    },
                    ..Page::default()
                });
            }
            // One more than asked: whether there are more.
            let asked = i64::from(limit) + 1;
            let logged = |row: &Row<'_>| {
                Ok(Logged {
                    id: row.get(0)?,
                    entry: Entry {
                        tracking: Tracking {
                            reference: row.get(1 + ENTRY_COLUMNS)?,
                            investigation: row.get(2 + ENTRY_COLUMNS)?,
                            ..Tracking::default()
                        },
                        ..entry_at(row, 1)?
                    },
                })
            };
            let (conditions, values) = filter.conditions();
            let mut calls = {
                let mut bound: Vec<&dyn rusqlite::ToSql> = values
                    .iter()
                    .map(|value| value as &dyn rusqlite::ToSql)
                    .collect();
                bound.extend([&before as &dyn rusqlite::ToSql, &asked]);
                db.prepare(&page_of(&conditions, tracks))?
                    .query_map(bound.as_slice(), logged)?
                    .collect::<Result<Vec<Logged>, rusqlite::Error>>()?
            };
            let total: i64 = db.query_row(
                &count_of(&conditions),
                rusqlite::params_from_iter(&values),
                |row| row.get(0),
            )?;
            let agents = match before == i64::MAX {
                true => agents_of(db, filter.connection.as_deref())?,
                false => Vec::new(),
            };
            let elsewhere = match (&filter.reference, &filter.connection) {
                (Some(reference), Some(connection)) => db.query_row(
                    "SELECT EXISTS (SELECT 1 FROM calls WHERE reference = ?1 \
                     AND connection_id IS NOT ?2)",
                    [reference.as_str(), connection],
                    |row| row.get(0),
                )?,
                _ => false,
            };
            let more = calls.len() > limit as usize;
            calls.truncate(limit as usize);
            Ok(Page {
                calls,
                total: u64::try_from(total).unwrap_or_default(),
                more,
                agents,
                elsewhere,
            })
        })
        .await
    }

    /// The call with `reference`, with what a replay of it needs, or none:
    /// never made, or forgotten since.
    pub async fn by_reference(&self, reference: &Reference) -> Result<Option<Logged>, LogError> {
        if !self.tracks {
            return Ok(None);
        }
        let reference = reference.clone();
        self.blocking(move |db| {
            let found = db
                .query_row(BY_REFERENCE, [reference.as_str()], |row| {
                    let at = 1 + ENTRY_COLUMNS;
                    Ok(Logged {
                        id: row.get(0)?,
                        entry: Entry {
                            tracking: Tracking {
                                reference: row.get(at)?,
                                investigation: row.get(at + 1)?,
                                replay: row.get(at + 2)?,
                                seal: row.get(at + 3)?,
                            },
                            ..entry_at(row, 1)?
                        },
                    })
                })
                .optional()?;
            Ok(found)
        })
        .await
    }

    /// The investigations on `connection`, or on every one, the one called
    /// last first, `limit` at most.
    pub async fn investigations(
        &self,
        connection: Option<String>,
        limit: u32,
    ) -> Result<Groups, LogError> {
        if !self.tracks {
            return Ok(Groups::default());
        }
        self.blocking(move |db| Ok(groups_in(db, connection.as_deref(), limit, || ())?))
            .await
    }

    /// Deletes every entry of a call that arrived before `at_ms`, gives
    /// the room back to the disk, and says how many there were.
    pub async fn forget_before(&self, at_ms: i64) -> Result<usize, LogError> {
        self.blocking(move |connection| {
            let gone = connection.execute("DELETE FROM calls WHERE at_ms < ?1", [at_ms])?;
            // It answers a row for each page it frees: read them all.
            let mut vacuum = connection.prepare("PRAGMA incremental_vacuum")?;
            let mut pages = vacuum.query([])?;
            while pages.next()?.is_some() {}
            Ok(gone)
        })
        .await
    }

    async fn blocking<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Connection) -> Result<T, LogError> + Send + 'static,
    ) -> Result<T, LogError> {
        let connection = self.connection.clone();
        tokio::task::spawn_blocking(move || {
            let connection = connection.lock().unwrap_or_else(PoisonError::into_inner);
            work(&connection)
        })
        .await
        .map_err(|error| LogError(format!("the log's task did not end: {error}")))?
    }
}

/// The columns of an entry, in [`entry_at`]'s order.
const COLUMNS: &str = "at_ms, session, agent, project, transport, connection_id, connection, \
    tool, sql, params, request, result, code, message, ran_as, rows, matched, columns, bytes, \
    masked, took_ms";

/// How many [`COLUMNS`] names.
const ENTRY_COLUMNS: usize = 21;

/// One call by its reference: its place, [`COLUMNS`] and [`TRACKING`].
const BY_REFERENCE: &str = "SELECT id, at_ms, session, agent, project, transport, connection_id, \
    connection, tool, sql, params, request, result, code, message, ran_as, rows, matched, \
    columns, bytes, masked, took_ms, reference, investigation, replay, seal \
    FROM calls WHERE reference = ?1";

/// The groups of [`Log::investigations`], all as the file was at one
/// moment: another process, which forgets old calls, may delete one
/// between the list and what is read of each group. `listed` is called
/// there.
fn groups_in(
    db: &Connection,
    connection: Option<&str>,
    limit: u32,
    listed: impl FnOnce(),
) -> Result<Groups, rusqlite::Error> {
    // Deferred: it only reads, from the first read on as the file was
    // then. With the app's rollback journal a writer waits for its end,
    // within its own `LOCK_WAIT`, as it does for any one read; in WAL
    // none does. Nothing is written, so it is dropped and not committed.
    let db = db.unchecked_transaction()?;
    let on = match connection {
        Some(_) => "connection_id = ?1",
        None => "?1 IS NULL AND connection_id IS NOT NULL",
    };
    let found = db
        .prepare(&format!(
            "SELECT connection_id, investigation, count(*), min(at_ms), max(at_ms), \
             max(id) AS last FROM calls WHERE {on} AND investigation IS NOT NULL \
             GROUP BY connection_id, investigation ORDER BY last DESC LIMIT ?2"
        ))?
        .query_map(params![connection, i64::from(limit) + 1], |row| {
            let calls: i64 = row.get(2)?;
            let group = Group {
                connection_id: row.get(0)?,
                connection: None,
                investigation: row.get(1)?,
                calls: u64::try_from(calls).unwrap_or_default(),
                first_ms: row.get(3)?,
                last_ms: row.get(4)?,
                agents: Vec::new(),
                projects: Vec::new(),
            };
            Ok((group, row.get::<_, i64>(5)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    listed();
    let more = found.len() > limit as usize;
    let mut groups = Vec::new();
    for (mut group, last) in found.into_iter().take(limit as usize) {
        group.connection = db.query_row(
            "SELECT connection FROM calls WHERE id = ?1",
            [last],
            |row| row.get(0),
        )?;
        group.agents = named_in(&db, "agent", &group)?;
        group.projects = named_in(&db, "project", &group)?;
        groups.push(group);
    }
    Ok(Groups { groups, more })
}

/// The values of `column` (`agent` or `project`) among a group's calls, by
/// name.
fn named_in(
    db: &Connection,
    column: &'static str,
    group: &Group,
) -> Result<Vec<String>, rusqlite::Error> {
    db.prepare(&format!(
        "SELECT DISTINCT {column} FROM calls WHERE connection_id = ?1 AND investigation = ?2 \
         AND {column} IS NOT NULL ORDER BY {column} LIMIT {GROUP_NAMES}"
    ))?
    .query_map([&group.connection_id, &group.investigation], |row| {
        row.get(0)
    })?
    .collect()
}

/// A page of the calls that pass `conditions`, from before a call: their
/// values are bound first, then the call's place and the page's length.
/// After [`COLUMNS`], a call's reference and label, null where the file
/// does not have them (`tracks`).
fn page_of(conditions: &[&str], tracks: bool) -> String {
    let tracking = match tracks {
        true => "reference, investigation",
        false => "NULL, NULL",
    };
    let mut all = conditions.to_vec();
    all.push("id < ?");
    format!(
        "SELECT id, {COLUMNS}, {tracking} FROM calls{} ORDER BY id DESC LIMIT ?",
        LogFilter::clause(&all)
    )
}

/// How many calls pass `conditions`.
fn count_of(conditions: &[&str]) -> String {
    format!(
        "SELECT count(*) FROM calls{}",
        LogFilter::clause(conditions)
    )
}

/// The agents that called on `connection`, or on any, by name.
fn agents_of(db: &Connection, connection: Option<&str>) -> Result<Vec<String>, rusqlite::Error> {
    let (sql, values): (&str, Vec<&str>) = match connection {
        Some(connection) => (
            "SELECT DISTINCT agent FROM calls WHERE connection_id = ? ORDER BY agent",
            vec![connection],
        ),
        None => (
            "SELECT DISTINCT agent FROM calls ORDER BY agent",
            Vec::new(),
        ),
    };
    db.prepare(sql)?
        .query_map(rusqlite::params_from_iter(values), |row| row.get(0))?
        .collect()
}

/// The entry in `row`, from its column `at` on, in [`COLUMNS`]'s order.
fn entry_at(row: &Row<'_>, at: usize) -> Result<Entry, rusqlite::Error> {
    Ok(Entry {
        at_ms: row.get(at)?,
        session: row.get(at + 1)?,
        agent: row.get(at + 2)?,
        project: row.get(at + 3)?,
        transport: row.get(at + 4)?,
        connection_id: row.get(at + 5)?,
        connection: row.get(at + 6)?,
        tool: row.get(at + 7)?,
        sql: row.get(at + 8)?,
        params: row.get(at + 9)?,
        request: row.get(at + 10)?,
        result: row.get(at + 11)?,
        code: row.get(at + 12)?,
        message: row.get(at + 13)?,
        ran_as: row.get(at + 14)?,
        rows: row.get(at + 15)?,
        matched: row.get(at + 16)?,
        columns: row.get(at + 17)?,
        bytes: row.get(at + 18)?,
        masked: row.get(at + 19)?,
        took_ms: row.get(at + 20)?,
        tracking: Tracking::default(),
    })
}

/// Makes the file when it is not there, and makes it its owner's alone
/// whether it was there or not: SQLite would make it with the permissions
/// any new file gets, and a file that was there has whatever it was given.
fn make_private(path: &Path) -> Result<(), LogError> {
    let failed = |what: &str, error: std::io::Error| {
        LogError(format!("could not {what} {}: {error}", path.display()))
    };
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    match options.open(path) {
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(failed("create", error)),
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
            .map_err(|error| failed("protect", error))?;
    }
    Ok(())
}

/// Renames a log that cannot be read to `<name>.bad`, or to `<name>.bad.1`
/// and so on where earlier ones exist, so that a second failure never
/// replaces the first copy. Gives the name it was kept under.
fn keep_aside(path: &Path) -> Result<PathBuf, LogError> {
    let name = |suffix: String| {
        let mut name = path.as_os_str().to_owned();
        name.push(suffix);
        PathBuf::from(name)
    };
    let aside = (0..1_000)
        .map(|n| match n {
            0 => name(".bad".into()),
            n => name(format!(".bad.{n}")),
        })
        // This also sees a link that leads nowhere, which a rename would
        // replace.
        .find(|candidate| candidate.symlink_metadata().is_err())
        .ok_or_else(|| LogError(format!("every .bad name of {} is taken", path.display())))?;
    std::fs::rename(path, &aside).map_err(|error| {
        LogError(format!(
            "could not keep {} aside as {}: {error}",
            path.display(),
            aside.display()
        ))
    })?;
    Ok(aside)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(at_ms: i64, tool: &str) -> Entry {
        Entry {
            at_ms,
            session: "s1".into(),
            agent: "Claude Code".into(),
            transport: "stdio".into(),
            tool: tool.into(),
            result: "ok".into(),
            ..Entry::default()
        }
    }

    /// `dir` by its real path, for a test of `open_shared`, which refuses
    /// a link anywhere in its path: macOS's temporary folder is under
    /// /var, a link to /private/var, and TMPDIR may be a link anywhere.
    /// Only the test's own folder is resolved; the opener still refuses
    /// links. On Windows the path is kept as the temporary folder gives
    /// it: canonicalizing would make it a verbatim `\\?\` path.
    fn real(dir: &Path) -> PathBuf {
        if cfg!(windows) {
            dir.to_path_buf()
        } else {
            dir.canonicalize().unwrap()
        }
    }

    fn open(path: &Path) -> Log {
        let opened = Log::open(path).unwrap();
        assert_eq!(opened.kept_aside, None);
        opened.log
    }

    /// Calls another process forgets while the investigations are read are
    /// in what is read, whole: with the app's journal, where the delete is
    /// held off, and in WAL, where it is done beside the read.
    #[tokio::test]
    async fn investigations_are_read_as_the_file_was_at_one_moment() {
        for wal in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("agents.db");
            let log = open(&path);
            for at in [1, 2] {
                log.record(Entry {
                    connection_id: Some("shop".into()),
                    connection: Some("Bookshop · dev".into()),
                    project: Some("bookshop".into()),
                    tracking: Tracking {
                        investigation: Some("price-check".into()),
                        ..Tracking::default()
                    },
                    ..entry(at, "run_query")
                })
                .await
                .unwrap();
            }
            let other = Connection::open(&path).unwrap();
            other.busy_timeout(Duration::ZERO).unwrap();
            if wal {
                let mode: String = other
                    .query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))
                    .unwrap();
                assert_eq!(mode, "wal");
            }
            let forget = |other: &Connection| other.execute("DELETE FROM calls", []);
            let (read, other) = log
                .blocking(move |db| {
                    let read = groups_in(db, None, 10, || {
                        assert_eq!(forget(&other).is_ok(), wal);
                    })?;
                    Ok((read, other))
                })
                .await
                .unwrap();
            let [group] = &read.groups[..] else {
                panic!("{read:?}");
            };
            assert_eq!(group.calls, 2);
            assert_eq!(group.connection.as_deref(), Some("Bookshop · dev"));
            assert_eq!(group.agents, ["Claude Code"]);
            assert_eq!(group.projects, ["bookshop"]);
            // The read is over: nothing holds the delete off, and the next
            // read finds them gone.
            forget(&other).unwrap();
            let after = log.investigations(None, 10).await.unwrap();
            assert_eq!(after, Groups::default());
        }
    }

    #[tokio::test]
    async fn the_log_is_read_a_page_at_a_time_for_a_connection_or_for_all() {
        let dir = tempfile::tempdir().unwrap();
        let log = open(&dir.path().join("agents.sqlite3"));
        for n in 0..5 {
            let mut call = entry(n, "run_query");
            call.connection_id = Some(if n % 2 == 0 { "shop" } else { "ledger" }.into());
            log.record(call).await.unwrap();
        }
        let at = |page: &Page| {
            page.calls
                .iter()
                .map(|logged| logged.entry.at_ms)
                .collect::<Vec<_>>()
        };
        let all = LogFilter::default;
        let first = log.page(all(), None, 2).await.unwrap();
        assert_eq!((at(&first), first.total, first.more), (vec![4, 3], 5, true));
        let next = log.page(all(), Some(first.calls[1].id), 2).await.unwrap();
        assert_eq!((at(&next), next.more), (vec![2, 1], true));
        let shop = log
            .page(LogFilter::on(Some("shop".into())), None, 10)
            .await
            .unwrap();
        assert_eq!(
            (at(&shop), shop.total, shop.more),
            (vec![4, 2, 0], 3, false)
        );
    }

    #[tokio::test]
    async fn a_page_holds_the_calls_of_an_agent_a_result_and_a_search() {
        let dir = tempfile::tempdir().unwrap();
        let log = open(&dir.path().join("agents.sqlite3"));
        let calls = [
            ("Claude Code", "ok", Some("SELECT * FROM books"), None),
            (
                "Cursor",
                "refused",
                Some("select name from customers"),
                None,
            ),
            ("Cursor", "ok", None, Some("books, authors")),
            ("Cursor", "ok", Some("SELECT '100%' AS sure"), None),
            ("Claude Code", "error", Some("SELECT x_y FROM orders"), None),
        ];
        for (n, (agent, result, sql, request)) in calls.into_iter().enumerate() {
            let mut call = entry(n as i64, "run_query");
            call.agent = agent.into();
            call.result = result.into();
            call.sql = sql.map(str::to_owned);
            call.request = request.map(str::to_owned);
            call.connection_id = Some(if n == 4 { "ledger" } else { "shop" }.into());
            log.record(call).await.unwrap();
        }
        let at = |filter: LogFilter| {
            let log = log.clone();
            async move {
                let page = log.page(filter, None, 10).await.unwrap();
                let at: Vec<i64> = page.calls.iter().map(|logged| logged.entry.at_ms).collect();
                (at, page.total)
            }
        };
        let search = |text: &str| LogFilter {
            search: Some(text.into()),
            ..LogFilter::default()
        };
        // An agent, a result, and both, with the connection.
        let cursor = LogFilter {
            agent: Some("Cursor".into()),
            ..LogFilter::default()
        };
        assert_eq!(at(cursor.clone()).await, (vec![3, 2, 1], 3));
        let refused = LogFilter {
            result: Some("refused".into()),
            ..cursor.clone()
        };
        assert_eq!(at(refused).await, (vec![1], 1));
        let ledger = LogFilter {
            connection: Some("ledger".into()),
            ..cursor
        };
        assert_eq!(at(ledger).await, (vec![], 0));
        // The search reads the statement and the tables asked for, in any
        // case of English letters; `%` and `_` are themselves.
        assert_eq!(at(search("from")).await, (vec![4, 1, 0], 3));
        assert_eq!(at(search("authors")).await, (vec![2], 1));
        assert_eq!(at(search("100%")).await, (vec![3], 1));
        assert_eq!(at(search("x_y")).await, (vec![4], 1));
        assert_eq!(at(search("x%y")).await, (vec![], 0));
        assert_eq!(at(search("")).await, (vec![4, 3, 2, 1, 0], 5));
        // The agents of the connection, whatever else is asked; a later
        // page says none.
        let page = log
            .page(
                LogFilter {
                    connection: Some("shop".into()),
                    result: Some("error".into()),
                    ..LogFilter::default()
                },
                None,
                10,
            )
            .await
            .unwrap();
        assert_eq!(page.agents, ["Claude Code", "Cursor"]);
        assert_eq!(page.total, 0);
        let page = log.page(LogFilter::default(), None, 1).await.unwrap();
        let later = log
            .page(LogFilter::default(), Some(page.calls[0].id), 1)
            .await
            .unwrap();
        assert!(later.agents.is_empty());
    }

    #[tokio::test]
    async fn a_log_a_crash_left_mid_write_is_read_as_it_was_before() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("agents.sqlite3");
        let log = open(&path);
        // In one transaction: one at a time, they took a minute on Windows.
        let entries = (0..2_000).map(|n| entry(n, "run_query")).collect();
        for recorded in record_at_once(&log, entries).await {
            recorded.unwrap();
        }
        drop(log);
        // A writer half way through, which spills to the file: the file
        // and its journal as a crash leaves them, copied while it holds
        // them.
        let writer = Connection::open(&path).unwrap();
        writer
            .execute_batch("PRAGMA cache_size = 1; BEGIN; UPDATE calls SET tool = 'x';")
            .unwrap();
        let crashed = dir.path().join("crashed.sqlite3");
        std::fs::copy(&path, &crashed).unwrap();
        let journal = |path: &Path| {
            let mut name = path.as_os_str().to_owned();
            name.push("-journal");
            PathBuf::from(name)
        };
        std::fs::copy(journal(&path), journal(&crashed)).unwrap();
        drop(writer);
        let log = Log::open_to_read(&crashed).unwrap().unwrap();
        let page = log.page(LogFilter::default(), None, 1).await.unwrap();
        assert_eq!(page.total, 2_000);
        assert_eq!(page.calls[0].entry.tool, "run_query");
    }

    #[test]
    fn one_connections_page_and_count_are_read_through_its_index() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("agents.sqlite3");
        drop(open(&path));
        let db = Connection::open(&path).unwrap();
        let plan = |sql: &str, values: &[&dyn rusqlite::ToSql]| {
            let mut statement = db.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
            let rows = statement
                .query_map(values, |row| row.get::<_, String>(3))
                .unwrap();
            rows.map(Result::unwrap).collect::<Vec<_>>().join("; ")
        };
        let (one, _) = LogFilter::on(Some("shop".into())).conditions();
        let page = plan(&page_of(&one, true), params!["shop", i64::MAX, 201]);
        assert!(page.contains("calls_connection"), "{page}");
        let count = plan(&count_of(&one), params!["shop"]);
        assert!(count.contains("calls_connection"), "{count}");
        // With an agent, a result or a search too, alone or together:
        // still the connection's index, for the page and for the count.
        let parts = |agent: bool, result: bool, search: bool| LogFilter {
            connection: Some("shop".into()),
            agent: agent.then(|| "Cursor".into()),
            result: result.then(|| "ok".into()),
            search: search.then(|| "books".into()),
            ..LogFilter::default()
        };
        for (agent, result, search) in [
            (true, false, false),
            (false, true, false),
            (false, false, true),
            (true, true, false),
            (true, true, true),
        ] {
            let (conditions, values) = parts(agent, result, search).conditions();
            let mut bound: Vec<&dyn rusqlite::ToSql> = values
                .iter()
                .map(|value| value as &dyn rusqlite::ToSql)
                .collect();
            let count = plan(&count_of(&conditions), &bound);
            assert!(count.contains("calls_connection"), "{count}");
            bound.extend([&i64::MAX as &dyn rusqlite::ToSql, &201]);
            let page = plan(&page_of(&conditions, true), &bound);
            assert!(page.contains("calls_connection"), "{page}");
        }
        // Without a connection, a result's own index.
        let (conditions, values) = LogFilter {
            result: Some("ok".into()),
            ..LogFilter::default()
        }
        .conditions();
        let bound: Vec<&dyn rusqlite::ToSql> = values
            .iter()
            .map(|value| value as &dyn rusqlite::ToSql)
            .collect();
        let count = plan(&count_of(&conditions), &bound);
        assert!(count.contains("calls_result"), "{count}");
    }

    #[tokio::test]
    async fn a_log_opened_to_read_is_left_as_it_is() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("agents.sqlite3");
        // None yet, and none made.
        assert!(Log::open_to_read(&path).unwrap().is_none());
        assert!(!path.exists());
        open(&path)
            .record(entry(7, "describe_schema"))
            .await
            .unwrap();
        let log = Log::open_to_read(&path).unwrap().unwrap();
        assert_eq!(
            log.page(LogFilter::default(), None, 10)
                .await
                .unwrap()
                .total,
            1
        );
        // A file that is not a log is said so, and left where it is.
        let other = dir.path().join("other.sqlite3");
        let made = Connection::open(&other).unwrap();
        made.execute_batch("PRAGMA user_version = 9; CREATE TABLE t (x)")
            .unwrap();
        drop(made);
        assert!(Log::open_to_read(&other).is_err());
        assert!(other.exists());
        assert!(!dir.path().join("other.sqlite3.bad").exists());
    }

    #[tokio::test]
    async fn an_entry_is_read_back_as_it_was_written() {
        let dir = tempfile::tempdir().unwrap();
        let log = open(&dir.path().join("agents.sqlite3"));
        let whole = Entry {
            at_ms: 1_791_000_000_000,
            session: "5f0c".into(),
            agent: "Claude Code".into(),
            project: Some("tabletist-repo".into()),
            transport: "stdio".into(),
            connection_id: Some("b7e1".into()),
            connection: Some("Bookshop · dev".into()),
            tool: "run_query".into(),
            sql: Some("SELECT id FROM book_covers WHERE publisher_id = ?".into()),
            params: Some("[9100000000000000004]".into()),
            request: None,
            result: "ok".into(),
            code: None,
            message: None,
            ran_as: Some("read-only transaction".into()),
            rows: Some(3),
            matched: Some(3),
            columns: Some(1),
            bytes: Some(96),
            masked: Some(r#"["email"]"#.into()),
            took_ms: Some(4),
            tracking: Tracking::default(),
        };
        log.record(whole.clone()).await.unwrap();
        log.record(entry(1_791_000_000_500, "list_connections"))
            .await
            .unwrap();
        let read = log.latest(10).await.unwrap();
        assert_eq!(read.len(), 2);
        assert_eq!(read[0].tool, "list_connections", "the newest first");
        assert_eq!(read[1], whole);
        assert_eq!(log.latest(1).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_call_is_told_its_place_and_the_log_says_which_it_still_holds() {
        let dir = tempfile::tempdir().unwrap();
        let log = open(&dir.path().join("agents.sqlite3"));
        let old = log.record(entry(1_000, "run_query")).await.unwrap();
        let new = log.record(entry(9_000, "run_query")).await.unwrap();
        assert!(new > old);
        let page = log.page(LogFilter::default(), None, 10).await.unwrap();
        assert_eq!(page.calls[0].id, new, "the place is the one a page reads");
        // Each with its agent, which the log alone keeps.
        let agent = || "Claude Code".to_owned();
        assert_eq!(
            log.holds(vec![(old, 1_000), (new, 9_000), (new + 7, 9_000)])
                .await
                .unwrap(),
            [(old, agent()), (new, agent())]
        );
        // A place with another call's time is not that call.
        assert!(log.holds(vec![(old, 9_000)]).await.unwrap().is_empty());
        log.forget_before(5_000).await.unwrap();
        assert_eq!(
            log.holds(vec![(old, 1_000), (new, 9_000)]).await.unwrap(),
            [(new, agent())]
        );
    }

    /// Holds the log's connection, as a write that takes long does, until
    /// the sender is dropped.
    fn hold(log: &Log) -> std::sync::mpsc::Sender<()> {
        let (release, released) = std::sync::mpsc::channel::<()>();
        let (held, holding) = std::sync::mpsc::channel();
        let connection = log.connection.clone();
        std::thread::spawn(move || {
            let _connection = connection.lock().unwrap();
            held.send(()).unwrap();
            let _ = released.recv();
        });
        holding.recv().unwrap();
        release
    }

    /// Records `entries` while the connection is held, so that each waits
    /// for the one before, and gives what came of each.
    async fn record_at_once(log: &Log, entries: Vec<Entry>) -> Vec<Result<i64, LogError>> {
        let release = hold(log);
        let count = entries.len();
        let records: Vec<_> = entries
            .into_iter()
            .map(|entry| {
                let log = log.clone();
                tokio::spawn(async move { log.record(entry).await })
            })
            .collect();
        while log.queue.lock().unwrap().entries.len() < count {
            tokio::task::yield_now().await;
        }
        drop(release);
        let mut recorded = Vec::new();
        for record in records {
            recorded.push(record.await.unwrap());
        }
        recorded
    }

    /// How many times the file was written to: SQLite counts each
    /// transaction in the file's header.
    fn changes(path: &Path) -> u32 {
        let header = std::fs::read(path).unwrap();
        u32::from_be_bytes(header[24..28].try_into().unwrap())
    }

    #[tokio::test]
    async fn calls_that_come_at_once_are_written_in_one_transaction() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("agents.sqlite3");
        let log = open(&path);
        let before = changes(&path);
        let entries = (0..16).map(|at| entry(at, "run_query")).collect();
        let places: Vec<i64> = record_at_once(&log, entries)
            .await
            .into_iter()
            .map(Result::unwrap)
            .collect();
        assert_eq!(changes(&path), before + 1);
        // Each is told its own place, in the order they came.
        let mut sorted = places.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted, places);
        let written = log.latest(100).await.unwrap();
        assert_eq!(written.len(), 16);
        assert!(log.queue.lock().unwrap().entries.is_empty());
        // The next is written by a task of its own.
        log.record(entry(16, "run_query")).await.unwrap();
        assert_eq!(changes(&path), before + 2);
    }

    #[tokio::test]
    async fn an_entry_that_cannot_be_written_leaves_those_that_came_with_it() {
        let dir = tempfile::tempdir().unwrap();
        let log = open(&dir.path().join("agents.sqlite3"));
        log.connection
            .lock()
            .unwrap()
            .execute_batch(
                "CREATE TRIGGER refused BEFORE INSERT ON calls WHEN NEW.tool = 'refused' \
                 BEGIN SELECT RAISE(ABORT, 'refused'); END;",
            )
            .unwrap();
        let entries = vec![
            entry(1, "run_query"),
            entry(2, "refused"),
            entry(3, "describe_table"),
        ];
        let recorded = record_at_once(&log, entries).await;
        assert!(recorded[0].is_ok());
        assert!(recorded[1].is_err());
        assert!(recorded[2].is_ok());
        let tools: Vec<String> = log
            .latest(10)
            .await
            .unwrap()
            .into_iter()
            .map(|entry| entry.tool)
            .collect();
        assert_eq!(tools, ["describe_table", "run_query"]);
    }

    #[tokio::test]
    async fn a_place_that_comes_back_is_not_the_call_that_had_it() {
        let dir = tempfile::tempdir().unwrap();
        let log = open(&dir.path().join("agents.sqlite3"));
        let old = log.record(entry(1_000, "run_query")).await.unwrap();
        // Every call forgotten, the next one is given the same place.
        log.forget_before(5_000).await.unwrap();
        let next = log.record(entry(9_000, "run_query")).await.unwrap();
        assert_eq!(next, old, "SQLite gives the place again");
        assert!(log.holds(vec![(old, 1_000)]).await.unwrap().is_empty());
        assert_eq!(log.holds(vec![(next, 9_000)]).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn the_log_is_there_again_when_it_is_opened_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("agents.sqlite3");
        open(&path).record(entry(1, "run_query")).await.unwrap();
        let again = open(&path);
        again.record(entry(2, "run_query")).await.unwrap();
        assert_eq!(again.latest(10).await.unwrap().len(), 2);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn the_file_is_the_users_alone() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("agents.sqlite3");
        open(&path).record(entry(1, "run_query")).await.unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_file_that_was_there_becomes_the_users_alone() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("agents.sqlite3");
        std::fs::write(&path, "").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        open(&path).record(entry(1, "run_query")).await.unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[tokio::test]
    async fn a_log_that_is_only_locked_is_left_where_it_is() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("agents.sqlite3");
        open(&path).record(entry(1, "run_query")).await.unwrap();
        let other = rusqlite::Connection::open(&path).unwrap();
        other.execute_batch("BEGIN EXCLUSIVE").unwrap();
        let locked = Log::open(&path);
        assert!(locked.is_err(), "{locked:?}");
        assert!(!dir.path().join("agents.sqlite3.bad").exists());
        other.execute_batch("ROLLBACK").unwrap();
        // And it is the log it was.
        assert_eq!(open(&path).latest(10).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn entries_older_than_the_day_asked_are_forgotten() {
        let dir = tempfile::tempdir().unwrap();
        let log = open(&dir.path().join("agents.sqlite3"));
        for at_ms in [100, 200, 300] {
            log.record(entry(at_ms, "run_query")).await.unwrap();
        }
        assert_eq!(log.forget_before(300).await.unwrap(), 2);
        let left = log.latest(10).await.unwrap();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].at_ms, 300, "an entry of that very moment stays");
        assert_eq!(log.forget_before(300).await.unwrap(), 0);
    }

    #[tokio::test]
    async fn what_is_forgotten_gives_its_room_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("agents.sqlite3");
        let log = open(&path);
        let mut long = entry(1, "run_query");
        long.sql = Some("x".repeat(50_000));
        for _ in 0..20 {
            log.record(long.clone()).await.unwrap();
        }
        let full = std::fs::metadata(&path).unwrap().len();
        assert_eq!(log.forget_before(2).await.unwrap(), 20);
        let emptied = std::fs::metadata(&path).unwrap().len();
        assert!(emptied < full / 4, "{emptied} of {full}");
    }

    #[tokio::test]
    async fn a_file_that_is_no_log_is_kept_aside_and_a_new_one_made() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("agents.sqlite3");
        std::fs::write(&path, "this is not a database, and is longer than a header").unwrap();
        let opened = Log::open(&path).unwrap();
        let aside = dir.path().join("agents.sqlite3.bad");
        assert_eq!(opened.kept_aside.as_deref(), Some(aside.as_path()));
        assert!(
            std::fs::read_to_string(&aside)
                .unwrap()
                .starts_with("this is not")
        );
        opened.log.record(entry(1, "run_query")).await.unwrap();
        drop(opened);

        // A second one does not replace the first.
        std::fs::write(&path, "nor is this one, whatever it is that wrote it").unwrap();
        let opened = Log::open(&path).unwrap();
        assert_eq!(
            opened.kept_aside,
            Some(dir.path().join("agents.sqlite3.bad.1"))
        );
        assert!(
            std::fs::read_to_string(&aside)
                .unwrap()
                .starts_with("this is not")
        );
    }

    #[tokio::test]
    async fn a_log_of_a_later_version_is_kept_aside_and_not_written_to() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("agents.sqlite3");
        open(&path).record(entry(1, "run_query")).await.unwrap();
        rusqlite::Connection::open(&path)
            .unwrap()
            .execute_batch("PRAGMA user_version = 2")
            .unwrap();
        let opened = Log::open(&path).unwrap();
        assert!(opened.kept_aside.is_some());
        assert_eq!(opened.log.latest(10).await.unwrap(), []);
    }

    #[tokio::test]
    async fn a_database_of_something_else_is_kept_aside() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("agents.sqlite3");
        rusqlite::Connection::open(&path)
            .unwrap()
            .execute_batch("CREATE TABLE notes (body TEXT)")
            .unwrap();
        assert!(Log::open(&path).unwrap().kept_aside.is_some());
    }

    #[tokio::test]
    async fn open_to_write_makes_a_log_and_never_sets_one_aside() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("agents.sqlite3");
        let log = Log::open_to_write(&path).unwrap();
        log.record(entry(1, "ask")).await.unwrap();
        drop(log);
        let log = Log::open_to_write(&path).unwrap();
        assert_eq!(log.latest(10).await.unwrap(), [entry(1, "ask")]);
        drop(log);

        // A later version's log is an error, and stays as it is.
        rusqlite::Connection::open(&path)
            .unwrap()
            .execute_batch("PRAGMA user_version = 2")
            .unwrap();
        assert!(Log::open_to_write(&path).is_err());
        let version: i64 = rusqlite::Connection::open(&path)
            .unwrap()
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, 2);

        // So is a file that is no database.
        let other = dir.path().join("other.sqlite3");
        std::fs::write(
            &other,
            "this is not a database, and is longer than a header",
        )
        .unwrap();
        assert!(Log::open_to_write(&other).is_err());
        assert!(
            std::fs::read_to_string(&other)
                .unwrap()
                .starts_with("this is not")
        );
        let names: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|found| found.unwrap().file_name())
            .collect();
        assert!(
            names
                .iter()
                .all(|name| !name.to_string_lossy().contains(".bad")),
            "{names:?}"
        );
    }

    /// A shared log that this version does not read is refused before its
    /// layout changes: its journal mode, its version and its tables are as
    /// they were, not turned to WAL on the way to the refusal.
    #[test]
    fn a_shared_file_that_is_not_this_versions_log_is_left_as_it_was() {
        let held = tempfile::tempdir().unwrap();
        let dir = real(held.path());
        let later = dir.join("later.sqlite3");
        Connection::open(&later)
            .unwrap()
            .execute_batch(&format!("{SCHEMA} PRAGMA user_version = 2;"))
            .unwrap();
        let other = dir.join("other.sqlite3");
        Connection::open(&other)
            .unwrap()
            .execute_batch("CREATE TABLE notes (body TEXT)")
            .unwrap();
        for (file, said) in [(&later, "version 2"), (&other, "not a log")] {
            let refused = Log::open_shared(file).map(drop).unwrap_err();
            assert!(refused.to_string().contains(said), "{refused}");
            let connection = Connection::open(file).unwrap();
            let mode: String = connection
                .query_row("PRAGMA journal_mode", [], |row| row.get(0))
                .unwrap();
            assert_eq!(mode, "delete", "{}", file.display());
            assert!(!file.with_extension("sqlite3-wal").exists());
        }
        let version: i64 = Connection::open(&later)
            .unwrap()
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, 2);
    }

    /// Sixteen processes' first calls at once, on the files the standalone
    /// opener lays out empty: every one opens the log, and it is made once.
    #[test]
    fn a_shared_log_opened_cold_by_many_at_once_opens_for_each() {
        for round in 0..20 {
            let held = tempfile::tempdir().unwrap();
            let dir = real(held.path());
            let file = dir.join("audit.sqlite3");
            for name in ["audit.sqlite3", "audit.sqlite3-wal", "audit.sqlite3-shm"] {
                std::fs::write(dir.join(name), "").unwrap();
            }
            let start = std::sync::Barrier::new(16);
            let opened: Vec<Result<(), String>> = std::thread::scope(|scope| {
                let handles: Vec<_> = (0..16)
                    .map(|_| {
                        scope.spawn(|| {
                            start.wait();
                            Log::open_shared(&file).map(drop).map_err(|e| e.to_string())
                        })
                    })
                    .collect();
                handles.into_iter().map(|h| h.join().unwrap()).collect()
            });
            for result in &opened {
                assert!(result.is_ok(), "round {round}: {opened:?}");
            }
            let connection = Connection::open(&file).unwrap();
            let mode: String = connection
                .query_row("PRAGMA journal_mode", [], |row| row.get(0))
                .unwrap();
            assert_eq!(mode, "wal");
            let vacuum: i64 = connection
                .query_row("PRAGMA auto_vacuum", [], |row| row.get(0))
                .unwrap();
            assert_eq!(vacuum, 2, "incremental");
        }
    }

    /// A tracked call on `connection`, under `label`.
    fn tracked(at_ms: i64, connection: &str, label: &str) -> (Reference, Entry) {
        let reference = Reference::new();
        let entry = Entry {
            connection_id: Some(connection.into()),
            connection: Some(format!("{connection} by name")),
            tracking: Tracking {
                reference: Some(reference.as_str().to_owned()),
                investigation: Some(label.to_owned()),
                replay: Some(r#"{"v":1}"#.into()),
                seal: Some("5ea1".into()),
            },
            ..entry(at_ms, "run_query")
        };
        (reference, entry)
    }

    /// Every tracked row's `replay` and `seal`, by its time.
    fn kept(path: &Path) -> Vec<(i64, String, Option<String>)> {
        let db = Connection::open(path).unwrap();
        let mut rows = db
            .prepare("SELECT at_ms, replay, seal FROM calls ORDER BY at_ms")
            .unwrap();
        rows.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    /// Has the file keep every `replay` a row is given, and refuse to change
    /// one: what `given` reads is all that was ever written.
    fn watch(path: &Path) {
        Connection::open(path)
            .unwrap()
            .execute_batch(
                "CREATE TABLE given (replay TEXT);
                 CREATE TRIGGER note AFTER INSERT ON calls
                   BEGIN INSERT INTO given VALUES (NEW.replay); END;
                 CREATE TRIGGER fixed BEFORE UPDATE ON calls
                   BEGIN SELECT RAISE(ABORT, 'changed'); END;",
            )
            .unwrap();
    }

    fn given(path: &Path) -> Vec<String> {
        let db = Connection::open(path).unwrap();
        let mut rows = db
            .prepare("SELECT replay FROM given ORDER BY rowid")
            .unwrap();
        rows.query_map([], |row| row.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    /// Asks `future` once, and says whether it is done.
    fn done(future: std::pin::Pin<&mut impl Future<Output = ()>>) -> bool {
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        future.poll(&mut context).is_ready()
    }

    const KEPT: &str = r#"{"v":1}"#;
    const WITHHELD: &str = r#"{"v":1,"withheld":"not_allowed"}"#;

    /// Consent taken back while an entry waits for the file leaves its values
    /// out, whether or not it is given again and whether or not anybody still
    /// waits for the entry. What stands beside it stays.
    #[tokio::test]
    async fn consent_taken_back_while_an_entry_waits_leaves_its_values_out() {
        for (again, gone) in [(false, false), (true, false), (false, true), (true, true)] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("agents.sqlite3");
            let log = open(&path);
            watch(&path);
            let consent = crate::tracked::Consent::new(true);
            let before = tracked(1, "shop", "a").1;
            let placed = log.record_by(before, consent.permit().await).await.unwrap();
            assert!(!placed.withheld);

            // A reader, which a write may begin beside and not commit beside.
            let reader = Connection::open(&path).unwrap();
            reader
                .execute_batch("BEGIN; SELECT count(*) FROM calls;")
                .unwrap();
            let (reference, waiting) = tracked(2, "shop", "a");
            let mut recording = Box::pin(log.record_by(waiting, consent.permit().await));
            let early = tokio::time::timeout(Duration::from_millis(50), &mut recording).await;
            assert!(early.is_err(), "written beside a reader");
            // Neither waits for the file.
            consent.set(false).await;
            consent.set(again).await;
            let recording = (!gone).then_some(recording);
            reader.execute_batch("COMMIT").unwrap();
            if let Some(recording) = recording {
                let placed = recording.await.unwrap();
                assert!(placed.withheld);
            }
            // Written after it, a query's values are not the consent's.
            log.record(tracked(3, "shop", "a").1).await.unwrap();

            let sealed = |at| (at, KEPT.to_owned(), Some("5ea1".to_owned()));
            assert_eq!(
                kept(&path),
                [sealed(1), (2, WITHHELD.to_owned(), None), sealed(3)],
                "{again} {gone}"
            );
            // Nor were they there for a moment.
            assert_eq!(given(&path), [KEPT, WITHHELD, KEPT]);
            // It is found all the same.
            let found = log.by_reference(&reference).await.unwrap().unwrap();
            assert_eq!(found.entry.result, "ok");
        }
    }

    /// A change that comes while values are committed waits for the commit,
    /// and is done after it: they were kept while it was allowed. The next
    /// entry of the same consent is not.
    #[tokio::test]
    async fn consent_is_not_taken_back_during_a_commit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("agents.sqlite3");
        let log = open(&path);
        let consent = crate::tracked::Consent::new(true);
        let permit = consent.permit().await;
        let write = |at| ToWrite {
            entry: tracked(at, "shop", "a").1,
            permit: permit.clone(),
            withheld: false,
        };
        let mut taking = Box::pin(consent.set(false));
        let places = insert_together(&log.connection.lock().unwrap(), &mut [write(1)], || {
            assert!(!done(taking.as_mut()), "changed before the commit");
        })
        .unwrap();
        assert!(!places[0].withheld);
        assert!(done(taking.as_mut()), "it waits for the commit alone");
        let places = insert_all(&log.connection.lock().unwrap(), &mut [write(2)]);
        assert!(places[0].as_ref().unwrap().withheld);
        assert_eq!(
            kept(&path),
            [
                (1, KEPT.to_owned(), Some("5ea1".to_owned())),
                (2, WITHHELD.to_owned(), None),
            ]
        );
    }

    /// A change that waits is not overtaken: the writer does not wait for it
    /// and keeps nothing.
    #[tokio::test]
    async fn a_change_on_its_way_keeps_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("agents.sqlite3");
        let log = open(&path);
        watch(&path);
        let consent = crate::tracked::Consent::new(true);
        let permit = consent.permit().await.unwrap();
        let another = permit.hold().unwrap();
        let mut taking = Box::pin(consent.set(false));
        assert!(!done(taking.as_mut()));
        let entry = tracked(1, "shop", "a").1;
        let written = log.record_by(entry, Some(permit.clone())).await.unwrap();
        assert!(written.withheld);
        assert_eq!(given(&path), [WITHHELD]);
        drop(another);
        assert!(done(taking.as_mut()));
    }

    /// Each entry is held to its own consent, written with the others or, an
    /// entry among them being refused, alone. A write that fails lets go of
    /// what it held.
    #[tokio::test]
    async fn each_entry_is_held_to_its_own_consent_together_and_alone() {
        for refused in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("agents.sqlite3");
            let log = open(&path);
            watch(&path);
            log.connection
                .lock()
                .unwrap()
                .execute_batch(
                    "CREATE TRIGGER refused BEFORE INSERT ON calls WHEN NEW.tool = 'refused' \
                     BEGIN SELECT RAISE(ABORT, 'refused'); END;",
                )
                .unwrap();
            let (stands, ended) = (
                crate::tracked::Consent::new(true),
                crate::tracked::Consent::new(true),
            );
            let permits = [
                stands.permit().await,
                ended.permit().await,
                None,
                stands.permit().await,
            ];
            ended.set(false).await;
            ended.set(true).await;
            let mut entries: Vec<ToWrite> = permits
                .into_iter()
                .zip(1..)
                .map(|(permit, at)| ToWrite {
                    entry: tracked(at, "shop", "a").1,
                    permit,
                    withheld: false,
                })
                .collect();
            if refused {
                entries[3].entry.tool = "refused".into();
            }
            let before = changes(&path);
            let places = insert_all(&log.connection.lock().unwrap(), &mut entries);
            let withheld: Vec<Option<bool>> = places
                .iter()
                .map(|place| place.as_ref().ok().map(|place| place.withheld))
                .collect();
            let last = (!refused).then_some(false);
            assert_eq!(withheld, [Some(false), Some(true), Some(false), last]);
            assert_eq!(changes(&path) - before, if refused { 3 } else { 1 });
            let mut expected = vec![KEPT, WITHHELD, KEPT];
            expected.extend((!refused).then_some(KEPT));
            assert_eq!(given(&path), expected);
            for consent in [stands, ended] {
                assert!(done(Box::pin(consent.set(false)).as_mut()), "still held");
            }
        }
    }

    /// Values left out of a write that failed are left out for good: written
    /// alone after it, when the consent can be held again, the entry says so.
    /// Those beside it keep theirs.
    #[tokio::test]
    async fn values_left_out_of_a_failed_write_stay_out_and_are_said_to_be() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("agents.sqlite3");
        let log = open(&path);
        watch(&path);
        let (contended, stands) = (
            crate::tracked::Consent::new(true),
            crate::tracked::Consent::new(true),
        );
        let permit = contended.permit().await.unwrap();
        let mut entries: Vec<ToWrite> = [
            stands.permit().await,
            Some(permit.clone()),
            None,
            stands.permit().await,
        ]
        .into_iter()
        .zip(1..)
        .map(|(permit, at)| ToWrite {
            entry: tracked(at, "shop", "a").1,
            permit,
            withheld: false,
        })
        .collect();
        entries[3].entry.tool = "refused".into();

        let connection = log.connection.lock().unwrap();
        connection
            .execute_batch(
                "CREATE TRIGGER refused BEFORE INSERT ON calls WHEN NEW.tool = 'refused' \
                 BEGIN SELECT RAISE(ABORT, 'refused'); END;",
            )
            .unwrap();

        // The same word given again waits, and the write finds it waiting.
        let another = permit.hold().unwrap();
        let mut again = Box::pin(contended.set(true));
        assert!(!done(again.as_mut()));
        assert!(insert_together(&connection, &mut entries, || ()).is_err());
        assert!(kept(&path).is_empty());

        // It changed nothing: the permit stands once it is through.
        drop(another);
        assert!(done(again.as_mut()));
        assert!(permit.hold().is_some());

        // As `insert_all` goes on: each alone.
        let withheld: Vec<Option<bool>> = entries
            .iter_mut()
            .map(|entry| insert_all(&connection, std::slice::from_mut(entry)).remove(0))
            .map(|place| place.ok().map(|place| place.withheld))
            .collect();
        assert_eq!(withheld, [Some(false), Some(true), Some(false), None]);
        let sealed = |at| (at, KEPT.to_owned(), Some("5ea1".to_owned()));
        assert_eq!(
            kept(&path),
            [sealed(1), (2, WITHHELD.to_owned(), None), sealed(3)]
        );
        assert_eq!(given(&path), [KEPT, WITHHELD, KEPT]);
    }

    /// The log's file as a Tabletist without references makes it, with one
    /// call.
    fn older(path: &Path) {
        let made = Connection::open(path).unwrap();
        made.execute_batch(&format!(
            "PRAGMA auto_vacuum = INCREMENTAL; {SCHEMA} PRAGMA user_version = 1;"
        ))
        .unwrap();
        older_insert(&made, 5);
    }

    /// How that Tabletist writes a call: its own words, kept here.
    fn older_insert(db: &Connection, at_ms: i64) {
        db.execute(
            "INSERT INTO calls (at_ms, session, agent, project, transport, connection_id, \
             connection, tool, sql, params, request, result, code, message, ran_as, rows, \
             matched, columns, bytes, masked, took_ms) \
             VALUES (?1, 's0', 'Older', NULL, 'cli', 'shop', 'Shop', 'run_query', 'SELECT 1', \
             NULL, NULL, 'ok', NULL, NULL, NULL, 1, 1, 1, 10, NULL, 2)",
            [at_ms],
        )
        .unwrap();
    }

    fn version(path: &Path) -> i64 {
        Connection::open(path)
            .unwrap()
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap()
    }

    #[tokio::test]
    async fn a_log_of_an_older_version_gains_the_columns_and_keeps_its_calls() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("agents.sqlite3");
        older(&path);
        let log = open(&path);
        assert_eq!(version(&path), 1);
        let kept = log.latest(10).await.unwrap();
        assert_eq!((kept.len(), kept[0].at_ms), (1, 5));
        assert!(kept[0].tracking.is_empty());
        let (reference, call) = tracked(9, "shop", "renewal-check");
        let id = log.record(call.clone()).await.unwrap();
        let found = log.by_reference(&reference).await.unwrap().unwrap();
        assert_eq!(found, Logged { id, entry: call });
        // A page says what the person may see of it, and not the rest.
        let page = log.page(LogFilter::default(), None, 10).await.unwrap();
        let shown = &page.calls[0].entry.tracking;
        assert_eq!(shown.reference.as_deref(), Some(reference.as_str()));
        assert_eq!(shown.investigation.as_deref(), Some("renewal-check"));
        assert_eq!((&shown.replay, &shown.seal), (&None, &None));
        assert_eq!(log.by_reference(&Reference::new()).await.unwrap(), None);
        // Opened again, it is as it was.
        drop(log);
        assert_eq!(open(&path).latest(10).await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn an_older_app_reads_writes_and_prunes_a_migrated_log() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("agents.sqlite3");
        let log = open(&path);
        let (reference, call) = tracked(9, "shop", "renewal-check");
        log.record(call).await.unwrap();
        let older = Connection::open(&path).unwrap();
        assert_eq!(version(&path), 1);
        older
            .prepare("SELECT id, at_ms, tool, result FROM calls LIMIT 1")
            .unwrap();
        older_insert(&older, 20);
        let read: Vec<(i64, String)> = older
            .prepare(
                "SELECT id, at_ms, session, agent, project, transport, connection_id, \
                 connection, tool, sql, params, request, result, code, message, ran_as, rows, \
                 matched, columns, bytes, masked, took_ms FROM calls WHERE id < ? \
                 ORDER BY id DESC LIMIT ?",
            )
            .unwrap()
            .query_map([i64::MAX, 10], |row| Ok((row.get(1)?, row.get(3)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(read, [(20, "Older".into()), (9, "Claude Code".into())]);
        older
            .execute("DELETE FROM calls WHERE at_ms < ?1", [10])
            .unwrap();
        assert_eq!(log.by_reference(&reference).await.unwrap(), None);
        assert_eq!(log.latest(10).await.unwrap().len(), 1);
    }

    #[test]
    fn two_openers_add_the_columns_once() {
        for _ in 0..8 {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("agents.sqlite3");
            older(&path);
            let start = Arc::new(std::sync::Barrier::new(4));
            let opening: Vec<_> = (0..4)
                .map(|_| {
                    let (path, start) = (path.clone(), start.clone());
                    std::thread::spawn(move || {
                        start.wait();
                        open(&path).tracks
                    })
                })
                .collect();
            for opened in opening {
                assert!(opened.join().unwrap());
            }
            let db = Connection::open(&path).unwrap();
            assert_eq!(tracking_columns(&db).unwrap(), TRACKING);
        }
    }

    #[tokio::test]
    async fn a_log_read_without_the_columns_is_not_changed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("agents.sqlite3");
        older(&path);
        let before = std::fs::read(&path).unwrap();
        let log = Log::open_to_read(&path).unwrap().unwrap();
        assert_eq!(log.latest(10).await.unwrap().len(), 1);
        let asks = [
            LogFilter {
                investigation: Some("renewal-check".into()),
                ..LogFilter::default()
            },
            LogFilter {
                reference: Some(Reference::new()),
                ..LogFilter::on(Some("shop".into()))
            },
        ];
        for filter in asks {
            let page = log.page(filter, None, 10).await.unwrap();
            assert_eq!(
                (page.calls.len(), page.total, page.elsewhere),
                (0, 0, false)
            );
            assert_eq!(page.agents, ["Older"]);
        }
        assert_eq!(log.by_reference(&Reference::new()).await.unwrap(), None);
        assert_eq!(
            log.investigations(None, 10).await.unwrap(),
            Groups::default()
        );
        drop(log);
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }

    /// The columns cannot be added: here an index of theirs stands on
    /// another table's name. The file stays the log, keeps every call it
    /// could keep before, and takes none it would have to cut.
    #[tokio::test]
    async fn a_migration_that_fails_leaves_the_log_in_use() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("agents.sqlite3");
        older(&path);
        Connection::open(&path)
            .unwrap()
            .execute_batch("CREATE TABLE calls_reference (x)")
            .unwrap();
        let log = open(&path);
        assert!(!log.tracks);
        // Nothing half added.
        let db = Connection::open(&path).unwrap();
        assert_eq!(tracking_columns(&db).unwrap(), Vec::<String>::new());
        log.record(entry(7, "describe_table")).await.unwrap();
        let (_, call) = tracked(9, "shop", "renewal-check");
        assert!(log.record(call).await.is_err());
        let tools: Vec<String> = log
            .latest(10)
            .await
            .unwrap()
            .into_iter()
            .map(|entry| entry.tool)
            .collect();
        assert_eq!(tools, ["describe_table", "run_query"]);
    }

    #[tokio::test]
    async fn the_shared_log_is_not_migrated() {
        let dir = tempfile::tempdir().unwrap();
        let path = real(dir.path()).join("audit.sqlite3");
        make_private(&path).unwrap();
        let log = Log::open_shared(&path).unwrap();
        log.record(entry(1, "run_query")).await.unwrap();
        let (_, call) = tracked(9, "shop", "renewal-check");
        assert!(log.record(call).await.is_err());
        assert_eq!(log.latest(10).await.unwrap().len(), 1);
        let db = Connection::open(&path).unwrap();
        assert_eq!(tracking_columns(&db).unwrap(), Vec::<String>::new());
    }

    /// Two Tabletists over one file, each with many calls at once.
    #[tokio::test(flavor = "multi_thread")]
    async fn many_writers_each_get_their_own_reference() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("agents.sqlite3");
        let logs = [open(&path), open(&path)];
        let writing: Vec<_> = (0..64)
            .map(|n| {
                let log = logs[n % 2].clone();
                tokio::spawn(async move {
                    let (reference, call) = tracked(n as i64, "shop", "renewal-check");
                    (n as i64, reference, log.record(call).await.unwrap())
                })
            })
            .collect();
        for written in writing {
            let (at_ms, reference, id) = written.await.unwrap();
            let found = logs[0].by_reference(&reference).await.unwrap().unwrap();
            assert_eq!((found.id, found.entry.at_ms), (id, at_ms));
        }
        // One that is there already is not written a second time.
        let (_, call) = tracked(100, "shop", "renewal-check");
        logs[0].record(call.clone()).await.unwrap();
        assert!(logs[1].record(call).await.is_err());
    }

    #[tokio::test]
    async fn retention_takes_the_reference_with_the_call() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("agents.sqlite3");
        let log = open(&path);
        let (old, call) = tracked(100, "shop", "renewal-check");
        log.record(call).await.unwrap();
        let (new, call) = tracked(900, "shop", "renewal-check");
        log.record(call).await.unwrap();
        log.forget_before(500).await.unwrap();
        assert_eq!(log.by_reference(&old).await.unwrap(), None);
        assert!(log.by_reference(&new).await.unwrap().is_some());
        let groups = log.investigations(None, 10).await.unwrap().groups;
        assert_eq!((groups.len(), groups[0].calls), (1, 1));
    }

    #[tokio::test]
    async fn a_label_on_two_connections_is_two_groups() {
        let dir = tempfile::tempdir().unwrap();
        let log = open(&dir.path().join("agents.sqlite3"));
        for (at_ms, connection, label, project, name) in [
            (1, "shop", "renewal-check", Some("web"), "Bookshop"),
            (2, "ledger", "renewal-check", None, "Bookshop"),
            (3, "shop", "renewal-check", Some("api"), "Bookshop, renamed"),
            (4, "shop", "stock", None, "Bookshop, renamed"),
        ] {
            let (_, mut call) = tracked(at_ms, connection, label);
            call.project = project.map(str::to_owned);
            call.connection = Some(name.to_owned());
            log.record(call).await.unwrap();
        }
        // An untracked call, and a label of a call that named no
        // connection, are in no group.
        log.record(entry(5, "run_query")).await.unwrap();
        let (_, mut nowhere) = tracked(6, "x", "renewal-check");
        nowhere.connection_id = None;
        log.record(nowhere).await.unwrap();
        let all = log.investigations(None, 10).await.unwrap();
        let told: Vec<_> = all
            .groups
            .iter()
            .map(|group| {
                (
                    group.connection_id.as_str(),
                    group.investigation.as_str(),
                    group.calls,
                    group.first_ms,
                    group.last_ms,
                )
            })
            .collect();
        assert_eq!(
            told,
            [
                ("shop", "stock", 1, 4, 4),
                ("shop", "renewal-check", 2, 1, 3),
                ("ledger", "renewal-check", 1, 2, 2),
            ]
        );
        assert!(!all.more);
        assert_eq!(
            all.groups[1].connection.as_deref(),
            Some("Bookshop, renamed")
        );
        assert_eq!(all.groups[1].projects, ["api", "web"]);
        assert_eq!(all.groups[1].agents, ["Claude Code"]);
        let one = log.investigations(Some("shop".into()), 1).await.unwrap();
        assert_eq!((one.groups.len(), one.more), (1, true));
        // The label with its connection is one group's calls.
        let page = log
            .page(
                LogFilter {
                    investigation: Some("renewal-check".into()),
                    ..LogFilter::on(Some("shop".into()))
                },
                None,
                10,
            )
            .await
            .unwrap();
        assert_eq!(page.total, 2);
    }

    #[tokio::test]
    async fn a_reference_elsewhere_is_said_and_not_shown() {
        let dir = tempfile::tempdir().unwrap();
        let log = open(&dir.path().join("agents.sqlite3"));
        let (reference, call) = tracked(1, "ledger", "renewal-check");
        log.record(call).await.unwrap();
        let on = |connection: Option<&str>, reference: &Reference| LogFilter {
            reference: Some(reference.clone()),
            ..LogFilter::on(connection.map(str::to_owned))
        };
        let told = async |filter: LogFilter| {
            let page = log.page(filter, None, 10).await.unwrap();
            (page.total, page.calls.len(), page.elsewhere)
        };
        assert_eq!(told(on(Some("shop"), &reference)).await, (0, 0, true));
        assert_eq!(told(on(Some("ledger"), &reference)).await, (1, 1, false));
        assert_eq!(told(on(None, &reference)).await, (1, 1, false));
        assert_eq!(
            told(on(Some("shop"), &Reference::new())).await,
            (0, 0, false)
        );
    }

    #[test]
    fn the_search_uses_the_indexes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("agents.sqlite3");
        drop(open(&path));
        let db = Connection::open(&path).unwrap();
        let plan = |sql: &str, values: &[&dyn rusqlite::ToSql]| {
            let mut statement = db.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
            let rows = statement
                .query_map(values, |row| row.get::<_, String>(3))
                .unwrap();
            rows.map(Result::unwrap).collect::<Vec<_>>().join("; ")
        };
        let found = plan(BY_REFERENCE, params!["call_0"]);
        assert!(found.contains("calls_reference"), "{found}");
        let (conditions, _) = LogFilter {
            investigation: Some("renewal-check".into()),
            ..LogFilter::on(Some("shop".into()))
        }
        .conditions();
        let page = plan(
            &page_of(&conditions, true),
            params!["shop", "renewal-check", i64::MAX, 201],
        );
        assert!(page.contains("calls_investigation"), "{page}");
    }
}
