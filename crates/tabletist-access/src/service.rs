//! The local access service: the sessions programs have open, and a
//! call's way from whichever protocol it came by, through the shared
//! operations, into the log. The command line's protocol is served here
//! ([`Service::serve_cli`]); MCP's by its adapter, through
//! [`Service::open_session`] and [`Service::call`].

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tabletist_db::Dialect;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{RwLock, broadcast, watch};
use tokio_util::sync::CancellationToken;

use crate::gateway::Gateway;
use crate::log::{Entry, Log};
use crate::refusal::Refused;
use crate::served::Served;
use crate::stop::{Stop, Why};
use crate::tracked::{
    self, Answered, HeldTo, Moved, Permit, Pins, Reference, Replay, Replayed, Sealer, Tracking,
    Withheld,
};
use crate::wire;

/// How a program is connected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transport {
    /// Through `tabletist mcp`, which an MCP client starts: the deprecated
    /// protocol. The log has kept its word, `stdio`, since the first
    /// release, and keeps it.
    Mcp,
    /// Through a command of `tabletist`'s own (`tabletist query`): one
    /// request, one answer. Which protocol a connection speaks says it, not
    /// who is at the other end.
    Cli,
    /// Through the standalone command line (`tabletist-cli`, `tabletist
    /// --standalone`): served in its own process from an operator's
    /// profile, with no app and no connection to one.
    Standalone,
    /// No program's: the person's own, in the app ([`Service::replay`]).
    /// It opens no session.
    App,
}

impl Transport {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Mcp => "stdio",
            Self::Cli => "cli",
            Self::Standalone => "standalone",
            Self::App => "app",
        }
    }

    /// Whether who is connected this way is served a connection of
    /// `dialect`: to one who is not, it is not there ([`crate::Served`]).
    /// The deprecated MCP server gets no engine that came after it was
    /// deprecated, and no standalone profile may name ClickHouse.
    pub fn serves(self, dialect: Dialect) -> bool {
        match (self, dialect) {
            (Self::Mcp | Self::Standalone, Dialect::ClickHouse) => false,
            (
                Self::Mcp | Self::Standalone,
                Dialect::Postgres
                | Dialect::MySql
                | Dialect::Sqlite
                | Dialect::BigQuery
                | Dialect::DuckDb,
            )
            | (
                Self::Cli | Self::App,
                Dialect::Postgres
                | Dialect::MySql
                | Dialect::Sqlite
                | Dialect::BigQuery
                | Dialect::DuckDb
                | Dialect::ClickHouse,
            ) => true,
        }
    }

    /// Whether it is served every dialect, so that there is nothing to
    /// look for: what [`Self::serves`] says of them all.
    pub(crate) fn serves_all(self) -> bool {
        match self {
            Self::Mcp | Self::Standalone => false,
            Self::Cli | Self::App => true,
        }
    }
}

/// What a command-line session's agent is called in the log: a label for
/// how the calls came, never who made them.
pub const CLI_AGENT: &str = "tabletist CLI";

/// What the log calls the agent of a replay: the app, for the person.
pub const APP_AGENT: &str = "Tabletist";

/// A replay's name in the log.
pub const REPLAY: &str = "replay";

/// How long the command line is given to send its request once its
/// connection is taken.
const REQUEST_TIME: Duration = Duration::from_secs(10);

/// Where a session comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Origin {
    pub transport: Transport,
    /// What the agent is working on, for the person to tell two sessions
    /// apart: the name of the directory it was started in.
    pub project: Option<String>,
}

/// The name of a session's project: the last part of the directory the
/// agent started in, without control characters, at most 64 characters.
pub fn project(cwd: &str) -> Option<String> {
    let last = std::path::Path::new(cwd).file_name()?.to_string_lossy();
    // Nothing that moves the cursor, turns the line around or cannot be
    // seen, as an agent's own name (`tabletist_access`'s `label`).
    let unseen = |c: char| {
        c.is_control()
            || matches!(
                c,
                '\u{200B}'..='\u{200F}'
                    | '\u{2028}'..='\u{202E}'
                    | '\u{2060}'..='\u{2069}'
                    | '\u{FEFF}'
            )
    };
    let name: String = last.chars().filter(|c| !unseen(*c)).take(64).collect();
    (!name.is_empty()).then_some(name)
}

/// A session as the app shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionInfo {
    pub id: String,
    /// What the client calls itself, once it has said. A label, not an
    /// identity: a client may call itself anything.
    pub agent: Option<String>,
    pub project: Option<String>,
    pub transport: Transport,
    pub connected_at: SystemTime,
    pub calls: u64,
    /// The connections its calls have named, by id, the one it named last
    /// at the end: where it works, and where it works now.
    pub connections: Vec<String>,
    /// When its last call came, once it has made one.
    pub last_call_at: Option<SystemTime>,
}

/// A call, as the app shows it as it ends: what the log keeps of it but
/// its values, with its statement cut to its start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    /// When it arrived.
    pub at: SystemTime,
    pub session: String,
    /// What the client calls itself, as the log has it.
    pub agent: String,
    /// The id of the connection it named, where it named one an agent may
    /// see.
    pub connection: Option<String>,
    pub tool: String,
    /// Whether it brought a statement: one that ran, or that was refused.
    pub statement: bool,
    /// Its place in the log ([`crate::Logged::id`]), where the log took it.
    pub logged: Option<i64>,
    /// What it asked: the statement, or the tables, on one line and cut
    /// to [`CALL_CHARS`] characters.
    pub request: Option<String>,
    /// As the log has it: `ok`, `refused`, `error`, `timeout`,
    /// `cancelled` or `stopped`.
    pub result: String,
    /// The refusal's sentence, as the log keeps it.
    pub message: Option<String>,
    /// The rows the agent was sent, or the tables it was described.
    pub rows: Option<u64>,
    pub columns: Option<u64>,
    pub took: Duration,
}

