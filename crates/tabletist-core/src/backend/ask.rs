//! An Ask on a session: the tables it names are described on the tab's
//! own connection, the hidden and masked rules are applied, and the
//! request goes to the provider off the session, which runs its next
//! command meanwhile.

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tabletist_access::{Entry, Log};
use tabletist_db::agent::{Catalog, Hidden, Sources};
use tabletist_db::{Connection, Dialect, Error, ObjectKind, ObjectRef, Structure};
use tokio::sync::oneshot;

use super::assistant::{AssistantEvent, KeyFrom, Source, TestFailed, logged};
use super::{Event, Outbox, RequestId, Running, SessionId, lock};
use crate::assistant::ask::{self, Answer, AskFailed, Asked};
use crate::assistant::context::MAX_TABLES;
use crate::assistant::knowledge::{self, Knowledge};
use crate::assistant::payload::{self, Sent, Server, Table};
use crate::assistant::provider::Failed;
use crate::secrets::Keyring;

/// What an Ask sends and where: all of a [`super::Command::Ask`] but its
/// session and its request. `Debug` is written by hand and prints neither
/// the script, nor the person's words, nor a name of the schema, nor the
/// words of the key's command, nor the connection's name.
#[derive(Clone, PartialEq, Eq)]
pub struct AskJob {
    /// The provider's base URL.
    pub base: String,
    /// Where the key is read from, here: the window never holds it.
    pub from: KeyFrom,
    /// The model's id.
    pub model: String,
    /// The engine's name as the person reads it: "PostgreSQL", "MariaDB".
    pub engine: String,
    /// The server's version, where it is known.
    pub version: Option<String>,
    /// The schema bare names are read in.
    pub home: String,
    /// The tables whose names go with the request.
    pub listed: Vec<ObjectRef>,
    /// The tables the request names: each is described here, on the
    /// session, unless it is hidden. [`MAX_TABLES`] at most are.
    pub tables: Vec<(ObjectRef, ObjectKind)>,
    /// What is hidden from agents and masked for them on this connection:
    /// the assistant is told no more than they are.
    pub sources: Sources,
    /// What the editor holds.
    pub script: String,
    /// The person's words.
    pub text: String,
    /// The readings the person picked before on this connection: they go
    /// with the request.
    pub readings: Vec<crate::assistant::readings::Reading>,
    /// The agents' log every request is written to, where there is one.
    pub log: Option<PathBuf>,
    /// For how many days the log keeps a call: a row written forgets the
    /// older ones, as the agents' server does while it runs.
    pub log_days: u32,
    /// The connection's id and its name, as a log row names it.
    pub connection: (String, String),
    /// What the verified record lets Ask send of the person's words on
    /// this connection: `None` where its Ask switch is off. Checked
    /// against the catalog as the request reads it
    /// ([`crate::assistant::knowledge::said`]).
    pub knowledge: Option<Knowledge>,
    /// Whether the request waits, once its key is read, for the window to
    /// say that what it sends is still what may be sent
    /// ([`AssistantEvent::Sending`]). The window's requests always do.
    pub confirm: bool,
}

impl std::fmt::Debug for AskJob {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let from = match &self.from {
            KeyFrom::Keyring => "keyring",
            KeyFrom::Command(_) => "command",
        };
        f.debug_struct("AskJob")
            .field("base", &self.base)
            .field("from", &from)
            .field("model", &self.model)
            .field("engine", &self.engine)
            .field("version", &self.version)
            .field("listed", &self.listed.len())
            .field("readings", &self.readings.len())
            .field("tables", &self.tables.len())
            .field("script_bytes", &self.script.len())
            .field("text_bytes", &self.text.len())
            .field("log", &self.log.is_some())
            .field("connection", &self.connection.0)
            .field("knowledge", &self.knowledge)
            .field("confirm", &self.confirm)
            .finish_non_exhaustive()
    }
}

/// What a good Ask brought. Its `Debug` prints no text: the answer's and
/// the schema's print theirs by length.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AskAnswered {
    /// The statement, and what the assistant says of it.
    pub answer: Answer,
    /// What went of the schema, and what was left out.
    pub sent: Sent,
    /// How long the provider took to answer: its call alone, without the
    /// catalog's reads and the key's before it.
    pub took: Duration,
}

/// What a request would send, worked out on the session and sent
/// nowhere: "What is sent?". `Debug` prints lengths only.
#[derive(Clone, PartialEq, Eq)]
pub struct Previewed {
    /// What would go of the schema, and what would be left out.
    pub sent: Sent,
    /// The body as the provider would get it ([`ask::payload`]). The key
    /// is a header, never part of it.
    pub payload: String,
}

impl std::fmt::Debug for Previewed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Previewed")
            .field("sent", &self.sent)
            .field("payload", &self.payload.len())
            .finish()
    }
}

/// Why an Ask brought no answer. It never holds the key, the request or
/// the script.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AskFailure {
    /// No key could be read. Nothing was sent.
    Key(TestFailed),
    /// The schema could not be put together: the connection has no SQL,
    /// a table could not be described, or the session is gone. In the
    /// database's words. Nothing was sent.
    Schema(String),
    /// The hidden rules need a look, or could not be read: they fail
    /// closed, as for an agent. In the rules' words, which can name a
    /// table. Nothing was sent.
    Refused(String),
    /// The provider did not answer with a statement.
    Ask(AskFailed),
    /// What the request would send was no longer what may be sent when
    /// it was about to go: the assistant was turned off, the connection's
    /// Ask switch, a description, a publication, the target or what is
    /// hidden changed, or the window no longer waits for it. Nothing was
    /// sent.
    Changed,
    /// A Cancel stopped it. A request already sent is not taken back, and
    /// its answer is dropped.
    Cancelled,
}

impl AskFailure {
    /// What an Ask that ended in `error` on its session answers.
    pub(super) fn of(error: &Error) -> Self {
        match error {
            Error::Cancelled => Self::Cancelled,
            Error::Agent(refusal) => Self::Refused(refusal.to_string()),
            error => Self::Schema(error.to_string()),
        }
    }
}

/// What the log says of a failed Ask. A database's words are left out,
/// which can quote what it holds, and a key command's, as a Test's are.
fn said(failure: &AskFailure) -> String {
    match failure {
        AskFailure::Key(failed) => format!("Key({})", logged(failed)),
        AskFailure::Schema(_) => "Schema (details left out)".into(),
        AskFailure::Refused(_) => "Refused (details left out)".into(),
        AskFailure::Ask(_) | AskFailure::Changed | AskFailure::Cancelled => {
            format!("{failure:?}")
        }
    }
}

/// The requests the provider is being asked, and the keyring their keys
/// are read from. Shared by the worker, which cancels, and every session.
#[derive(Clone)]
pub(super) struct Asks {
    keyring: Keyring,
    /// Dropping a request's sender stops waiting for its answer.
    waiting: Arc<Mutex<Waiting>>,
    /// The requests that wait for the window's word before they are sent.
    confirming: Arc<Mutex<HashMap<RequestId, oneshot::Sender<bool>>>>,
    /// The agents' log, once a request has been written to it, and its
    /// file.
    log: Arc<Mutex<Option<(PathBuf, Log)>>>,
}

type Waiting = HashMap<(SessionId, RequestId), oneshot::Sender<()>>;

impl Asks {
    pub(super) fn new(keyring: Keyring) -> Self {
        Self {
            keyring,
            waiting: Arc::default(),
            confirming: Arc::default(),
            log: Arc::default(),
        }
    }

    /// The log at `file`, opened the first time it is asked for and kept.
    /// A log that cannot be opened is said in the app's own log and
    /// skipped: a request is never held back by it. It blocks on the disk.
    fn log(&self, file: &Path) -> Option<Log> {
        let mut kept = lock(&self.log);
        if let Some((_, log)) = kept.as_ref().filter(|(at, _)| at == file) {
            return Some(log.clone());
        }
        let log = opened(file)?;
        *kept = Some((file.to_path_buf(), log.clone()));
        Some(log)
    }

    /// The user's Cancel of `request`, where the provider is being asked:
    /// its answer is no longer waited for.
    pub(super) fn stop(&self, session: SessionId, request: RequestId) {
        lock(&self.waiting).remove(&(session, request));
        lock(&self.confirming).remove(&request);
    }

    /// `session` closed: none of its requests is waited for any longer,
    /// and one whose key has not come yet asks the provider nothing.
    pub(super) fn close(&self, session: SessionId) {
        lock(&self.waiting).retain(|(own, _), _| *own != session);
    }

    /// Notes that the provider is being asked. What comes back resolves
    /// once a Cancel stops the wait.
    fn start(&self, session: SessionId, request: RequestId) -> oneshot::Receiver<()> {
        let (stop, stopped) = oneshot::channel();
        lock(&self.waiting).insert((session, request), stop);
        stopped
    }

    /// Notes that `request` waits for the window's word: what comes back
    /// resolves with it, or with an error once nobody can give it.
    fn confirming(&self, request: RequestId) -> oneshot::Receiver<bool> {
        let (word, said) = oneshot::channel();
        lock(&self.confirming).insert(request, word);
        said
    }

    /// The window's word on `request`: `go` where what it sends may still
    /// be sent. A word for a request that no longer waits is dropped.
    pub(super) fn confirm(&self, request: RequestId, go: bool) {
        if let Some(word) = lock(&self.confirming).remove(&request) {
            let _ = word.send(go);
        }
    }

    /// The wait for `request` is over. Whether it ended unstopped: its
    /// answer is told only then.
    fn end(&self, session: SessionId, request: RequestId) -> bool {
        lock(&self.confirming).remove(&request);
        lock(&self.waiting).remove(&(session, request)).is_some()
    }
}