/// The most characters of a call's request [`Service::calls`] tells.
pub const CALL_CHARS: usize = 200;

/// How many calls [`Service::calls`] holds for a receiver that is behind.
const CALLS_HELD: usize = 256;

/// `text` on one line, its runs of white space one space, and cut to
/// [`CALL_CHARS`] characters.
fn one_line(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(CALL_CHARS) {
        Some((end, _)) => format!("{}…", &line[..end]),
        None => line,
    }
}

/// What stands for an agent's name until it has given one.
const UNNAMED: &str = "unknown";

/// The most characters of a name a client gives itself.
const MAX_AGENT_CHARS: usize = 64;

/// How long a session that was stopped is left to send the answers of the
/// calls it was stopped in, before its transport is closed.
const LAST_ANSWERS: Duration = Duration::from_secs(5);

/// The most calls of one session that run at once. One more is refused,
/// so that a client cannot have the server hold calls without end.
pub const MAX_CALLS_AT_ONCE: usize = 16;

/// The most bytes of one message from a client: a command line's request,
/// and each of an MCP client's messages. A statement is at most a tenth
/// of it.
pub const MAX_MESSAGE_BYTES: usize = 1_000_000;

/// What a call was about and what came of it, for the log. Never a row's
/// value.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Note {
    /// The id and the name of the connection the call named, once it was
    /// found.
    pub connection: Option<(String, String)>,
    pub sql: Option<String>,
    /// The values, as JSON: as they came, or their start and their length.
    pub params: Option<String>,
    /// What else it asked: the tables to describe, the words to search.
    pub request: Option<String>,
    pub ran_as: Option<&'static str>,
    pub rows: Option<u64>,
    /// The statement's rows, where the answer holds them all.
    pub matched: Option<u64>,
    pub columns: Option<u64>,
    /// The answer's masked columns, by name, as a JSON list.
    pub masked: Option<String>,
    pub took: Option<Duration>,
    /// Whether the call is tracked: asked of a read, which then says what
    /// it ran against.
    pub tracked: bool,
    /// What a tracked read that answered ran against.
    pub pins: Option<Pins>,
    /// What a replay is held to, where the call is one: a read that would
    /// not be is refused before it runs, and `moved` says why.
    pub held: Option<HeldTo>,
    pub moved: Option<Moved>,
    /// The Redis grant the answer was read under: the answer is given only
    /// while it holds. Not kept in the log.
    pub redis: Option<crate::keys::RedisListed>,
}

impl Note {
    /// Refuses a replay that found `listed` where the call it runs again
    /// was answered elsewhere. Asked of every read, before it opens
    /// anything.
    pub(crate) fn holds(&mut self, listed: &crate::Listed) -> Result<(), Refused> {
        let Some(held) = &self.held else {
            return Ok(());
        };
        if listed.id == held.connection && listed.target.as_ref() == Some(&held.target) {
            return Ok(());
        }
        self.moved = Some(Moved::Target);
        Err(Refused::changed(&listed.name))
    }
}

/// What a call's work came to: its answer or its refusal, and what the
/// log keeps of it.
#[derive(Debug)]
pub struct Done<T> {
    pub answer: Result<T, Refused>,
    pub note: Note,
}

/// One program's session, while it is open.
#[derive(Debug)]
pub struct Live {
    id: String,
    origin: Origin,
    agent: OnceLock<String>,
    connected_at: SystemTime,
    calls: AtomicU64,
    /// Ended when the person stops the session or the service, or when
    /// the client is gone. Every call's stop is a child of it.
    pub stop: Stop,
    /// Held shared by each call from its start to its entry in the log.
    in_flight: RwLock<()>,
    /// How many calls are running.
    running: AtomicUsize,
    /// The connections its calls named, and when the last one came.
    used: Mutex<Used>,
    /// The server's, told of each change to the session.
    changed: Arc<watch::Sender<()>>,
}

/// Where a session has worked, and when it last did.
#[derive(Debug, Default)]
struct Used {
    connections: Vec<String>,
    last_call_at: Option<SystemTime>,
}

impl Live {
    /// Names the agent, by the first name its client gives: its title, or
    /// its name where the title is nothing a person could read.
    pub fn name_agent(&self, title: Option<&str>, name: &str) {
        let label = title
            .map(label)
            .filter(|label| !label.is_empty())
            .unwrap_or_else(|| label(name));
        if !label.is_empty() && self.agent.set(label).is_ok() {
            self.changed.send_replace(());
        }
    }

    /// Waits until no call of the session is in flight, for five seconds
    /// at most.
    pub async fn settled(&self) {
        let _ = tokio::time::timeout(LAST_ANSWERS, self.in_flight.write()).await;
    }

    fn info(&self) -> SessionInfo {
        let used = self.used.lock().unwrap_or_else(PoisonError::into_inner);
        SessionInfo {
            id: self.id.clone(),
            agent: self.agent.get().cloned(),
            project: self.origin.project.clone(),
            transport: self.origin.transport,
            connected_at: self.connected_at,
            calls: self.calls.load(Ordering::Relaxed),
            connections: used.connections.clone(),
            last_call_at: used.last_call_at,
        }
    }

    /// Notes a call that came at `at`, and the connection it named, which
    /// goes to the end of those it has named. A call that ends after a
    /// later one takes back neither the time nor the end: the later one
    /// named where the session works now.
    fn called(&self, at: SystemTime, connection: Option<&str>) {
        let mut used = self.used.lock().unwrap_or_else(PoisonError::into_inner);
        let latest = used.last_call_at.is_none_or(|last| at >= last);
        used.last_call_at = used.last_call_at.max(Some(at));
        if let Some(id) = connection {
            let named = used.connections.iter().any(|named| named == id);
            if latest {
                used.connections.retain(|named| named != id);
                used.connections.push(id.to_owned());
            } else if !named {
                // Where it worked before, which is not where it works now.
                used.connections.insert(0, id.to_owned());
            }
        }
        drop(used);
        self.changed.send_replace(());
    }
}

/// A name a client gives itself, as a label a person reads: nothing that
/// moves the cursor, turns the line around or cannot be seen, and of a fit
/// length.
fn label(name: &str) -> String {
    let unseen = |c: char| {
        c.is_control()
            || matches!(
                c,
                '\u{200B}'..='\u{200F}'
                    | '\u{2028}'..='\u{202E}'
                    | '\u{2060}'..='\u{2069}'
                    | '\u{FEFF}'
            )
    };
    let label: String = name
        .chars()
        .filter(|c| !unseen(*c))
        .take(MAX_AGENT_CHARS)
        .collect();
    label.trim().to_owned()
}

/// A session among the open ones, until this is dropped: when its serving
/// ends, and also when whoever served it gave up half way.
pub struct SessionGuard<G: Gateway> {
    server: Service<G>,
    live: Arc<Live>,
}

impl<G: Gateway> SessionGuard<G> {
    /// The session.
    pub fn live(&self) -> &Arc<Live> {
        &self.live
    }

    /// Ends the session once every call of it is in the log: what its
    /// adapter does when its client is gone.
    pub async fn close(self) {
        // Nobody is there to read an answer now.
        self.live.stop.end(Why::Client);
        let _ = self.live.in_flight.write().await;
    }
}

impl<G: Gateway> Drop for SessionGuard<G> {
    fn drop(&mut self) {
        // Nobody is there to read an answer now.
        self.live.stop.end(Why::Client);
        self.server
            .sessions()
            .retain(|open| !Arc::ptr_eq(open, &self.live));
        self.server.inner.changed.send_replace(());
    }
}

/// One more call running, until this is dropped.
struct Running<'a>(&'a AtomicUsize);

impl<'a> Running<'a> {
    /// Counts a call in, and says how many were running before it.
    fn count(running: &'a AtomicUsize) -> (Self, usize) {
        let before = running.fetch_add(1, Ordering::SeqCst);
        (Self(running), before)
    }
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// A call that has begun: when it came, and its place among the session's
/// calls until it is in the log.
struct Begun<'a> {
    arrived: SystemTime,
    started: Instant,
    /// How many of the session's calls were running before it.
    before: usize,
    _in_flight: tokio::sync::RwLockReadGuard<'a, ()>,
    _running: Running<'a>,
}

/// What a call is, as it comes.
#[derive(Clone, Copy)]
struct Named<'a> {
    /// Its name in the log.
    operation: &'a str,
    /// The name of the connection it names.
    connection: Option<&'a str>,
    /// What its caller asked the log to keep it under.
    tracked: Option<&'a wire::TrackedAsked>,
    /// The call it runs again, where it is a replay.
    replays: Option<&'a Reference>,
}

/// What the log has of a call that ended.
struct Recorded {
    /// Of a tracked call, what its caller is told.
    told: Option<wire::CallTold>,
    logged: bool,
}

/// How a call ended, for the log: its answer's size, or its refusal.
enum Ended<'a> {
    Answered(usize),
    Refused(&'a Refused),
}

/// The local access service. A clone is the same service.
///
/// Nothing in it listens: whoever has a transport a program is on the
/// other end of hands it to [`Service::serve_cli`], or to an adapter of
/// another protocol.
pub struct Service<G: Gateway> {
    inner: Arc<Inner<G>>,
}

impl<G: Gateway> Clone for Service<G> {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
        }
    }
}

struct Inner<G> {
    gateway: Arc<G>,
    log: Log,
    /// What seals a tracked call for a replay: none where nothing replays.
    sealer: Option<Arc<dyn Sealer>>,
    version: String,
    sessions: Mutex<Vec<Arc<Live>>>,
    /// Ended by [`Service::stop`]. Every session's stop is a child of it.
    stop: Stop,
    /// Sent to when a session opens or ends, names its agent, or makes a
    /// call: what [`Service::open_sessions`] says has changed.
    changed: Arc<watch::Sender<()>>,
    /// Each call, as it ends.
    calls: broadcast::Sender<Call>,
    /// How many replays are running: calls of no session.
    replaying: AtomicUsize,
}

impl<G: Gateway> Service<G> {
    /// A service over `gateway` that writes its calls to `log`. `version`
    /// is the app's, which a client is told.
    pub fn new(gateway: G, log: Log, version: impl Into<String>) -> Self {
        Self::build(gateway, log, version.into(), None)
    }

    /// [`Service::new`], with what seals the tracked calls that answered,
    /// so that the person can run them again.
    pub fn with_sealer(
        gateway: G,
        log: Log,
        version: impl Into<String>,
        sealer: Arc<dyn Sealer>,
    ) -> Self {
        Self::build(gateway, log, version.into(), Some(sealer))
    }

    fn build(gateway: G, log: Log, version: String, sealer: Option<Arc<dyn Sealer>>) -> Self {
        Self {
            inner: Arc::new(Inner {
                gateway: Arc::new(gateway),
                log,
                sealer,
                version,
                sessions: Mutex::default(),
                stop: Stop::new(),
                changed: Arc::new(watch::Sender::new(())),
                calls: broadcast::Sender::new(CALLS_HELD),
                replaying: AtomicUsize::new(0),
            }),
        }
    }