/// The SQL dialect's name as the model is told it. A MariaDB server
/// speaks MySQL's dialect to the app, and its own to whoever writes for
/// it: `engine`, the name the person reads, says which of the two it is.
fn told(dialect: Dialect, engine: &str) -> &'static str {
    match dialect {
        Dialect::Postgres => "PostgreSQL",
        Dialect::MySql if engine.to_ascii_lowercase().contains("mariadb") => "MariaDB",
        Dialect::MySql => "MySQL",
        Dialect::Sqlite => "SQLite",
        Dialect::BigQuery => "BigQuery",
        Dialect::DuckDb => "DuckDB",
        Dialect::ClickHouse => "ClickHouse",
    }
}

/// What a request's row in the log is made of: the parts of its job the
/// row names, and no others. Its `Debug` prints no text.
#[derive(Clone)]
struct Row {
    /// The log's file.
    log: PathBuf,
    /// The person's words.
    text: String,
    model: String,
    /// The schema bare names are read in.
    home: String,
    /// The connection's id and its name.
    connection: (String, String),
    /// When the request came, in milliseconds of Unix time.
    at_ms: i64,
    /// For how many days the log keeps a call.
    days: u32,
    started: Instant,
}

impl Row {
    /// The row of `job`, from now on. None where it has no log.
    fn of(job: &AskJob) -> Option<Self> {
        let at_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| {
                i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
            });
        Some(Self {
            log: job.log.clone()?,
            text: job.text.clone(),
            model: job.model.clone(),
            home: job.home.clone(),
            connection: job.connection.clone(),
            at_ms,
            days: job.log_days,
            started: Instant::now(),
        })
    }

    /// The log's row for the request: the person's words and the
    /// statement that came back, never the script or the schema's text.
    /// The facts the log has no column for go in `params`, as JSON. A
    /// failure is named by a code of its kind, never in the words of the
    /// database or the provider.
    fn entry(&self, session: SessionId, result: &Result<AskAnswered, AskFailure>) -> Entry {
        let (answered, outcome, message) = match result {
            // The assistant asked instead of writing: its own outcome.
            Ok(answered) if answered.answer.question.is_some() => {
                (Some(answered), "question", None)
            }
            Ok(answered) => (Some(answered), "ok", None),
            Err(AskFailure::Cancelled) => (None, "cancelled", None),
            Err(AskFailure::Refused(_)) => (
                None,
                "refused",
                Some("the hidden rules refused it".to_owned()),
            ),
            Err(_) => (None, "error", None),
        };
        let mut params = serde_json::json!({ "model": self.model });
        if let Some(answered) = answered {
            let tables = answered.sent.tables.iter();
            params["tables"] = serde_json::json!(
                tables
                    .map(|object| payload::named(&self.home, object))
                    .collect::<Vec<_>>()
            );
            params["names"] = serde_json::json!(answered.sent.names);
            // How many of the person's words went: never the words.
            if !answered.sent.knowledge.is_empty() {
                params["knowledge"] = serde_json::json!(answered.sent.knowledge.len());
            }
            if answered.answer.question.is_some() {
                params["question"] = serde_json::json!(true);
            }
            params["tokens"] = serde_json::json!({
                "in": answered.answer.used.tokens_in,
                "out": answered.answer.used.tokens_out,
            });
        }
        Entry {
            at_ms: self.at_ms,
            // Not an agent's session: the app's own, apart from theirs.
            session: format!("app-{}", session.0),
            agent: "Assistant".into(),
            project: None,
            transport: "app".into(),
            connection_id: Some(self.connection.0.clone()),
            connection: Some(self.connection.1.clone()),
            tool: "ask".into(),
            sql: answered
                .map(|answered| answered.answer.sql.clone())
                .filter(|sql| !sql.is_empty()),
            params: Some(params.to_string()),
            request: Some(self.text.clone()),
            result: outcome.into(),
            code: result.as_ref().err().and_then(code),
            message,
            ran_as: None,
            rows: None,
            matched: None,
            // The tables are in `params`: the log's `columns` counts a
            // result's.
            columns: None,
            bytes: None,
            masked: answered
                .filter(|answered| !answered.sent.masked.is_empty())
                .map(|answered| serde_json::json!(answered.sent.masked).to_string()),
            took_ms: Some(i64::try_from(self.started.elapsed().as_millis()).unwrap_or(i64::MAX)),
            tracking: tabletist_access::Tracking::default(),
        }
    }
}

impl std::fmt::Debug for Row {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Row")
            .field("model", &self.model)
            .field("connection", &self.connection.0)
            .field("at_ms", &self.at_ms)
            .finish_non_exhaustive()
    }
}

/// The code a log row gives a failure that is an error: its kind, in
/// words of the app's own.
fn code(failure: &AskFailure) -> Option<String> {
    let code = match failure {
        AskFailure::Cancelled | AskFailure::Refused(_) => return None,
        AskFailure::Key(_) => "key",
        AskFailure::Schema(_) => "schema",
        AskFailure::Changed => "changed",
        AskFailure::Ask(AskFailed::Declined) => "declined",
        AskFailure::Ask(AskFailed::CutOff) => "cut_off",
        AskFailure::Ask(AskFailed::Shape) => "shape",
        AskFailure::Ask(AskFailed::Provider(failed)) => match failed {
            Failed::TimedOut(_) => "timed_out",
            Failed::Unreachable => "unreachable",
            Failed::Refused { .. } => "key_refused",
            Failed::Status { status, .. } => return Some(format!("status_{status}")),
            Failed::Unreadable => "unreadable",
        },
    };
    Some(code.to_owned())
}

/// Who tells a request's answer: the log's row is written first, so that
/// a Log view read again on [`Event::Asked`] finds it. A log another
/// process holds locked can hold the answer back by up to about 4 s, the
/// log's wait for its lock.
struct Teller {
    /// Where the log is kept open, for an Ask that ran: one that never
    /// did opens it for its row alone.
    asks: Option<Asks>,
    outbox: Outbox,
    ids: (SessionId, RequestId),
    /// None where there is no log.
    row: Option<Row>,
}

impl Teller {
    async fn tell(&self, result: Result<AskAnswered, AskFailure>) {
        self.record(&result).await;
        self.say(result);
    }

    /// Tells the answer, and writes no row.
    fn say(&self, result: Result<AskAnswered, AskFailure>) {
        if let Err(failure) = &result {
            log::info!("an Ask brought no answer: {}", said(failure));
        }
        let (session, request) = self.ids;
        self.outbox.emit(Event::Asked {
            session,
            request,
            result,
        });
    }

    /// Writes the request's row, where there is a log. A row that could
    /// not be written is said in the app's own log, by the log's error,
    /// which names the file and never the request.
    async fn record(&self, result: &Result<AskAnswered, AskFailure>) {
        let Some(row) = &self.row else {
            return;
        };
        let file = row.log.clone();
        let asks = self.asks.clone();
        let opened = tokio::task::spawn_blocking(move || match asks {
            Some(asks) => asks.log(&file),
            None => opened(&file),
        })
        .await;
        let log = match opened {
            Ok(Some(log)) => log,
            Ok(None) => return,
            Err(error) => {
                log::warn!("opening the agents' log failed: {error}");
                return;
            }
        };
        if let Err(error) = log.record(row.entry(self.ids.0, result)).await {
            log::warn!("an Ask could not be written to the agents' log: {error}");
        }
        // The agents' server forgets old calls only while it runs: with it
        // off, the assistant's rows would be kept for ever.
        let keep = i64::from(row.days.max(1)) * 24 * 60 * 60 * 1000;
        match log.forget_before(row.at_ms.saturating_sub(keep)).await {
            Ok(0) => {}
            Ok(gone) => log::info!("the agents' log forgot {gone} calls"),
            Err(error) => log::warn!("the agents' log could not forget old calls: {error}"),
        }
    }
}

/// The log at `file`, opened to write. One that cannot be, or is
/// another version's, is said in the app's own log and skipped, and left
/// where it is: the Ask never sets a log aside.
fn opened(file: &Path) -> Option<Log> {
    Log::open_to_write(file)
        .inspect_err(|error| log::warn!("the agents' log could not be opened: {error}"))
        .ok()
}

/// Answers an Ask that never ran (a Cancel stopped it in the queue, or
/// its session was lost or closed before its turn) with `failure`, its
/// row written first where there is a log. Off a runtime the answer is
/// told without one.
pub(super) fn unrun(
    outbox: &Outbox,
    ids: (SessionId, RequestId),
    job: &AskJob,
    failure: AskFailure,
) {
    let teller = Teller {
        asks: None,
        outbox: outbox.clone(),
        ids,
        row: Row::of(job),
    };
    match tokio::runtime::Handle::try_current() {
        Ok(runtime) if teller.row.is_some() => {
            runtime.spawn(async move { teller.tell(Err(failure)).await });
        }
        _ => teller.say(Err(failure)),
    }
}