    /// Serves one command line on `io`: reads its request, a line of
    /// [`wire::Request`], answers it with a line of [`wire::Response`], and
    /// closes. The command line's end, or any byte more from it, stops the
    /// call, as an MCP client's end does. It returns when the call is in
    /// the log.
    pub async fn serve_cli<T>(&self, io: T, origin: Origin)
    where
        T: AsyncRead + AsyncWrite + Send + Unpin + 'static,
    {
        self.serve_cli_at(io, origin, 2).await;
    }

    /// [`Service::serve_cli`] for a command line that said, in its
    /// greeting, it speaks revision `revision` of the protocol
    /// ([`wire::REVISION`]): from [`wire::OPERATIONS_REVISION`] on it may
    /// list and run published queries ([`crate::requests::run`]).
    pub async fn serve_cli_at<T>(&self, io: T, origin: Origin, revision: u32)
    where
        T: AsyncRead + AsyncWrite + Send + Unpin + 'static,
    {
        let open = self.open_session(origin, Some(CLI_AGENT));
        let live = open.live().clone();
        let (reader, mut writer) = tokio::io::split(io);
        let mut reader = tokio::io::BufReader::new(reader);
        let read = tokio::select! {
            biased;
            () = live.stop.ended() => None,
            read = tokio::time::timeout(REQUEST_TIME, read_line(&mut reader)) => Some(read),
        };
        let response = match read {
            // Stopped, or gone, before it asked: nothing to answer.
            None | Some(Ok(Ok(None))) => None,
            Some(Ok(Ok(Some(line)))) => match wire::read_request(&line) {
                Ok(request) => {
                    // Its end, or anything more it sends, is that it is gone.
                    let gone = CancellationToken::new();
                    // Boxed, as an MCP session is: the call's future is
                    // deep, too deep to lay out on a thread's stack.
                    let mut call = Box::pin(self.respond(&live, &request, revision, &gone));
                    let mut more = [0u8; 1];
                    let response = tokio::select! {
                        response = &mut call => response,
                        _ = reader.read(&mut more) => {
                            gone.cancel();
                            call.await
                        }
                    };
                    Some(response)
                }
                // Its words go nowhere: anything may send them.
                Err(_) => Some(wire::Response::Refused {
                    code: crate::refusal::code::INVALID_ARGUMENTS.to_owned(),
                    message: "Tabletist could not read the command's request. Run the same \
                              version of tabletist as the app."
                        .to_owned(),
                }),
            },
            Some(_) => None,
        };
        if let Some(response) = response {
            let mut line = serde_json::to_vec(&response).unwrap_or_default();
            line.push(b'\n');
            // Nobody may be reading, and a command that reads nothing must
            // not hold the session open: the answer is given its time, and
            // let go of with the stream after it. The call is in the log
            // already.
            let sent = async {
                writer.write_all(&line).await?;
                writer.flush().await?;
                writer.shutdown().await
            };
            let _ = tokio::time::timeout(LAST_ANSWERS, sent).await;
        }
        open.close().await;
    }

    /// Answers one request of a command line's, in this process: a session
    /// of `origin` is opened for it, it is answered as
    /// [`Self::serve_cli_at`] answers the line it reads, and the session is
    /// closed. `cancelled` is the command's own stop, Ctrl+C: the call ends
    /// as when a client goes away, with the database told to stop, and is
    /// in the log. The standalone command line asks this way; nothing
    /// listens and nothing is read from a stream.
    pub async fn serve_request(
        &self,
        origin: Origin,
        revision: u32,
        request: &wire::Request,
        cancelled: &CancellationToken,
    ) -> wire::Response {
        let open = self.open_session(origin, Some(CLI_AGENT));
        let live = open.live().clone();
        // Boxed, as a call read from a stream is: its future is deep.
        let response = Box::pin(self.respond(&live, request, revision, cancelled)).await;
        open.close().await;
        response
    }

    /// The answer to a command line's `request` in `live`, a session of
    /// `revision`.
    async fn respond(
        &self,
        live: &Arc<Live>,
        request: &wire::Request,
        revision: u32,
        cancelled: &CancellationToken,
    ) -> wire::Response {
        let gateway = self.served(live);
        // An older session is told of no Redis connection, nor how many.
        let redis = match revision >= wire::KEYS_REVISION {
            true => gateway.redis().len(),
            false => 0,
        };
        match request {
            // Asks no database and reads nothing of one: not a call, and not
            // in the log.
            // What a client of this revision cannot send is a line it did
            // not send: refused as one that does not read, whatever the two
            // numbers.
            request if request.revision() > revision => {
                let refused = crate::requests::unreadable();
                wire::Response::Refused {
                    code: refused.code.to_owned(),
                    message: refused.message,
                }
            }
            // The connections the session may use: from revision 3, those
            // that offer only their published queries too. An older session
            // is told what it was told before.
            // It is not admitted as a call is: it says how things are, and
            // must not make a service look again at what was approved.
            wire::Request::Status => wire::Response::Status {
                version: self.version().to_owned(),
                connections: gateway.connections().len()
                    + match revision >= wire::OPERATIONS_REVISION {
                        true => gateway
                            .offered()
                            .iter()
                            .filter(|offered| offered.level == crate::Level::Published)
                            .count(),
                        false => 0,
                    }
                    + redis,
                proposals: match revision >= wire::PROPOSALS_REVISION {
                    true => Some(gateway.proposable()),
                    false => None,
                },
                redis: (redis > 0).then_some(redis),
            },
            request => {
                let (response, told) = self.cli_call(live, request, revision, cancelled).await;
                // Looked at once, for the answer and for what the log has of
                // it: a stop between two looks would tell of the call beside
                // the refusal.
                let stopped = live.stop.why() == Some(Why::Stopped);
                said(stopped, response, told)
            }
        }
    }

    /// A new session, among the open ones until the guard is dropped.
    /// `agent` names it now, where its protocol says who it is.
    pub fn open_session(&self, origin: Origin, agent: Option<&str>) -> SessionGuard<G> {
        let named = OnceLock::new();
        if let Some(agent) = agent {
            let _ = named.set(agent.to_owned());
        }
        let live = Arc::new(self.live(origin, named));
        self.sessions().push(live.clone());
        self.inner.changed.send_replace(());
        SessionGuard {
            server: self.clone(),
            live,
        }
    }

    fn live(&self, origin: Origin, agent: OnceLock<String>) -> Live {
        Live {
            id: uuid::Uuid::new_v4().to_string(),
            origin,
            agent,
            connected_at: SystemTime::now(),
            calls: AtomicU64::new(0),
            stop: self.inner.stop.child(),
            in_flight: RwLock::new(()),
            running: AtomicUsize::new(0),
            used: Mutex::default(),
            changed: Arc::clone(&self.inner.changed),
        }
    }

    /// Runs a call of the log again, for the person: through what a
    /// command line's own request goes through, with what programs may
    /// read now, and held to where the call was answered. `cancelled` is
    /// the person's cancel.
    ///
    /// It is a call of no session: no program is connected for it. The log
    /// has it by the call's reference, with how it ended and its counts,
    /// and never with its statement or a value of it.
    pub async fn replay(&self, replay: &Replay, cancelled: &CancellationToken) -> Replayed {
        let origin = Origin {
            transport: Transport::App,
            project: None,
        };
        let live = self.live(origin, OnceLock::from(APP_AGENT.to_owned()));
        let (_running, _) = Running::count(&self.inner.replaying);
        let named = Named {
            operation: REPLAY,
            connection: replay.request.connection(),
            tracked: None,
            replays: Some(&replay.reference),
        };
        let mut moved = None;
        let size =
            |response: &wire::Response| serde_json::to_vec(response).map_or(0, |line| line.len());
        let called = self
            .call_as(&live, named, cancelled, size, async |gateway, stop| {
                let (answer, note) =
                    crate::requests::replay(gateway, &stop, &replay.request, &replay.held).await;
                moved = note.moved;
                Ok::<_, std::convert::Infallible>(Done { answer, note })
            })
            .await;
        match called {
            Ok((answer, recorded)) => Replayed {
                answer,
                moved,
                logged: recorded.logged,
            },
            Err(never) => match never {},
        }
    }

    /// Told when what [`Service::open_sessions`] says has changed: a
    /// session opened or ended, its agent was named, or it made a call.
    pub fn changes(&self) -> watch::Receiver<()> {
        self.inner.changed.subscribe()
    }

    /// Told of each call as it ends, once it is in the log. A receiver
    /// that falls more than a few hundred calls behind loses the oldest.
    pub fn calls(&self) -> broadcast::Receiver<Call> {
        self.inner.calls.subscribe()
    }

    /// The sessions that are open, the oldest first.
    pub fn open_sessions(&self) -> Vec<SessionInfo> {
        self.sessions().iter().map(|live| live.info()).collect()
    }

    /// How many calls are running now, whichever session's, and replays,
    /// which are no session's.
    pub fn calls_running(&self) -> usize {
        let sessions: usize = self
            .sessions()
            .iter()
            .map(|live| live.running.load(Ordering::SeqCst))
            .sum();
        sessions + self.inner.replaying.load(Ordering::SeqCst)
    }

    /// Stops one session: each of its calls answers `server_stopped`, and
    /// its transport is closed. Says whether there was such a session.
    pub fn stop_session(&self, id: &str) -> bool {
        let live = self.sessions().iter().find(|live| live.id == id).cloned();
        match live {
            Some(live) => {
                live.stop.end(Why::Stopped);
                true
            }
            None => false,
        }
    }

    /// Stops every session, for good: a server that was stopped serves
    /// nobody again.
    pub fn stop(&self) {
        self.inner.stop.end(Why::Stopped);
    }

    /// The app's version, which a client is told.
    pub fn version(&self) -> &str {
        &self.inner.version
    }

    fn sessions(&self) -> std::sync::MutexGuard<'_, Vec<Arc<Live>>> {
        self.inner
            .sessions
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Notes the connection a command-line call names where it is offered
    /// for its published queries only, which [`Service::call`] knows of
    /// none of: a session of revision 3 uses it, and a run that takes
    /// seconds is there the while. An MCP session and an older command
    /// line are never told of one.
    fn published_named(&self, live: &Live, connection: Option<&str>) {
        let gateway = &self.served(live);
        let Some(name) = connection else { return };
        if gateway
            .connections()
            .iter()
            .any(|listed| listed.name == name)
        {
            return;
        }
        if let Some(offered) = crate::published::published_only(gateway, name) {
            live.called(SystemTime::now(), Some(&offered.listed.id));
        }
    }

    /// [`Self::published_named`], for a Redis connection whose keys a
    /// session of revision 5 may read.
    fn redis_named(&self, live: &Live, connection: Option<&str>) {
        let named = connection.and_then(|name| crate::keys::named(&self.served(live), name));
        if let Some(listed) = named {
            live.called(SystemTime::now(), Some(&listed.id));
        }
    }

    /// The gateway as `live` may use it: nothing of a session's asks the
    /// other.
    fn served(&self, live: &Live) -> Served<G> {
        Served::new(Arc::clone(&self.inner.gateway), live.origin.transport)
    }