/// The request as the provider gets it, and what it holds of the schema.
/// The rules are read before anything is described and fail closed, as
/// for an agent: where they need a look, nothing is sent. A hidden table
/// is not described at all.
async fn prepared(connection: &Connection, job: &AskJob) -> Result<(Asked, Sent), Error> {
    let dialect = connection
        .driver()
        .program_dialect()
        .ok_or(Error::Unsupported("this connection has no SQL"))?;
    // A Files connection that hides a table by name or masks a column tells
    // programs the rest of its schema, and a provider nothing: its entries
    // are checked as if they named nothing there.
    match dialect {
        Dialect::DuckDb if job.sources.guards_anything() => {
            Hidden::of(dialect, &Catalog::default(), &job.sources)
                .check_settings()
                .map_err(Error::Agent)?;
        }
        Dialect::DuckDb
        | Dialect::Postgres
        | Dialect::MySql
        | Dialect::Sqlite
        | Dialect::BigQuery
        | Dialect::ClickHouse => {}
    }
    let hidden = connection.agent_hidden(&job.sources).await?;
    hidden.check_settings().map_err(Error::Agent)?;
    let mut tables = Vec::new();
    let mut described = 0;
    for (object, kind) in &job.tables {
        // `payload::schema` notes a hidden table as left out and reads
        // nothing of it: it takes no other table's place among the
        // `MAX_TABLES` described.
        let structure = match hidden.hides(&object.schema, &object.name) {
            true => Structure::default(),
            false if described == MAX_TABLES => break,
            false => {
                described += 1;
                let structure = connection.describe(object).await?;
                let told = match hidden.told(&structure) {
                    Cow::Owned(told) => Some(told),
                    Cow::Borrowed(_) => None,
                };
                told.unwrap_or(structure)
            }
        };
        tables.push(Table {
            object: object.clone(),
            kind: *kind,
            structure,
        });
    }
    let server = Server {
        engine: &job.engine,
        version: job.version.as_deref(),
        home: &job.home,
    };
    let mut sent = payload::schema(&server, &job.listed, &tables, &hidden);
    let said = match &job.knowledge {
        Some(knowledge) => knowledge::said(knowledge, &tables, &hidden, &job.text),
        None => knowledge::Said::default(),
    };
    sent.knowledge = said.items;
    sent.knowledge_left = said.left_out;
    let asked = Asked {
        model: job.model.clone(),
        schema: sent.text.clone(),
        knowledge: said.text,
        dialect: told(dialect, &job.engine),
        script: job.script.clone(),
        request: job.text.clone(),
        readings: job.readings.clone(),
    };
    Ok((asked, sent))
}

/// The session's part of "What is sent?": what [`run`] does before the
/// key and the provider, and nothing after. No key is read, nothing is
/// sent and no row is written to the log: a preview is no request.
/// Answered with one [`Event::Previewed`]. What comes back is the error
/// that lost the session, if one did.
pub(super) async fn preview(
    connection: &Connection,
    outbox: &Outbox,
    (session, request): (SessionId, RequestId),
    job: &AskJob,
) -> Option<Error> {
    let (result, lost) = match prepared(connection, job).await {
        Ok((asked, sent)) => {
            let payload = ask::payload(&asked);
            (Ok(Previewed { sent, payload }), None)
        }
        Err(error) => {
            let failure = AskFailure::of(&error);
            (Err(failure), error.is_connection_lost().then_some(error))
        }
    };
    outbox.emit(Event::Previewed {
        session,
        request,
        result,
    });
    lost
}

/// Runs the session's part of an Ask, and starts the provider's: the
/// catalog is read here, in the session's turn, and the key is read and
/// the provider asked on a task of its own, so the session is free for
/// its next command while the answer is waited for. Answered with one
/// [`Event::Asked`], from here or from that task. What comes back is the
/// error that lost the session, if one did.
pub(super) async fn run(
    connection: &Connection,
    running: &Mutex<Running>,
    asks: &Asks,
    outbox: &Outbox,
    (session, request): (SessionId, RequestId),
    job: &AskJob,
) -> Option<Error> {
    let teller = Teller {
        asks: Some(asks.clone()),
        outbox: outbox.clone(),
        ids: (session, request),
        row: Row::of(job),
    };
    let (asked, sent) = match prepared(connection, job).await {
        Ok(prepared) => prepared,
        Err(error) => {
            teller.tell(Err(AskFailure::of(&error))).await;
            return error.is_connection_lost().then_some(error);
        }
    };
    // A Cancel that came while the catalog was read may have stopped
    // nothing, a read it finds cheap being left to end: it is seen here.
    // Checked and noted under the session's lock, which a Cancel takes
    // before it looks among the waiting: it finds the request running
    // here, or waiting there, and never neither. A session closed
    // meanwhile takes no Cancel any more, so its Ask stops here too:
    // nothing is sent for a tab that is gone.
    let stopped = {
        let running = lock(running);
        match running.closed || running.cancelled.contains(&request) {
            true => None,
            false => Some(asks.start(session, request)),
        }
    };
    let Some(stopped) = stopped else {
        teller.tell(Err(AskFailure::Cancelled)).await;
        return None;
    };
    let source = Source::of(job.from.clone(), &asks.keyring);
    let base = job.base.clone();
    let confirm = job.confirm;
    let asks = asks.clone();
    let told = outbox.clone();
    tokio::spawn(async move {
        let deciding = asks.clone();
        let call = async move {
            let key = source.key().await.map_err(AskFailure::Key)?;
            // The window holds the verified record, the settings and the
            // descriptions: it says whether what was worked out from them
            // is what they let go now, after the catalog's reads and the
            // key's, the moment before it goes.
            if confirm {
                let said = deciding.confirming(request);
                told.emit(Event::Assistant(AssistantEvent::Sending {
                    session,
                    request,
                }));
                let go = said.await.unwrap_or(false);
                if !go {
                    return Err(AskFailure::Changed);
                }
            }
            let called = tokio::task::spawn_blocking(move || {
                let started = Instant::now();
                let answer = ask::ask(&base, &key, &asked, ask::TIMEOUT);
                (answer, started.elapsed())
            });
            let (answer, took) = called
                .await
                .map_err(|_| AskFailure::Ask(AskFailed::Provider(Failed::Unreadable)))?;
            let answer = answer.map_err(AskFailure::Ask)?;
            Ok(AskAnswered { answer, sent, took })
        };
        // A Cancel ends the wait, not the call: the blocking HTTP request
        // runs on to its answer or its timeout on the blocking pool, and
        // what it brings is dropped.
        let result = tokio::select! {
            biased;
            _ = stopped => None,
            result = call => Some(result),
        };
        // One answer, whichever came first: an answer that ends as its
        // Cancel arrives is told only if the wait was still on.
        match result {
            Some(result) if asks.end(session, request) => teller.tell(result).await,
            _ => teller.tell(Err(AskFailure::Cancelled)).await,
        }
    });
    None
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use serde_json::json;
    use tabletist_db::agent::{Sources, Tables};
    use tabletist_db::{
        Access, ConnectSpec, Dialect, Error, HostKeys, ObjectKind, ObjectRef, Secrets,
    };

    use super::*;
    use crate::assistant::KEY_ACCOUNT;
    use crate::assistant::ask::{Answer, Assumed, Used};
    use crate::assistant::payload::Sent;
    use crate::assistant::provider::tests::base;
    use crate::backend::{AssistantCommand, AssistantEvent, Backend, Command, Waker};
    use crate::secrets::{Keyring, SecretString};
    use crate::update::check::tests::{ok, serve_once};

    const WAIT: Duration = Duration::from_secs(20);

    const KEY: &str = "sk-ant-api03-abcdef4f2a";

    const ONE: &str = r#"{"sql":"select count(*) from books;","says":"Counts the books.","assumed":[],"changes_data":false,"phrase":"","question":"","choices":[]}"#;

    /// A 200's body that says `text` and ends its turn.
    fn said(text: &str) -> String {
        json!({
            "content": [{"type": "text", "text": text}],
            "stop_reason": "end_turn",
            "usage": {"input_tokens": 10, "output_tokens": 40}
        })
        .to_string()
    }

    /// A session on the Bookshop in a SQLite file, and a backend whose
    /// keyring holds nothing.
    fn connected() -> (tempfile::TempDir, Backend, SessionId) {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("bookshop.db");
        tabletist_db::fixtures::write_sqlite_bookshop(&file).unwrap();
        let mut backend = Backend::start_with(Waker::default(), Keyring::memory());
        let session = SessionId(1);
        backend.send(Command::Connect {
            session,
            request: RequestId(1),
            spec: ConnectSpec::sqlite(file),
            secrets: Secrets::default(),
            password_from: crate::password_from::PasswordFrom::Given,
            host_keys: HostKeys::default(),
            access: Access::ReadOnly,
            attach: Vec::new(),
        });
        assert!(matches!(backend.wait(WAIT), Some(Event::Connected { .. })));
        (folder, backend, session)
    }

    /// Keeps [`KEY`] in the backend's keyring.
    fn keep_key(backend: &mut Backend) {
        backend.send(Command::Assistant(AssistantCommand::Keep {
            asked: 1,
            key: Some(SecretString(KEY.into())),
        }));
        let kept = backend.wait(WAIT);
        assert!(
            matches!(
                kept,
                Some(Event::Assistant(AssistantEvent::Kept {
                    result: Ok(()),
                    ..
                }))
            ),
            "{kept:?}"
        );
    }

    fn table(name: &str) -> ObjectRef {
        ObjectRef::new("main", name)
    }

    /// An Ask about `tables` of the Bookshop, of the provider at `base`,
    /// with the keyring's key and nothing hidden.
    fn job(base: &str, tables: &[&str]) -> AskJob {
        AskJob {
            base: base.into(),
            from: KeyFrom::Keyring,
            model: "claude-opus-5-5".into(),
            engine: "SQLite".into(),
            version: Some("3.46.0".into()),
            home: "main".into(),
            listed: ["books", "customers", "orders"].map(table).to_vec(),
            tables: tables
                .iter()
                .map(|name| (table(name), ObjectKind::Table))
                .collect(),
            sources: Sources::default(),
            script: "select 2;".into(),
            text: "how many are there".into(),
            readings: Vec::new(),
            log: None,
            log_days: 30,
            connection: ("c1".into(), "Bookshop".into()),
            knowledge: None,
            confirm: false,
        }
    }

    /// Every row of the agents' log at `file`, the newest first.
    fn read_log(file: &std::path::Path) -> Vec<Entry> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let log = Log::open_to_read(file).unwrap().expect("no log");
            let page = log
                .page(tabletist_access::LogFilter::default(), None, 10)
                .await
                .unwrap();
            page.calls.into_iter().map(|logged| logged.entry).collect()
        })
    }

    fn ask(session: SessionId, request: u64, job: AskJob) -> Command {
        Command::Ask {
            session,
            request: RequestId(request),
            ask: Box::new(job),
        }
    }

    type Asked = (RequestId, Result<AskAnswered, AskFailure>);

    /// Every answer to an Ask that comes within `wait`.
    fn answers(backend: &mut Backend, wait: Duration) -> Vec<Asked> {
        let deadline = Instant::now() + wait;
        let mut answers = Vec::new();
        while Instant::now() < deadline {
            for event in backend.poll() {
                if let Event::Asked {
                    request, result, ..
                } = event
                {
                    answers.push((request, result));
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        answers
    }

    /// The next answer to an Ask.
    fn answer(backend: &mut Backend) -> Asked {
        let deadline = Instant::now() + WAIT;
        while Instant::now() < deadline {
            let mut answers = answers(backend, Duration::from_millis(20));
            if let Some(answer) = answers.pop() {
                assert!(answers.is_empty(), "more than one answer: {answers:?}");
                return answer;
            }
        }
        panic!("no answer");
    }

    /// A provider's address that must see no request.
    fn unreached() -> (String, TcpListener) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        (base, listener)
    }

    fn assert_unreached(listener: &TcpListener) {
        let seen = listener.accept().map(|_| ()).unwrap_err();
        assert_eq!(seen.kind(), std::io::ErrorKind::WouldBlock);
    }

    #[test]
    fn an_ask_sends_the_schema_of_the_named_table_and_answers() {
        let wait = Duration::from_millis(100);
        let (url, server) = serve_once(ok(&said(ONE)), wait);
        let (_folder, mut backend, session) = connected();
        keep_key(&mut backend);
        backend.send(ask(session, 2, job(&base(&url), &["books"])));
        let (request, result) = answer(&mut backend);
        assert_eq!(request, RequestId(2));
        let answered = result.unwrap();
        assert_eq!(answered.answer.sql, "select count(*) from books;");
        assert_eq!(answered.answer.says, "Counts the books.");
        assert_eq!(
            answered.answer.used,
            Used {
                tokens_in: 10,
                tokens_out: 40
            }
        );
        assert_eq!(answered.sent.tables, vec![table("books")]);
        // Customers and orders, beside the table asked for.
        assert_eq!(answered.sent.names, 2);
        assert!(answered.sent.left_out.is_empty());
        // The provider's call alone, which the stub held for `wait`.
        assert!(answered.took >= wait, "{:?}", answered.took);
        let sent = server.join().unwrap();
        assert_eq!(sent[0], "POST /v1/messages HTTP/1.1");
        assert!(
            sent.iter()
                .any(|line| line.to_lowercase() == format!("x-api-key: {KEY}")),
            "{sent:?}"
        );
        let body: serde_json::Value = serde_json::from_str(sent.last().unwrap()).unwrap();
        assert_eq!(body["model"], "claude-opus-5-5");
        let instructions = body["system"][0]["text"].as_str().unwrap();
        assert!(
            instructions.contains("Write one SQLite statement"),
            "{instructions}"
        );
        let schema = body["system"][1]["text"].as_str().unwrap();
        assert_eq!(schema, answered.sent.text);
        assert!(schema.starts_with("engine: SQLite 3.46.0\n"), "{schema}");
        assert!(
            schema.contains("table names: books, customers, orders\n"),
            "{schema}"
        );
        assert!(schema.contains("\ntable main.books\n"), "{schema}");
        assert!(schema.contains("  title "), "{schema}");
        // Only the table asked for is described.
        assert!(!schema.contains("table main.customers"), "{schema}");
        assert_eq!(
            body["messages"][0]["content"],
            "Script:\nselect 2;\n\nRequest: how many are there"
        );
    }

    #[test]
    fn a_hidden_table_never_reaches_the_provider() {
        let (url, server) = serve_once(ok(&said(ONE)), Duration::ZERO);
        let (_folder, mut backend, session) = connected();
        keep_key(&mut backend);
        let hides = Tables::AllExcept(vec!["customers".parse().unwrap()]);
        let job = AskJob {
            sources: Sources::person(hides, Vec::new()),
            ..job(&base(&url), &["orders", "customers"])
        };
        backend.send(ask(session, 2, job));
        let (_, result) = answer(&mut backend);
        let answered = result.unwrap();
        assert_eq!(answered.sent.tables, vec![table("orders")]);
        assert_eq!(answered.sent.left_out, vec![table("customers")]);
        // Books alone, beside the orders.
        assert_eq!(answered.sent.names, 1);
        let sent = server.join().unwrap();
        let body = sent.last().unwrap();
        assert!(body.contains("table main.orders"), "{body}");
        // Not as a table, not among the names, not as the target of the
        // orders' key.
        assert!(!body.contains("customers"), "{body}");
    }

    #[test]
    fn hidden_rules_that_need_a_look_answer_without_a_request() {
        let (base, listener) = unreached();
        let (_folder, mut backend, session) = connected();
        keep_key(&mut backend);
        // No table of that name: a rule meant to hide one hides nothing.
        let hides = Tables::AllExcept(vec!["custmers".parse().unwrap()]);
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("agents.sqlite3");
        let job = AskJob {
            sources: Sources::person(hides, Vec::new()),
            log: Some(file.clone()),
            ..job(&base, &["customers"])
        };
        backend.send(ask(session, 2, job));
        let (_, result) = answer(&mut backend);
        let Err(AskFailure::Refused(said)) = result else {
            panic!("not refused: {result:?}");
        };
        assert!(said.contains("custmers"), "{said}");
        assert_unreached(&listener);
        // A row all the same, which says why and names no table.
        let rows = read_log(&file);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].result, "refused");
        assert_eq!(
            rows[0].message.as_deref(),
            Some("the hidden rules refused it")
        );
        assert_eq!(rows[0].code, None);
        assert_eq!(rows[0].sql, None);
        assert!(!format!("{:?}", rows[0]).contains("custmers"), "{rows:?}");
    }

    /// A session on a folder with one DuckDB file, `crm`, whose types and
    /// defaults hold values, and a backend with a key.
    fn connected_to_files() -> (tempfile::TempDir, Backend, SessionId) {
        let folder = tempfile::tempdir().unwrap();
        tabletist_db::fixtures::write_duckdb(
            &folder.path().join("crm.duckdb"),
            "CREATE TABLE people (id INTEGER, email VARCHAR);
             CREATE TABLE tickets (
                 state ENUM('canary-open') DEFAULT 'canary-open',
                 owner VARCHAR DEFAULT 'canary-owner');",
        )
        .unwrap();
        let mut backend = Backend::start_with(Waker::default(), Keyring::memory());
        let session = SessionId(1);
        let files = tabletist_db::files::Source::Folder(folder.path().to_owned());
        backend.send(Command::Connect {
            session,
            request: RequestId(1),
            spec: ConnectSpec::files(files),
            secrets: Secrets::default(),
            password_from: crate::password_from::PasswordFrom::Given,
            host_keys: HostKeys::default(),
            access: Access::ReadOnly,
            attach: Vec::new(),
        });
        assert!(matches!(backend.wait(WAIT), Some(Event::Connected { .. })));
        keep_key(&mut backend);
        (folder, backend, session)
    }

    /// An Ask about the tickets of [`connected_to_files`], under `sources`.
    fn files_job(base: &str, sources: Sources) -> AskJob {
        let crm = |name: &str| ObjectRef::new("crm", name);
        AskJob {
            engine: "DuckDB".into(),
            listed: ["people", "tickets"].map(crm).to_vec(),
            tables: vec![(crm("tickets"), ObjectKind::Table)],
            sources,
            ..job(base, &[])
        }
    }

    /// On a Files connection a table that is hidden by its name, or a
    /// masked column, stops the Ask and its preview, whoever set it and
    /// though the entry is right: programs are told the rest, the provider
    /// nothing.
    #[test]
    fn a_files_connection_that_hides_or_masks_sends_the_provider_nothing() {
        use tabletist_db::agent::Source;
        let (base, listener) = unreached();
        let (_folder, mut backend, session) = connected_to_files();
        let hides = Source {
            tables: Tables::AllExcept(vec!["crm.people".parse().unwrap()]),
            masked: Vec::new(),
        };
        let masks = Source {
            tables: Tables::All,
            masked: vec!["crm.people.email".parse().unwrap()],
        };
        let both = Source {
            tables: Tables::Only(vec!["crm.tickets".parse().unwrap()]),
            ..masks.clone()
        };
        let mut request = 1;
        for source in [hides, masks, both] {
            let person = Sources::person(source.tables.clone(), source.masked.clone());
            let administrator = Sources {
                administrator: vec![source],
                ..Sources::default()
            };
            for sources in [person, administrator] {
                request += 1;
                let said = format!("{sources:?}");
                backend.send(ask(session, request, files_job(&base, sources.clone())));
                let (_, result) = answer(&mut backend);
                assert!(
                    matches!(result, Err(AskFailure::Refused(_))),
                    "{said}: {result:?}"
                );
                request += 1;
                backend.send(Command::Preview {
                    session,
                    request: RequestId(request),
                    ask: Box::new(files_job(&base, sources)),
                });
                match backend.wait(WAIT) {
                    Some(Event::Previewed { result, .. }) => assert!(
                        matches!(result, Err(AskFailure::Refused(_))),
                        "{said}: {result:?}"
                    ),
                    other => panic!("{said}: {other:?}"),
                }
            }
        }
        assert_unreached(&listener);
    }

    /// A list of the tables to show alone goes on as it did, without the
    /// values a type or a default says.
    #[test]
    fn a_files_connection_that_shows_some_tables_sends_names_and_types_alone() {
        let (url, server) = serve_once(ok(&said(ONE)), Duration::ZERO);
        let (_folder, mut backend, session) = connected_to_files();
        let only = Tables::Only(vec!["crm.tickets".parse().unwrap()]);
        let job = files_job(&base(&url), Sources::person(only, Vec::new()));
        backend.send(ask(session, 2, job));
        let (_, result) = answer(&mut backend);
        assert_eq!(
            result.unwrap().sent.tables,
            [ObjectRef::new("crm", "tickets")]
        );
        let sent = server.join().unwrap();
        let body = sent.last().unwrap();
        assert!(body.contains("state ENUM"), "{body}");
        assert!(
            !body.contains("canary") && !body.contains("people"),
            "{body}"
        );
    }

    #[test]
    fn a_policy_that_could_not_be_read_answers_without_a_request() {
        let (base, listener) = unreached();
        let (_folder, mut backend, session) = connected();
        keep_key(&mut backend);
        // No rule is among the sources: the ones that hide are unread.
        let job = AskJob {
            sources: Sources {
                policy_unread: true,
                ..Sources::default()
            },
            ..job(&base, &["customers"])
        };
        backend.send(ask(session, 2, job));
        let (_, result) = answer(&mut backend);
        let refused = tabletist_db::agent::Refusal::PolicyNeedsFixing.to_string();
        assert_eq!(result.unwrap_err(), AskFailure::Refused(refused));
        assert_unreached(&listener);
    }

    #[test]
    fn a_table_that_cannot_be_described_answers_without_a_request() {
        let (base, listener) = unreached();
        let (_folder, mut backend, session) = connected();
        keep_key(&mut backend);
        backend.send(ask(session, 2, job(&base, &["books", "no_such_table"])));
        let (_, result) = answer(&mut backend);
        assert!(matches!(result, Err(AskFailure::Schema(_))), "{result:?}");
        assert_unreached(&listener);
    }

    #[test]
    fn no_key_answers_without_a_request() {
        let (base, listener) = unreached();
        let (_folder, mut backend, session) = connected();
        backend.send(ask(session, 2, job(&base, &["books"])));
        let (request, result) = answer(&mut backend);
        assert_eq!(request, RequestId(2));
        assert_eq!(result, Err(AskFailure::Key(TestFailed::NoKey)));
        // A command of no words prints no key either.
        let job = AskJob {
            from: KeyFrom::Command(Vec::new()),
            ..job(&base, &["books"])
        };
        backend.send(ask(session, 3, job));
        let (_, result) = answer(&mut backend);
        assert_eq!(result, Err(AskFailure::Key(TestFailed::NoKey)));
        assert_unreached(&listener);
    }

    #[test]
    fn a_cancelled_ask_answers_cancelled_once() {
        let held = Duration::from_millis(1_000);
        let (url, server) = serve_once(ok(&said(ONE)), held);
        let (_folder, mut backend, session) = connected();
        keep_key(&mut backend);
        let sent_at = Instant::now();
        backend.send(ask(session, 2, job(&base(&url), &["books"])));
        // Long enough for the request to reach the provider, which holds
        // its answer.
        std::thread::sleep(Duration::from_millis(400));
        backend.send(Command::Cancel {
            session,
            request: RequestId(2),
        });
        let (request, result) = answer(&mut backend);
        assert_eq!(request, RequestId(2));
        assert_eq!(result, Err(AskFailure::Cancelled));
        assert!(sent_at.elapsed() < held, "the cancel waited for the answer");
        // The provider's answer comes after the cancel, and says nothing.
        let late = answers(&mut backend, held + Duration::from_millis(300));
        assert!(late.is_empty(), "{late:?}");
        assert!(
            server.is_finished(),
            "the request never reached the provider"
        );
        server.join().unwrap();
        // The session is free meanwhile and after: it answers the next.
        backend.send(Command::ListSchemas {
            session,
            request: RequestId(3),
        });
        let listed = backend.wait(WAIT);
        assert!(
            matches!(listed, Some(Event::Schemas { result: Ok(_), .. })),
            "{listed:?}"
        );
    }

    #[test]
    fn a_closed_session_no_longer_waits_for_its_answer() {
        let held = Duration::from_millis(1_000);
        let (url, server) = serve_once(ok(&said(ONE)), held);
        let (_folder, mut backend, session) = connected();
        keep_key(&mut backend);
        let sent_at = Instant::now();
        backend.send(ask(session, 2, job(&base(&url), &["books"])));
        // Long enough for the request to reach the provider, which holds
        // its answer.
        std::thread::sleep(Duration::from_millis(400));
        backend.send(Command::Close { session });
        let (request, result) = answer(&mut backend);
        assert_eq!(request, RequestId(2));
        assert_eq!(result, Err(AskFailure::Cancelled));
        assert!(sent_at.elapsed() < held, "the close waited for the answer");
        // The provider's answer comes after the close, and says nothing.
        let late = answers(&mut backend, held + Duration::from_millis(300));
        assert!(late.is_empty(), "{late:?}");
        server.join().unwrap();
    }

    #[test]
    fn an_ask_cancelled_while_the_catalog_was_read_asks_nobody() {
        let (base, listener) = unreached();
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("bookshop.db");
        tabletist_db::fixtures::write_sqlite_bookshop(&file).unwrap();
        let (events, received) = mpsc::channel();
        let outbox = Outbox {
            events,
            waker: Waker::default(),
        };
        let keyring = Keyring::memory();
        keyring.write(KEY_ACCOUNT, SecretString(KEY.into()));
        let asks = Asks::new(keyring);
        // A Cancel found the request running and stopped no read of it.
        let running = Mutex::new(Running {
            request: Some(RequestId(2)),
            cancelled: vec![RequestId(2)],
            ..Running::default()
        });
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let connection = Connection::connect_with(
                &ConnectSpec::sqlite(file),
                &Secrets::default(),
                &HostKeys::default(),
                Access::ReadOnly,
            )
            .await
            .unwrap();
            let ids = (SessionId(1), RequestId(2));
            let lost = run(
                &connection,
                &running,
                &asks,
                &outbox,
                ids,
                &job(&base, &["books"]),
            )
            .await;
            assert!(lost.is_none());
            connection.close().await.unwrap();
        });
        let said: Vec<Event> = received.try_iter().collect();
        assert!(
            matches!(
                said.as_slice(),
                [Event::Asked {
                    request: RequestId(2),
                    result: Err(AskFailure::Cancelled),
                    ..
                }]
            ),
            "{said:?}"
        );
        assert!(lock(&asks.waiting).is_empty());
        assert_unreached(&listener);
    }

    #[test]
    fn the_session_runs_its_next_command_while_the_provider_is_asked() {
        let held = Duration::from_millis(600);
        let (url, server) = serve_once(ok(&said(ONE)), held);
        let (_folder, mut backend, session) = connected();
        keep_key(&mut backend);
        backend.send(ask(session, 2, job(&base(&url), &["books"])));
        backend.send(Command::ListSchemas {
            session,
            request: RequestId(3),
        });
        // The schemas come first: the session did not wait for the answer.
        let first = backend.wait(WAIT);
        assert!(
            matches!(first, Some(Event::Schemas { result: Ok(_), .. })),
            "{first:?}"
        );
        let (_, result) = answer(&mut backend);
        assert!(result.is_ok(), "{result:?}");
        server.join().unwrap();
    }

    #[test]
    fn an_ask_stopped_in_the_queue_is_cancelled_and_one_on_a_lost_session_says_so() {
        let (events, received) = mpsc::channel();
        let outbox = Outbox {
            events,
            waker: Waker::default(),
        };
        let command = || ask(SessionId(1), 2, job("http://127.0.0.1:1", &["books"]));
        crate::backend::skip(&outbox, command());
        crate::backend::fail(&outbox, command(), Error::ConnectionLost("gone".into()));
        let mut results = received.try_iter().map(|event| match event {
            Event::Asked {
                session: SessionId(1),
                request: RequestId(2),
                result,
            } => result,
            other => panic!("not an Ask's answer: {other:?}"),
        });
        assert_eq!(results.next(), Some(Err(AskFailure::Cancelled)));
        let Some(Err(AskFailure::Schema(said))) = results.next() else {
            panic!("the lost session said nothing");
        };
        assert!(said.contains("gone"), "{said}");
        assert_eq!(results.next(), None);
    }

    #[test]
    fn an_answered_ask_is_a_row_of_the_log_without_the_script() {
        let (url, server) = serve_once(ok(&said(ONE)), Duration::ZERO);
        let (folder, mut backend, session) = connected();
        keep_key(&mut backend);
        let file = folder.path().join("agents.sqlite3");
        let job = AskJob {
            text: "one".into(),
            script: "-- private notes".into(),
            log: Some(file.clone()),
            connection: ("c1".into(), "Bookshop".into()),
            knowledge: None,
            confirm: false,
            ..job(&base(&url), &["books"])
        };
        backend.send(ask(session, 2, job));
        let (_, result) = answer(&mut backend);
        assert!(result.is_ok(), "{result:?}");
        server.join().unwrap();
        // Written before the answer was told: a Log view read again on it
        // finds the row.
        let rows = read_log(&file);
        assert_eq!(rows.len(), 1);
        let entry = &rows[0];
        assert_eq!(entry.agent, "Assistant");
        assert_eq!(entry.tool, "ask");
        assert_eq!(entry.transport, "app");
        assert_eq!(entry.request.as_deref(), Some("one"));
        assert_eq!(entry.sql.as_deref(), Some("select count(*) from books;"));
        assert_eq!(entry.result, "ok");
        assert_eq!(entry.message, None);
        assert_eq!(entry.connection_id.as_deref(), Some("c1"));
        assert_eq!(entry.connection.as_deref(), Some("Bookshop"));
        assert_eq!(entry.session, format!("app-{}", session.0));
        assert_eq!(entry.code, None);
        // The tables are in `params`: `columns` counts a result's columns.
        assert_eq!(entry.columns, None);
        assert_eq!(entry.masked, None);
        assert!(entry.took_ms.is_some());
        let params: serde_json::Value =
            serde_json::from_str(entry.params.as_deref().unwrap()).unwrap();
        assert_eq!(params["tables"], json!(["books"]));
        assert_eq!(params["names"], 2);
        assert_eq!(params["model"], "claude-opus-5-5");
        assert_eq!(params["tokens"], json!({"in": 10, "out": 40}));
        let printed = format!("{entry:?}");
        assert!(!printed.contains("private notes"), "{printed}");
        // Nor the schema's text.
        assert!(!printed.contains("title"), "{printed}");
        assert!(!printed.contains(KEY), "{printed}");
    }

    #[test]
    fn a_question_is_a_row_of_its_own_result() {
        let question = r#"{"sql":"","says":"","assumed":[],"changes_data":false,"phrase":"published","question":"Which one?","choices":[{"reading":"books.published_on","note":"date"},{"reading":"books.created_at","note":"timestamp"}]}"#;
        let (url, server) = serve_once(ok(&said(question)), Duration::ZERO);
        let (folder, mut backend, session) = connected();
        keep_key(&mut backend);
        let file = folder.path().join("agents.sqlite3");
        let job = AskJob {
            log: Some(file.clone()),
            ..job(&base(&url), &["books"])
        };
        backend.send(ask(session, 2, job));
        let (_, result) = answer(&mut backend);
        assert!(result.unwrap().answer.question.is_some());
        server.join().unwrap();
        let rows = read_log(&file);
        assert_eq!(rows[0].result, "question");
        assert_eq!(rows[0].sql, None);
        let params: serde_json::Value =
            serde_json::from_str(rows[0].params.as_deref().unwrap()).unwrap();
        assert_eq!(params["question"], true);
    }

    #[test]
    fn a_cancelled_ask_is_a_cancelled_row() {
        let held = Duration::from_millis(1_000);
        let (url, server) = serve_once(ok(&said(ONE)), held);
        let (folder, mut backend, session) = connected();
        keep_key(&mut backend);
        let file = folder.path().join("agents.sqlite3");
        let job = AskJob {
            log: Some(file.clone()),
            ..job(&base(&url), &["books"])
        };
        backend.send(ask(session, 2, job));
        // Long enough for the request to reach the provider, which holds
        // its answer.
        std::thread::sleep(Duration::from_millis(400));
        backend.send(Command::Cancel {
            session,
            request: RequestId(2),
        });
        let (_, result) = answer(&mut backend);
        assert_eq!(result, Err(AskFailure::Cancelled));
        let rows = read_log(&file);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].result, "cancelled");
        assert_eq!(rows[0].sql, None);
        assert_eq!(rows[0].message, None);
        assert_eq!(rows[0].request.as_deref(), Some("how many are there"));
        let params: serde_json::Value =
            serde_json::from_str(rows[0].params.as_deref().unwrap()).unwrap();
        assert_eq!(params, json!({"model": "claude-opus-5-5"}));
        server.join().unwrap();
    }

    /// A script that runs until it is cancelled.
    const ENDLESS: &str =
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n) SELECT count(*) FROM n";

    #[test]
    fn an_ask_cancelled_in_the_queue_is_one_cancelled_row() {
        let (base, listener) = unreached();
        let (folder, mut backend, session) = connected();
        keep_key(&mut backend);
        let file = folder.path().join("agents.sqlite3");
        backend.send(Command::RunSql {
            session,
            request: RequestId(2),
            statements: tabletist_db::sql::statements(Dialect::Sqlite, ENDLESS),
            limit: 10,
            timeout: None,
            mode: tabletist_db::ScriptMode::ReadOnly,
        });
        let job = AskJob {
            log: Some(file.clone()),
            ..job(&base, &["books"])
        };
        backend.send(ask(session, 3, job));
        backend.send(Command::Cancel {
            session,
            request: RequestId(3),
        });
        // The script runs on until it is stopped too; SQLite ignores an
        // interrupt before the statement starts, so it is asked again.
        let deadline = Instant::now() + WAIT;
        let result = loop {
            assert!(Instant::now() < deadline, "the Ask never answered");
            backend.send(Command::Cancel {
                session,
                request: RequestId(2),
            });
            let mut asked = answers(&mut backend, Duration::from_millis(200));
            if let Some((request, result)) = asked.pop() {
                assert!(asked.is_empty(), "more than one answer: {asked:?}");
                assert_eq!(request, RequestId(3));
                break result;
            }
        };
        assert_eq!(result, Err(AskFailure::Cancelled));
        assert_unreached(&listener);
        let rows = read_log(&file);
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(rows[0].result, "cancelled");
        assert_eq!(rows[0].session, format!("app-{}", session.0));
    }

    #[test]
    fn a_table_that_cannot_be_described_is_an_error_row_without_the_databases_words() {
        let (base, listener) = unreached();
        let (folder, mut backend, session) = connected();
        keep_key(&mut backend);
        let file = folder.path().join("agents.sqlite3");
        let job = AskJob {
            log: Some(file.clone()),
            ..job(&base, &["books", "no_such_table"])
        };
        backend.send(ask(session, 2, job));
        let (_, result) = answer(&mut backend);
        let Err(AskFailure::Schema(words)) = result else {
            panic!("not a schema failure: {result:?}");
        };
        assert_unreached(&listener);
        let rows = read_log(&file);
        assert_eq!(rows.len(), 1);
        let row = &rows[0];
        assert_eq!(row.result, "error");
        assert_eq!(row.code.as_deref(), Some("schema"));
        assert_eq!(row.message, None);
        assert_eq!(row.sql, None);
        let printed = format!("{row:?}");
        assert!(!printed.contains(&words), "{printed}");
        assert!(!printed.contains("no_such_table"), "{printed}");
    }

    #[test]
    fn masked_columns_that_went_are_the_rows_masked() {
        let (url, server) = serve_once(ok(&said(ONE)), Duration::ZERO);
        let (folder, mut backend, session) = connected();
        keep_key(&mut backend);
        let file = folder.path().join("agents.sqlite3");
        let masked = tabletist_db::agent::ColumnName {
            schema: None,
            table: "books".into(),
            column: "title".into(),
        };
        let job = AskJob {
            sources: Sources::person(Tables::All, vec![masked]),
            log: Some(file.clone()),
            ..job(&base(&url), &["books"])
        };
        backend.send(ask(session, 2, job));
        let (_, result) = answer(&mut backend);
        assert!(result.is_ok(), "{result:?}");
        server.join().unwrap();
        let rows = read_log(&file);
        assert_eq!(rows[0].masked.as_deref(), Some(r#"["books.title"]"#));
    }

    #[test]
    fn a_row_forgets_the_calls_older_than_the_log_keeps() {
        let (url, server) = serve_once(ok(&said(ONE)), Duration::ZERO);
        let (folder, mut backend, session) = connected();
        keep_key(&mut backend);
        let file = folder.path().join("agents.sqlite3");
        let day = 24 * 60 * 60 * 1000;
        let now = i64::try_from(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_millis(),
        )
        .unwrap();
        // With the agents' server off nothing else forgets them.
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let log = Log::open_to_write(&file).unwrap();
                for (age, tool) in [(31, "old"), (29, "kept")] {
                    let entry = Entry {
                        at_ms: now - age * day,
                        tool: tool.into(),
                        ..Entry::default()
                    };
                    log.record(entry).await.unwrap();
                }
            });
        let job = AskJob {
            log: Some(file.clone()),
            log_days: 30,
            ..job(&base(&url), &["books"])
        };
        backend.send(ask(session, 2, job));
        let (_, result) = answer(&mut backend);
        assert!(result.is_ok(), "{result:?}");
        server.join().unwrap();
        let tools: Vec<String> = read_log(&file).into_iter().map(|row| row.tool).collect();
        assert_eq!(tools, ["ask", "kept"]);
    }

    #[test]
    fn a_log_that_cannot_be_opened_holds_no_answer_back() {
        let (url, server) = serve_once(ok(&said(ONE)), Duration::ZERO);
        let (folder, mut backend, session) = connected();
        keep_key(&mut backend);
        // In a folder that is not there.
        let job = AskJob {
            log: Some(folder.path().join("missing").join("agents.sqlite3")),
            ..job(&base(&url), &["books"])
        };
        backend.send(ask(session, 2, job));
        let (_, result) = answer(&mut backend);
        assert!(result.is_ok(), "{result:?}");
        server.join().unwrap();
    }

    fn preview(session: SessionId, request: u64, job: AskJob) -> Command {
        Command::Preview {
            session,
            request: RequestId(request),
            ask: Box::new(job),
        }
    }

    /// The next answer to a Preview. No Ask's answer comes meanwhile.
    fn previewed(backend: &mut Backend) -> (RequestId, Result<Previewed, AskFailure>) {
        let deadline = Instant::now() + WAIT;
        while Instant::now() < deadline {
            for event in backend.poll() {
                match event {
                    Event::Previewed {
                        request, result, ..
                    } => return (request, result),
                    Event::Asked { .. } => panic!("a Preview answered as an Ask: {event:?}"),
                    _ => {}
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("no preview");
    }

    #[test]
    fn a_preview_describes_and_sends_nothing() {
        let (base, listener) = unreached();
        // No key is kept: a preview reads none.
        let (folder, mut backend, session) = connected();
        let file = folder.path().join("agents.sqlite3");
        let job = AskJob {
            text: "orders per customer".into(),
            log: Some(file.clone()),
            ..job(&base, &["books", "orders"])
        };
        backend.send(preview(session, 2, job));
        let (request, result) = previewed(&mut backend);
        assert_eq!(request, RequestId(2));
        let previewed = result.unwrap();
        assert_eq!(previewed.sent.tables, vec![table("books"), table("orders")]);
        assert_eq!(previewed.sent.columns.len(), 2);
        assert!(previewed.payload.contains("orders per customer"));
        assert!(previewed.payload.contains("table main.books"));
        assert!(previewed.payload.contains("table main.orders"));
        // The body as it would go, and the schema in it as the Ask's.
        let body: serde_json::Value = serde_json::from_str(&previewed.payload).unwrap();
        assert_eq!(body["system"][1]["text"], previewed.sent.text.as_str());
        assert!(!previewed.payload.contains(KEY));
        assert_unreached(&listener);
        // A preview is no request: no row of the log.
        assert!(!file.exists(), "a preview wrote to the agents' log");
        // Nothing else answers it.
        let late = answers(&mut backend, Duration::from_millis(200));
        assert!(late.is_empty(), "{late:?}");
    }

    /// The books table's columns as the session describes them.
    fn books_shape(
        backend: &mut Backend,
        session: SessionId,
    ) -> Vec<tabletist_access::notes::ShapeColumn> {
        backend.send(Command::Describe {
            session,
            request: RequestId(90),
            object: table("books"),
        });
        let deadline = Instant::now() + WAIT;
        while Instant::now() < deadline {
            if let Some(Event::Structure { result, .. }) = backend.wait(WAIT) {
                return result
                    .unwrap()
                    .columns
                    .iter()
                    .map(|column| tabletist_access::notes::ShapeColumn {
                        name: column.name.clone(),
                        kind: column.type_name.clone(),
                    })
                    .collect();
            }
        }
        panic!("books was not described");
    }

    /// The books table described for Ask with `words`, guidance on it,
    /// and one published query about stock, with one parameter.
    fn knowing(shape: Vec<tabletist_access::notes::ShapeColumn>, words: &str) -> Knowledge {
        use tabletist_access::notes::{GuidanceNote, Notes, Place, Said as Words, TableNote};
        let about = Place {
            schema: "main".into(),
            table: "books".into(),
            column: None,
            shape: shape.clone(),
        };
        Knowledge {
            notes: Notes {
                tables: vec![TableNote {
                    schema: "main".into(),
                    table: "books".into(),
                    text: Some(Words {
                        text: words.into(),
                        shape,
                    }),
                    columns: Vec::new(),
                }],
                guidance: vec![GuidanceNote {
                    title: "guide_title".into(),
                    text: "guide_words".into(),
                    about: vec![about],
                }],
            },
            published: vec![knowledge::Published {
                name: "stock_left".into(),
                title: "Books in stock".into(),
                description: "How many copies are left.".into(),
                parameters: vec![tabletist_access::contract::Parameter {
                    name: "at_least".into(),
                    kind: tabletist_access::contract::ParamType::Integer,
                    description: "param_words".into(),
                    nullable: false,
                    choices: None,
                }],
            }],
        }
    }

    #[test]
    fn a_preview_and_its_ask_send_the_same_body_with_the_persons_words() {
        let (url, server) = serve_once(ok(&said(ONE)), Duration::ZERO);
        let (folder, mut backend, session) = connected();
        keep_key(&mut backend);
        let shape = books_shape(&mut backend, session);
        let file = folder.path().join("agents.sqlite3");
        let job = AskJob {
            text: "books left in stock".into(),
            knowledge: Some(knowing(shape, "secret_words: one row per title.")),
            log: Some(file.clone()),
            ..job(&base(&url), &["books"])
        };
        backend.send(preview(session, 2, job.clone()));
        let (_, result) = previewed(&mut backend);
        let previewed = result.unwrap();
        assert_eq!(previewed.sent.knowledge.len(), 3, "{:?}", previewed.sent);
        // The notes are the first block of the person's message, whole:
        // the description, the guidance's words and the query's name and
        // contract; never among the instructions.
        let shown: serde_json::Value = serde_json::from_str(&previewed.payload).unwrap();
        let notes = shown["messages"][0]["content"][0]["text"].as_str().unwrap();
        let data: serde_json::Value = serde_json::from_str(
            notes
                .strip_prefix("<notes>\n")
                .and_then(|notes| notes.strip_suffix("\n</notes>"))
                .unwrap(),
        )
        .unwrap();
        assert_eq!(
            data,
            serde_json::json!({
                "descriptions": [{"table": "main.books", "text": "secret_words: one row per title."}],
                "guidance": [{"title": "guide_title", "text": "guide_words", "about": ["main.books"]}],
                "published_queries": [{
                    "name": "stock_left",
                    "title": "Books in stock",
                    "description": "How many copies are left.",
                    "parameters": [{"name": "at_least", "type": "integer", "description": "param_words", "nullable": false}]
                }]
            })
        );
        assert_eq!(shown["system"][2]["text"], knowledge::INSTRUCTIONS);
        assert!(!shown["system"].to_string().contains("secret_words"));
        backend.send(ask(session, 3, job));
        let (_, result) = answer(&mut backend);
        let answered = result.unwrap();
        assert_eq!(answered.sent, previewed.sent);
        let request = server.join().unwrap();
        let sent: serde_json::Value = serde_json::from_str(request.last().unwrap()).unwrap();
        let shown: serde_json::Value = serde_json::from_str(&previewed.payload).unwrap();
        // What "What is sent?" showed is the body that went, byte for
        // byte once read.
        assert_eq!(sent, shown);
        // The log counts the words that went and holds none of them.
        let rows = read_log(&file);
        let params: serde_json::Value =
            serde_json::from_str(rows[0].params.as_deref().unwrap()).unwrap();
        assert_eq!(params["knowledge"], 3);
        let row = format!("{:?}", rows[0]);
        for words in [
            "secret_words",
            "stock_left",
            "guide_",
            "param_words",
            "at_least",
        ] {
            assert!(!row.contains(words), "{row}");
        }
    }

    #[test]
    fn without_the_switch_nothing_of_the_persons_words_goes() {
        let (base, _listener) = unreached();
        let (_folder, mut backend, session) = connected();
        let job = AskJob {
            text: "books left in stock".into(),
            knowledge: None,
            ..job(&base, &["books"])
        };
        backend.send(preview(session, 2, job));
        let (_, result) = previewed(&mut backend);
        let previewed = result.unwrap();
        assert!(previewed.sent.knowledge.is_empty());
        let body: serde_json::Value = serde_json::from_str(&previewed.payload).unwrap();
        assert_eq!(body["system"].as_array().unwrap().len(), 2);
        assert!(body["messages"][0]["content"].is_string());
    }

    #[test]
    fn a_description_of_another_shape_or_a_masked_table_stays_back() {
        let (base, _listener) = unreached();
        let (_folder, mut backend, session) = connected();
        let mut shape = books_shape(&mut backend, session);
        let first = shape[0].name.clone();
        // Approved with one column fewer than it has now.
        shape.pop();
        let grown = AskJob {
            knowledge: Some(knowing(shape.clone(), "secret_words")),
            ..job(&base, &["books"])
        };
        backend.send(preview(session, 2, grown));
        let (_, result) = previewed(&mut backend);
        assert!(!result.unwrap().payload.contains("secret_words"));
        // The shape it has, but a column of it masked now.
        let shape = books_shape(&mut backend, session);
        let masked = tabletist_db::agent::ColumnName {
            schema: None,
            table: "books".into(),
            column: first,
        };
        let job = AskJob {
            knowledge: Some(knowing(shape, "secret_words")),
            sources: Sources::person(Tables::All, vec![masked]),
            ..job(&base, &["books"])
        };
        backend.send(preview(session, 3, job));
        let (_, result) = previewed(&mut backend);
        assert!(!result.unwrap().payload.contains("secret_words"));
    }

    /// The next `Sending` an Ask asks the window's word with.
    fn sending(backend: &mut Backend) -> RequestId {
        let deadline = Instant::now() + WAIT;
        while Instant::now() < deadline {
            for event in backend.poll() {
                match event {
                    Event::Assistant(AssistantEvent::Sending { request, .. }) => return request,
                    Event::Asked { .. } => panic!("answered before it asked: {event:?}"),
                    _ => {}
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("no Sending");
    }

    #[test]
    fn an_ask_that_confirms_goes_only_on_the_windows_word() {
        // A no: nothing reaches the provider, and the answer says why.
        let (base_url, listener) = unreached();
        let (_folder, mut backend, session) = connected();
        keep_key(&mut backend);
        let refused = AskJob {
            confirm: true,
            ..job(&base_url, &["books"])
        };
        backend.send(ask(session, 2, refused));
        assert_eq!(sending(&mut backend), RequestId(2));
        backend.send(Command::Assistant(AssistantCommand::Send {
            request: RequestId(2),
            go: false,
        }));
        let (_, result) = answer(&mut backend);
        assert_eq!(result, Err(AskFailure::Changed));
        assert_unreached(&listener);
        // A yes: it goes.
        let (url, server) = serve_once(ok(&said(ONE)), Duration::ZERO);
        let job = AskJob {
            confirm: true,
            ..job(&base(&url), &["books"])
        };
        backend.send(ask(session, 3, job));
        assert_eq!(sending(&mut backend), RequestId(3));
        backend.send(Command::Assistant(AssistantCommand::Send {
            request: RequestId(3),
            go: true,
        }));
        let (_, result) = answer(&mut backend);
        assert!(result.is_ok(), "{result:?}");
        server.join().unwrap();
    }

    #[test]
    fn an_ask_cancelled_while_it_waits_for_the_word_sends_nothing() {
        let (base_url, listener) = unreached();
        let (_folder, mut backend, session) = connected();
        keep_key(&mut backend);
        let job = AskJob {
            confirm: true,
            ..job(&base_url, &["books"])
        };
        backend.send(ask(session, 2, job));
        sending(&mut backend);
        backend.send(Command::Cancel {
            session,
            request: RequestId(2),
        });
        let (_, result) = answer(&mut backend);
        assert_eq!(result, Err(AskFailure::Cancelled));
        // A late yes finds nothing waiting.
        backend.send(Command::Assistant(AssistantCommand::Send {
            request: RequestId(2),
            go: true,
        }));
        assert!(answers(&mut backend, Duration::from_millis(200)).is_empty());
        assert_unreached(&listener);
    }

    #[test]
    fn a_preview_leaves_a_hidden_table_out_as_an_ask_does() {
        let (base, listener) = unreached();
        let (_folder, mut backend, session) = connected();
        let hides = Tables::AllExcept(vec!["customers".parse().unwrap()]);
        let job = AskJob {
            sources: Sources::person(hides, Vec::new()),
            ..job(&base, &["orders", "customers"])
        };
        backend.send(preview(session, 2, job));
        let (_, result) = previewed(&mut backend);
        let previewed = result.unwrap();
        assert_eq!(previewed.sent.tables, vec![table("orders")]);
        assert_eq!(previewed.sent.left_out, vec![table("customers")]);
        assert!(
            !previewed.payload.contains("customers"),
            "{}",
            previewed.payload
        );
        assert_unreached(&listener);
    }

    #[test]
    fn a_preview_on_a_session_that_is_not_connected_says_so() {
        let (base, listener) = unreached();
        let (folder, mut backend, _session) = connected();
        let file = folder.path().join("agents.sqlite3");
        let job = AskJob {
            log: Some(file.clone()),
            ..job(&base, &["books"])
        };
        backend.send(preview(SessionId(99), 2, job));
        let (request, result) = previewed(&mut backend);
        assert_eq!(request, RequestId(2));
        assert!(matches!(result, Err(AskFailure::Schema(_))), "{result:?}");
        assert_unreached(&listener);
        assert!(!file.exists(), "a preview wrote to the agents' log");
    }

    #[test]
    fn a_preview_stopped_in_the_queue_is_cancelled() {
        let (events, received) = mpsc::channel();
        let outbox = Outbox {
            events,
            waker: Waker::default(),
        };
        let command = || preview(SessionId(1), 2, job("http://127.0.0.1:1", &["books"]));
        crate::backend::skip(&outbox, command());
        crate::backend::fail(&outbox, command(), Error::ConnectionLost("gone".into()));
        let mut results = received.try_iter().map(|event| match event {
            Event::Previewed {
                session: SessionId(1),
                request: RequestId(2),
                result,
            } => result,
            other => panic!("not a Preview's answer: {other:?}"),
        });
        assert_eq!(results.next(), Some(Err(AskFailure::Cancelled)));
        let Some(Err(AskFailure::Schema(said))) = results.next() else {
            panic!("the lost session said nothing");
        };
        assert!(said.contains("gone"), "{said}");
        assert_eq!(results.next(), None);
    }

    #[test]
    fn a_preview_cancelled_in_the_queue_answers_cancelled_once() {
        let (base, listener) = unreached();
        let (folder, mut backend, session) = connected();
        let file = folder.path().join("agents.sqlite3");
        backend.send(Command::RunSql {
            session,
            request: RequestId(2),
            statements: tabletist_db::sql::statements(Dialect::Sqlite, ENDLESS),
            limit: 10,
            timeout: None,
            mode: tabletist_db::ScriptMode::ReadOnly,
        });
        let job = AskJob {
            log: Some(file.clone()),
            ..job(&base, &["books"])
        };
        backend.send(preview(session, 3, job));
        backend.send(Command::Cancel {
            session,
            request: RequestId(3),
        });
        // The script runs on until it is stopped too; SQLite ignores an
        // interrupt before the statement starts, so it is asked again.
        let mut previewed = Vec::new();
        let deadline = Instant::now() + WAIT;
        while previewed.is_empty() {
            assert!(Instant::now() < deadline, "the Preview never answered");
            backend.send(Command::Cancel {
                session,
                request: RequestId(2),
            });
            let until = Instant::now() + Duration::from_millis(200);
            while Instant::now() < until {
                for event in backend.poll() {
                    match event {
                        Event::Previewed {
                            request, result, ..
                        } => previewed.push((request, result)),
                        Event::Asked { .. } => panic!("a Preview answered as an Ask"),
                        _ => {}
                    }
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        // Nothing more comes after it.
        let until = Instant::now() + Duration::from_millis(200);
        while Instant::now() < until {
            for event in backend.poll() {
                if let Event::Previewed {
                    request, result, ..
                } = event
                {
                    previewed.push((request, result));
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(previewed.len(), 1, "{previewed:?}");
        assert_eq!(previewed[0].0, RequestId(3));
        assert_eq!(previewed[0].1, Err(AskFailure::Cancelled));
        assert_unreached(&listener);
        assert!(!file.exists(), "a preview wrote to the agents' log");
    }

    #[test]
    fn a_preview_prints_the_payloads_length_alone() {
        let event = Event::Previewed {
            session: SessionId(1),
            request: RequestId(7),
            result: Ok(Previewed {
                sent: Sent {
                    text: "table main.secret_one\n".into(),
                    ..Sent::default()
                },
                payload: "{\"secret_two\": 1}".into(),
            }),
        };
        let printed = format!("{event:?}");
        assert!(printed.contains("RequestId(7)"), "{printed}");
        assert!(!printed.contains("secret"), "{printed}");
    }

    #[test]
    fn the_model_is_told_the_dialect_and_mariadb_where_the_engine_is_one() {
        assert_eq!(told(Dialect::Postgres, "PostgreSQL"), "PostgreSQL");
        assert_eq!(told(Dialect::MySql, "MySQL"), "MySQL");
        assert_eq!(told(Dialect::MySql, "MariaDB"), "MariaDB");
        assert_eq!(told(Dialect::Sqlite, "SQLite"), "SQLite");
        assert_eq!(told(Dialect::BigQuery, "BigQuery"), "BigQuery");
        assert_eq!(told(Dialect::DuckDb, "Files"), "DuckDB");
        // Only a server that speaks MySQL's dialect can be a MariaDB.
        assert_eq!(told(Dialect::Postgres, "MariaDB"), "PostgreSQL");
    }

    #[test]
    fn an_ask_and_its_answer_print_without_their_texts() {
        let command = ask(
            SessionId(1),
            7,
            AskJob {
                from: KeyFrom::Command(vec!["op".into(), "read".into(), "secret_zero".into()]),
                script: "select secret_one from ledgers".into(),
                text: "secret_two per month".into(),
                ..job("http://127.0.0.1:1", &["secret_table"])
            },
        );
        let printed = format!("{command:?}");
        // What may be logged is still there.
        assert!(printed.contains("RequestId(7)"), "{printed}");
        assert!(printed.contains("claude-opus-5-5"), "{printed}");
        assert!(!printed.contains("secret"), "{printed}");
        assert!(!printed.contains("ledgers"), "{printed}");

        let event = Event::Asked {
            session: SessionId(1),
            request: RequestId(7),
            result: Ok(AskAnswered {
                answer: Answer {
                    sql: "select secret_three".into(),
                    says: "secret_four".into(),
                    assumed: vec![Assumed {
                        phrase: "secret_five".into(),
                        reading: "secret_six".into(),
                        guess: true,
                    }],
                    changes_data: false,
                    question: None,
                    used: Used::default(),
                },
                sent: Sent {
                    text: "table main.secret_seven\n".into(),
                    tables: vec![table("secret_seven")],
                    columns: vec![1],
                    names: 1,
                    left_out: vec![table("secret_eight")],
                    masked: vec!["secret_seven.secret_nine".into()],
                    knowledge: vec![crate::assistant::knowledge::Item {
                        told: crate::assistant::knowledge::Told::Guidance {
                            title: "secret_eleven".into(),
                        },
                        cut: false,
                    }],
                    knowledge_left: vec![crate::assistant::knowledge::Told::Published {
                        name: "secret_twelve".into(),
                        parameters: vec![("secret_thirteen".into(), "text".into())],
                    }],
                },
                took: Duration::from_millis(1_800),
            }),
        };
        let printed = format!("{event:?}");
        assert!(printed.contains("RequestId(7)"), "{printed}");
        assert!(printed.contains("1.8s"), "{printed}");
        assert!(!printed.contains("secret"), "{printed}");
    }
}