    /// Counts a call of `live`'s in, and notes the connection it names.
    async fn begin<'a>(&self, live: &'a Live, connection: Option<&str>) -> Begun<'a> {
        let arrived = SystemTime::now();
        let started = Instant::now();
        let in_flight = live.in_flight.read().await;
        let (running, before) = Running::count(&live.running);
        // The session works where the call names, from the moment it comes:
        // a call that runs for seconds is there the while.
        let named = connection.and_then(|name| {
            self.served(live)
                .connections()
                .into_iter()
                .find(|listed| listed.name == name)
                .map(|listed| listed.id)
        });
        live.called(arrived, named.as_deref());
        Begun {
            arrived,
            started,
            before,
            _in_flight: in_flight,
            _running: running,
        }
    }

    /// Runs `work` with a stop of its own, which `cancelled` ends: the
    /// client's cancel of this call, or its end.
    async fn guarded<T>(
        stop: &Stop,
        cancelled: &CancellationToken,
        work: impl std::future::Future<Output = T>,
    ) -> T {
        tokio::pin!(work);
        tokio::select! {
            done = &mut work => done,
            () = cancelled.cancelled() => {
                stop.end(Why::Client);
                work.await
            }
        }
    }

    /// Runs one call of `live`'s and writes it to the log: `operation` is
    /// its name there, `connection` the name of the connection it names,
    /// and `cancelled` the client's own cancel of this call. `work` does
    /// it, with the call's stop; `size` measures its answer for the log.
    ///
    /// A session that was stopped, or that runs as many calls as it may,
    /// is refused before `work` begins. What `work` answers as `E` is no
    /// call (an MCP client's call of no tool, say): it is handed back, and
    /// the log has no entry of it.
    pub async fn call<T, E>(
        &self,
        live: &Live,
        operation: &str,
        connection: Option<&str>,
        cancelled: &CancellationToken,
        size: impl Fn(&T) -> usize,
        work: impl AsyncFnOnce(&Served<G>, Stop) -> Result<Done<T>, E>,
    ) -> Result<Result<T, Refused>, E> {
        let named = Named {
            operation,
            connection,
            tracked: None,
            replays: None,
        };
        let (answer, _) = self.call_as(live, named, cancelled, size, work).await?;
        Ok(answer)
    }

    /// [`Service::call`], and what the log has of it.
    async fn call_as<T, E>(
        &self,
        live: &Live,
        named: Named<'_>,
        cancelled: &CancellationToken,
        size: impl Fn(&T) -> usize,
        work: impl AsyncFnOnce(&Served<G>, Stop) -> Result<Done<T>, E>,
    ) -> Result<(Result<T, Refused>, Recorded), E> {
        let begun = self.begin(live, named.connection).await;
        let stop = live.stop.child();
        let refuse = |refused: Refused| Done {
            answer: Err(refused),
            note: Note::default(),
        };
        let done = match live.stop.why() {
            // A session that was stopped is given nothing more.
            Some(why) => refuse(Refused::session_ended(why)),
            None if begun.before >= MAX_CALLS_AT_ONCE => refuse(Refused::too_many_calls()),
            None => {
                // Boxed: the work's future holds a connect of every
                // engine, and inline it would make each session's that
                // much larger.
                let served = self.served(live);
                let work = Box::pin(async {
                    if !served.admit().await {
                        return Ok(refuse(Refused::session_ended(Why::Stopped)));
                    }
                    work(&served, stop.clone()).await
                });
                Self::guarded(&stop, cancelled, work).await?
            }
        };
        let Done { answer, note } = done;
        let ended = match &answer {
            Ok(answer) => Ended::Answered(size(answer)),
            Err(refused) => Ended::Refused(refused),
        };
        let recorded = self.record(live, begun, named, note, ended).await;
        Ok((answer, recorded))
    }

    /// Runs one command-line request of `live`'s and writes it to the log.
    /// `cancelled` is the command line's end. A tracked one is the request
    /// inside it, run and logged as it would be on its own, and then what
    /// the log has of it.
    async fn cli_call(
        &self,
        live: &Live,
        request: &wire::Request,
        revision: u32,
        cancelled: &CancellationToken,
    ) -> (wire::Response, Option<wire::CallTold>) {
        let (request, tracked) = match request {
            wire::Request::Tracked(asked) => (&*asked.request, Some(asked)),
            request => (request, None),
        };
        let size =
            |response: &wire::Response| serde_json::to_vec(response).map_or(0, |line| line.len());
        if revision >= wire::OPERATIONS_REVISION {
            self.published_named(live, request.connection());
        }
        if revision >= wire::KEYS_REVISION {
            self.redis_named(live, request.connection());
        }
        // Who a proposal is by: the session, and what its client called
        // itself, which is a label, not an identity.
        let by = crate::proposals::By::Program {
            session: live.id.clone(),
            agent: live.agent.get().map_or(UNNAMED, String::as_str).to_owned(),
            project: live.origin.project.clone(),
            transport: live.origin.transport.as_str().to_owned(),
        };
        let mut under = None;
        let called = self
            .call_as(
                live,
                Named {
                    operation: request.operation(),
                    connection: request.connection(),
                    tracked,
                    replays: None,
                },
                cancelled,
                size,
                async |gateway, stop| {
                    let (answer, mut note) = crate::requests::run_by(
                        gateway,
                        &stop,
                        request,
                        revision,
                        &by,
                        tracked.is_some(),
                    )
                    .await;
                    under = note.redis.take();
                    Ok::<_, std::convert::Infallible>(Done { answer, note })
                },
            )
            .await;
        // The call is in the log by now, and that may have waited for the
        // disk: what was granted when it was read may have been taken back
        // meanwhile. The log has the read, which was made; the caller gets
        // none of it.
        let withdrawn =
            under.and_then(|listed| crate::keys::withdrawn(&*self.inner.gateway, &listed));
        let called = match (called, withdrawn) {
            (Ok((Ok(_), recorded)), Some(refused)) => Ok((Err(refused), recorded)),
            (called, _) => called,
        };
        match called {
            Ok((Ok(response), recorded)) => (response, recorded.told),
            Ok((Err(refused), recorded)) => {
                let refused = wire::Response::Refused {
                    code: refused.code.to_owned(),
                    message: refused.message,
                };
                (refused, recorded.told)
            }
            Err(never) => match never {},
        }
    }

    /// Gives a tracked call's `entry` its reference and its label, and,
    /// where it answered, what a replay of it needs, or why that is not
    /// kept. Nothing where the log's file cannot keep them: the call is
    /// written all the same. What it says is what a published run's values
    /// are kept by, for the log to look at as it commits them.
    async fn track(
        &self,
        entry: &mut Entry,
        asked: &wire::TrackedAsked,
        pins: Option<Pins>,
    ) -> Option<Permit> {
        if !self.inner.log.tracks() {
            return None;
        }
        entry.tracking = Tracking {
            // A call that names no connection its caller may use is no
            // call of any: it is in the log, and nothing points to it.
            reference: entry
                .connection_id
                .is_some()
                .then(|| Reference::new().as_str().to_owned()),
            investigation: asked
                .investigation
                .as_ref()
                .map(|label| label.as_str().to_owned()),
            replay: None,
            seal: None,
        };
        let pins = pins.filter(|_| entry.result == "ok")?;
        // Written cut, as an object, where they were more than the log
        // keeps.
        let cut = entry
            .params
            .as_deref()
            .is_some_and(|params| !params.starts_with('['));
        let sealed = match (&self.inner.sealer, &pins) {
            _ if pins.values.is_some() && !asked.reference => Err(Withheld::NotAsked),
            _ if cut => Err(Withheld::Cut),
            (_, Pins { target: None, .. }) => Err(Withheld::Target),
            (_, Pins { schema: None, .. }) => Err(Withheld::Schema),
            (None, _) => Err(Withheld::NoKey),
            (Some(sealer), _) => sealer.seal(Answered::new(entry, &pins)).await,
        };
        match sealed {
            Ok(sealed) => {
                entry.tracking.replay = Some(sealed.replay);
                entry.tracking.seal = Some(sealed.seal);
                sealed.permit
            }
            Err(why) => {
                entry.tracking.replay = Some(tracked::withheld(why));
                None
            }
        }
    }

    /// Writes a call that ended to the log, and tells who listens. Of a
    /// tracked one it says what the log now has, once it has it.
    async fn record(
        &self,
        live: &Live,
        begun: Begun<'_>,
        named: Named<'_>,
        mut note: Note,
        ended: Ended<'_>,
    ) -> Recorded {
        let name = named.operation;
        live.calls.fetch_add(1, Ordering::Relaxed);
        let used = note.connection.as_ref().map(|(id, _)| id.as_str());
        live.called(begun.arrived, used);
        let took = note.took.unwrap_or_else(|| begun.started.elapsed());
        let (result, code, message, bytes) = match ended {
            Ended::Answered(bytes) => ("ok", None, None, Some(bytes)),
            Ended::Refused(refused) => (
                refused.result(),
                Some(refused.code),
                Some(refused.for_the_log().to_owned()),
                None,
            ),
        };
        log::info!(
            "agent call: {name} {result}{} in {} ms",
            code.map(|code| format!(" ({code})")).unwrap_or_default(),
            took.as_millis()
        );
        // A replay is logged by the call it runs again: the statement, its
        // values, its columns' names and what a database said of them are
        // there already, under that call's seal.
        let message = message.filter(|_| named.replays.is_none());
        if let Some(reference) = named.replays {
            note.sql = None;
            note.params = None;
            note.masked = None;
            note.request = Some(serde_json::json!({ "reference": reference }).to_string());
        }
        let (connection_id, connection) = note.connection.unzip();
        let agent = live.agent.get().map_or(UNNAMED, String::as_str).to_owned();
        let mut call = Call {
            at: begun.arrived,
            session: live.id.clone(),
            agent: agent.clone(),
            connection: connection_id.clone(),
            tool: name.to_owned(),
            statement: note.sql.is_some(),
            logged: None,
            request: note
                .sql
                .as_deref()
                .or(note.request.as_deref())
                .map(one_line),
            result: result.to_owned(),
            message: message.clone(),
            rows: note.rows,
            columns: note.columns,
            took,
        };
        let mut entry = Entry {
            at_ms: millis(begun.arrived.duration_since(UNIX_EPOCH).unwrap_or_default()),
            session: live.id.clone(),
            agent,
            project: live.origin.project.clone(),
            transport: live.origin.transport.as_str().to_owned(),
            connection_id,
            connection,
            tool: name.to_owned(),
            sql: note.sql,
            params: note.params,
            request: note.request,
            result: result.to_owned(),
            code: code.map(str::to_owned),
            message,
            ran_as: note.ran_as.map(str::to_owned),
            rows: note.rows.map(count),
            matched: note.matched.map(count),
            columns: note.columns.map(count),
            bytes: bytes.map(|bytes| count(bytes as u64)),
            masked: note.masked,
            took_ms: Some(millis(took)),
            tracking: Tracking::default(),
        };
        let mut told = None;
        let mut permit = None;
        let mut logged = true;
        if let Some(asked) = named.tracked {
            permit = self.track(&mut entry, asked, note.pins).await;
            told = Some(wire::CallTold {
                reference: entry
                    .tracking
                    .reference
                    .as_deref()
                    .filter(|_| asked.reference)
                    .and_then(Reference::parse),
                investigation: asked
                    .investigation
                    .clone()
                    .filter(|_| entry.tracking.investigation.is_some()),
                recorded: true,
                replayable: entry.tracking.seal.is_some(),
            });
        }
        match self.inner.log.record_by(entry, permit).await {
            Ok(placed) => {
                call.logged = Some(placed.id);
                if let Some(told) = &mut told {
                    told.replayable &= !placed.withheld;
                }
            }
            // The call was answered all the same: a full disk must not
            // turn every read into an error.
            Err(error) => {
                log::error!("an agent's call is not in the log: {error}");
                logged = false;
                // And never with a reference to what is not there.
                told = told.map(|_| wire::CallTold {
                    reference: None,
                    investigation: None,
                    recorded: false,
                    replayable: false,
                });
            }
        }
        // Nobody may be listening.
        let _ = self.inner.calls.send(call);
        drop(begun);
        Recorded { told, logged }
    }
}

/// What a command line is answered once its call has ended: that the
/// person `stopped` it, where they did while it was being written to the
/// log, whatever it had come to. A session that was stopped is given
/// nothing more, and is not told what the log has of its call.
fn said(stopped: bool, response: wire::Response, told: Option<wire::CallTold>) -> wire::Response {
    match (response, told) {
        (response @ wire::Response::Refused { .. }, _) if stopped => response,
        _ if stopped => {
            let refused = Refused::stopped();
            wire::Response::Refused {
                code: refused.code.to_owned(),
                message: refused.message,
            }
        }
        (response, Some(call)) => wire::Response::Tracked {
            call,
            response: Box::new(response),
        },
        (response, None) => response,
    }
}

/// Reads one line of the command line's, at most
/// [`MAX_MESSAGE_BYTES`]: `None` where it ended before a
/// byte.
async fn read_line<R: tokio::io::AsyncBufRead + Unpin>(
    from: &mut R,
) -> std::io::Result<Option<Vec<u8>>> {
    use tokio::io::AsyncBufReadExt;
    let mut line = Vec::new();
    let limit = MAX_MESSAGE_BYTES as u64;
    let read = (&mut *from)
        .take(limit + 1)
        .read_until(b'\n', &mut line)
        .await?;
    if read == 0 {
        return Ok(None);
    }
    if line.last() != Some(&b'\n') {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "the request is cut short, or too long",
        ));
    }
    line.pop();
    Ok(Some(line))
}

fn millis(time: Duration) -> i64 {
    i64::try_from(time.as_millis()).unwrap_or(i64::MAX)
}

fn count(count: u64) -> i64 {
    i64::try_from(count).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use tabletist_db::Dialect;

    use super::Transport;

    /// ClickHouse comes by the app's own ways in alone, and what is asked
    /// for speed says what the whole list does.
    #[test]
    fn clickhouse_is_served_to_the_command_line_and_the_app_alone() {
        for transport in [
            Transport::Cli,
            Transport::App,
            Transport::Mcp,
            Transport::Standalone,
        ] {
            let app = match transport {
                Transport::Cli | Transport::App => true,
                Transport::Mcp | Transport::Standalone => false,
            };
            let all = [
                Dialect::Postgres,
                Dialect::MySql,
                Dialect::Sqlite,
                Dialect::BigQuery,
                Dialect::DuckDb,
                Dialect::ClickHouse,
            ]
            .map(|dialect| transport.serves(dialect));
            assert_eq!(all, [true, true, true, true, true, app], "{transport:?}");
            assert_eq!(transport.serves_all(), all.iter().all(|served| *served));
        }
    }

    /// A line of [`super::MAX_MESSAGE_BYTES`] and its end is read; one
    /// byte longer is not: what the command line checks before it sends.
    #[tokio::test]
    async fn a_line_is_read_up_to_the_most_bytes_before_its_end() {
        let most = vec![b'x'; super::MAX_MESSAGE_BYTES];
        let mut sent = most.clone();
        sent.push(b'\n');
        let read = super::read_line(&mut sent.as_slice()).await.unwrap();
        assert_eq!(read, Some(most));
        let mut over = vec![b'x'; super::MAX_MESSAGE_BYTES + 1];
        over.push(b'\n');
        assert!(super::read_line(&mut over.as_slice()).await.is_err());
    }

    /// A stopped session is told that, or how its call was refused, and
    /// never what the log has of the call.
    #[test]
    fn a_stopped_session_is_told_nothing_of_its_call() {
        use crate::wire::{CallTold, Response};
        let status = Response::Status {
            version: "1".into(),
            connections: 1,
            proposals: None,
            redis: None,
        };
        let refused = Response::Refused {
            code: "table_hidden".into(),
            message: "The table is hidden.".into(),
        };
        let told = CallTold {
            reference: Some(crate::Reference::new()),
            investigation: None,
            recorded: true,
            replayable: true,
        };
        let stopped = crate::Refused::stopped();
        for told in [Some(told), None] {
            let Response::Refused { code, .. } = super::said(true, status.clone(), told.clone())
            else {
                panic!("a stopped session is answered");
            };
            assert_eq!(code, stopped.code);
            assert_eq!(super::said(true, refused.clone(), told.clone()), refused);
            for response in [&status, &refused] {
                let expected = match told.clone() {
                    Some(call) => Response::Tracked {
                        call,
                        response: Box::new(response.clone()),
                    },
                    None => response.clone(),
                };
                assert_eq!(super::said(false, response.clone(), told.clone()), expected);
            }
        }
    }

    #[test]
    fn a_request_is_told_on_one_line_and_cut() {
        assert_eq!(
            super::one_line("SELECT  id,\n\t title\nFROM books "),
            "SELECT id, title FROM books"
        );
        let long = "x".repeat(super::CALL_CHARS + 10);
        let told = super::one_line(&long);
        assert_eq!(told.chars().count(), super::CALL_CHARS + 1);
        assert!(told.ends_with('…'));
        assert_eq!(
            super::one_line(&"é".repeat(super::CALL_CHARS))
                .chars()
                .count(),
            super::CALL_CHARS
        );
    }
}
