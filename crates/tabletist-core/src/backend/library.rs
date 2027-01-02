//! The library's own sessions, for the person's runs of library queries
//! and for Preview as programs: a fresh session for each run, apart from
//! every tab's, so that a run never joins a transaction the person has
//! open in a tab, and never reuses what another connection, credential,
//! host key or attachment opened. Read-only at the database, as programs'
//! sessions are; each run is [`tabletist_db::Connection::run_agent_read`], a read-only
//! transaction rolled back, within the rows and time it is given and a
//! budget of cells, and stops when it is cancelled, while it opens too.
//!
//! Nothing here logs a statement, a value or a row, and what goes wrong is
//! said as a [`RunFailure`], never in the database's words: they can quote
//! a value.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tabletist_db::agent::{self, Answer, Param, Sources};
use tabletist_db::{CancelHandle, HostKeys, StopFlag, Value};

use super::agents::Agentable;
use crate::secrets::Keyring;

/// The most bytes of cells a run keeps, as a program's answer.
pub const CELL_BUDGET: usize = 256 * 1024;

/// How often an open that is under way looks whether it was stopped.
const STOP_POLL: Duration = Duration::from_millis(50);

/// A run of a library query.
#[derive(Clone)]
pub struct LibraryRun {
    /// The connection as it is saved now, its secrets read as a program's
    /// session reads them, and the attachments its session may reach.
    pub agentable: Agentable,
    pub host_keys: HostKeys,
    pub sql: String,
    pub params: Vec<Param>,
    pub rows: u32,
    pub timeout: Duration,
    /// None for the person's run; a program's for Preview as programs.
    pub sources: Sources,
}

/// Without the statement or the values.
impl std::fmt::Debug for LibraryRun {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LibraryRun")
            .field("connection", &self.agentable.id)
            .field("params", &self.params.len())
            .field("rows", &self.rows)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone)]
pub enum LibraryCommand {
    Run {
        request: u64,
        run: Box<LibraryRun>,
    },
    /// Stops the run `request`, where it still runs: while it opens or
    /// once its statement is sent.
    Cancel {
        request: u64,
    },
}

/// Why a run gave no answer, in the app's words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunFailure {
    /// The connection runs no SQL.
    NoSql,
    /// The statement is not one programs' runs take: the check's own words,
    /// which name no value.
    Refused(String),
    /// An `EXPLAIN`: a plan is not a library query's answer.
    Explains,
    /// What programs may not read cannot be kept on this engine.
    Unguarded,
    /// The connection asks for its password (or its SSH one) each time:
    /// a session of its own has none.
    AsksPassword,
    /// The keyring holds no password for the connection.
    NoKeyringPassword,
    /// The keyring did not give the password: locked, or not answering.
    KeyringUnavailable,
    /// The connection did not open, for another reason (said in the log,
    /// never here: it may name a host or a user).
    NotOpened,
    Cancelled,
    TimedOut,
    /// The database refused or failed it.
    Failed,
}

#[derive(Debug)]
pub enum LibraryEvent {
    Ran {
        request: u64,
        result: Result<Answer, RunFailure>,
    },
}

/// A run's stop flag, and its cancel once its statement is sent.
type Stops = (StopFlag, Option<CancelHandle>);

/// The runs under way. A run is in it from the moment it is asked for,
/// so that a cancel sent next finds it.
#[derive(Clone, Default)]
pub struct Sessions {
    running: Arc<Mutex<HashMap<u64, Stops>>>,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub(super) fn handle(
    command: LibraryCommand,
    sessions: &Sessions,
    keyring: &Keyring,
    outbox: &super::Outbox,
) {
    match command {
        LibraryCommand::Run { request, run } => {
            // Registered before it is spawned: a cancel right after finds it.
            let stop = sessions.register(request);
            let (sessions, keyring, outbox) = (sessions.clone(), keyring.clone(), outbox.clone());
            tokio::spawn(async move {
                let result = sessions.run_on(request, &run, &keyring, &stop).await;
                lock(&sessions.running).remove(&request);
                outbox.emit(super::Event::Library(LibraryEvent::Ran { request, result }));
            });
        }
        LibraryCommand::Cancel { request } => sessions.cancel(request),
    }
}

impl Sessions {
    fn register(&self, request: u64) -> StopFlag {
        let stop = StopFlag::new();
        lock(&self.running).insert(request, (stop.clone(), None));
        stop
    }

    /// Stops `request`, and sends its database a cancel again and again
    /// until it ends: PostgreSQL drops a cancel that reaches it before the
    /// statement starts, which would then run to its timeout.
    fn cancel(&self, request: u64) {
        let Some((stop, _)) = lock(&self.running).get(&request).cloned() else {
            return;
        };
        stop.stop();
        let running = Arc::clone(&self.running);
        let alive = move || lock(&running).get(&request).map(|stops| stops.1.clone());
        tokio::spawn(keep_cancelling(
            alive,
            |cancel: Option<CancelHandle>| async move {
                if let Some(cancel) = cancel {
                    let _ = cancel.cancel().await;
                }
            },
        ));
    }

    #[cfg(test)]
    async fn run(
        &self,
        request: u64,
        run: LibraryRun,
        keyring: &Keyring,
    ) -> Result<Answer, RunFailure> {
        let stop = self.register(request);
        let ran = self.run_on(request, &run, keyring, &stop).await;
        lock(&self.running).remove(&request);
        ran
    }

    async fn run_on(
        &self,
        request: u64,
        run: &LibraryRun,
        keyring: &Keyring,
        stop: &StopFlag,
    ) -> Result<Answer, RunFailure> {
        let dialect = run
            .agentable
            .spec
            .driver
            .program_dialect()
            .ok_or(RunFailure::NoSql)?;
        // Checked here again: what the app sends is not trusted.
        let read = agent::check_read(dialect, &run.sql, &run.params)
            .map_err(|refusal| RunFailure::Refused(refusal.to_string()))?;
        if read.explains() {
            return Err(RunFailure::Explains);
        }
        if agent::unguarded(dialect, &run.sources).is_some() {
            return Err(RunFailure::Unguarded);
        }
        if stop.is_stopped() {
            return Err(RunFailure::Cancelled);
        }
        // A fresh session, given up where the run is stopped meanwhile.
        let opening = super::agents::open_read_only(keyring, &run.agentable, &run.host_keys);
        let stopped = async {
            while !stop.is_stopped() {
                tokio::time::sleep(STOP_POLL).await;
            }
        };
        let connection = tokio::select! {
            opened = opening => opened.map_err(|failure| match failure {
                super::agents::OpenFailure::AsksPassword => RunFailure::AsksPassword,
                super::agents::OpenFailure::NoKeyringPassword => RunFailure::NoKeyringPassword,
                super::agents::OpenFailure::Keyring(_) => RunFailure::KeyringUnavailable,
                super::agents::OpenFailure::Other(why) => {
                    log::warn!("a library run could not open its connection: {why}");
                    RunFailure::NotOpened
                }
            })?,
            () = stopped => return Err(RunFailure::Cancelled),
        };
        if let Some(running) = lock(&self.running).get_mut(&request) {
            running.1 = Some(connection.cancel_handle());
        }
        if stop.is_stopped() {
            return Err(RunFailure::Cancelled);
        }
        let limits = agent::Limits {
            rows: run.rows,
            timeout: run.timeout,
        };
        let answer = connection
            .run_agent_read(&read, limits, &run.sources, stop)
            .await;
        match answer {
            Ok(answer) => Ok(within_budget(answer)),
            Err(_) if stop.is_stopped() => Err(RunFailure::Cancelled),
            Err(tabletist_db::Error::Cancelled) => Err(RunFailure::Cancelled),
            Err(tabletist_db::Error::Timeout) => Err(RunFailure::TimedOut),
            Err(tabletist_db::Error::Agent(refusal)) => {
                Err(RunFailure::Refused(refusal.to_string()))
            }
            Err(_) => Err(RunFailure::Failed),
        }
    }
}

/// The most cancels one stop sends. The run ends by its own time limit
/// before that, at the latest; this only keeps a run that never ends from
/// keeping a task.
const MAX_CANCELS: u32 = 64;

/// Sends `send` what `alive` gives, while it gives anything (the run still
/// runs), each time after a longer pause, up to [`MAX_CANCELS`].
async fn keep_cancelling<C, A, S, F>(alive: A, send: S)
where
    A: Fn() -> Option<C>,
    S: Fn(C) -> F,
    F: std::future::Future<Output = ()>,
{
    let mut pause = super::CANCEL_AGAIN;
    for _ in 0..MAX_CANCELS {
        let Some(cancel) = alive() else {
            return;
        };
        send(cancel).await;
        tokio::time::sleep(pause).await;
        pause = (pause * 2).min(tabletist_runtime::session::CANCEL_AGAIN_MAX);
    }
}

/// The rows that fit in [`CELL_BUDGET`]; the rest cut, and said so.
fn within_budget(mut answer: Answer) -> Answer {
    // The columns' names and types count, as a program's answer counts them.
    let mut used: usize = answer
        .columns
        .iter()
        .map(|column| column.name.len() + column.type_name.len())
        .sum();
    let mut kept = 0usize;
    for row in &answer.rows {
        used += row.iter().map(cell_bytes).sum::<usize>();
        if used > CELL_BUDGET {
            break;
        }
        kept += 1;
    }
    if kept < answer.rows.len() {
        answer.rows.truncate(kept);
        answer.truncated = true;
    }
    answer
}

fn cell_bytes(value: &Value) -> usize {
    match value {
        Value::Null | Value::Bool(_) => 1,
        Value::Int(_) | Value::Float(_) => 8,
        Value::Text(text) => text.len(),
        Value::Bytes(bytes) => bytes.len(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connections::{
        AgentAccess, Agents as AgentSettings, ConnectionId, PasswordMode, SavedConnection,
    };
    use crate::env::Environment;
    use tabletist_db::ConnectSpec;

    /// The Bookshop on SQLite, in `dir`, as a connection whose own box
    /// lets it write.
    fn shop(dir: &std::path::Path) -> Agentable {
        let path = dir.join("bookshop.db");
        if !path.exists() {
            tabletist_db::fixtures::write_sqlite_bookshop(&path).unwrap();
        }
        let saved = SavedConnection {
            id: ConnectionId("shop".into()),
            name: "Bookshop".into(),
            group: None,
            environment: Environment::Dev,
            read_only: Some(false),
            password: PasswordMode::None,
            ssh_secret: PasswordMode::None,
            password_command: Vec::new(),
            onepassword: None,
            spec: ConnectSpec::sqlite(path),
            agents: AgentSettings {
                access: AgentAccess::Read,
                ..AgentSettings::default()
            },
        };
        super::super::agentable(&[saved]).pop().unwrap()
    }

    fn run(agentable: Agentable, sql: &str, params: Vec<Param>) -> LibraryRun {
        LibraryRun {
            agentable,
            host_keys: HostKeys::default(),
            sql: sql.into(),
            params,
            rows: 500,
            timeout: Duration::from_secs(10),
            sources: Sources::default(),
        }
    }

    #[tokio::test]
    async fn a_library_run_reads_on_its_own_session_and_never_writes() {
        let dir = tempfile::tempdir().unwrap();
        let sessions = Sessions::default();
        let keyring = Keyring::memory();
        let books = run(
            shop(dir.path()),
            "SELECT count(*) AS books FROM books WHERE price > ?",
            vec![Param::Decimal("0".into())],
        );
        let answer = sessions.run(1, books, &keyring).await.unwrap();
        assert_eq!(answer.columns[0].name, "books");
        assert_eq!(answer.rows.len(), 1);
        // A write is refused before anything runs, though the
        // connection's own box lets it write.
        let write = run(shop(dir.path()), "DELETE FROM books", Vec::new());
        assert!(matches!(
            sessions.run(2, write, &keyring).await,
            Err(RunFailure::Refused(_))
        ));
        // A write hidden in a read: refused too, and nothing changed.
        let sneaky = run(
            shop(dir.path()),
            "WITH gone AS (DELETE FROM books RETURNING id) SELECT * FROM gone",
            Vec::new(),
        );
        assert!(sessions.run(3, sneaky, &keyring).await.is_err());
        // A plan is not an answer.
        let plan = run(shop(dir.path()), "EXPLAIN SELECT * FROM books", Vec::new());
        assert_eq!(
            sessions.run(5, plan, &keyring).await.unwrap_err(),
            RunFailure::Explains
        );
        // Placeholders the values do not match: refused, nothing run.
        let stale = run(
            shop(dir.path()),
            "SELECT * FROM books WHERE price > ? AND price < ?",
            vec![Param::Int(1)],
        );
        assert!(matches!(
            sessions.run(6, stale, &keyring).await,
            Err(RunFailure::Refused(_))
        ));
        let count = run(
            shop(dir.path()),
            "SELECT count(*) AS books FROM books",
            Vec::new(),
        );
        let answer = sessions.run(4, count, &keyring).await.unwrap();
        assert_eq!(answer.rows, [vec![Value::Int(12)]]);
        // Nothing is left running.
        assert!(lock(&sessions.running).is_empty());
    }

    #[tokio::test]
    async fn a_cancel_sent_right_after_the_run_stops_it() {
        let dir = tempfile::tempdir().unwrap();
        let sessions = Sessions::default();
        let keyring = Keyring::memory();
        let books = run(shop(dir.path()), "SELECT 1 AS one", Vec::new());
        // As `handle` does: registered when asked for, so the cancel that
        // comes next finds it before anything opens.
        let stop = sessions.register(7);
        sessions.cancel(7);
        let ran = sessions.run_on(7, &books, &keyring, &stop).await;
        assert_eq!(ran.unwrap_err(), RunFailure::Cancelled);
    }

    #[tokio::test]
    async fn what_programs_may_not_read_is_never_run_where_it_cannot_be_kept() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("exports");
        std::fs::create_dir(&path).unwrap();
        std::fs::write(path.join("books.csv"), "title,price\nDune,9.99\n").unwrap();
        let mut agentable = shop(dir.path());
        agentable.spec = ConnectSpec::files(tabletist_db::files::Source::Folder(path));
        let mut hidden = run(agentable, "SELECT * FROM books", Vec::new());
        hidden.sources = Sources::person(
            tabletist_db::agent::Tables::AllExcept(vec!["customers".parse().unwrap()]),
            Vec::new(),
        );
        let sessions = Sessions::default();
        let ran = sessions.run(8, hidden, &Keyring::memory()).await;
        assert_eq!(ran.unwrap_err(), RunFailure::Unguarded);
    }

    /// Before its text is read or a session is opened, whatever it reads.
    #[tokio::test]
    async fn a_library_query_is_not_run_on_clickhouse() {
        let dir = tempfile::tempdir().unwrap();
        let mut events = shop(dir.path());
        events.spec.driver = tabletist_db::Driver::ClickHouse;
        let sessions = Sessions::default();
        let ran = sessions
            .run(
                11,
                run(events, "SELECT 1 AS one", Vec::new()),
                &Keyring::memory(),
            )
            .await;
        assert_eq!(ran.unwrap_err(), RunFailure::NoSql);
    }

    #[tokio::test]
    async fn a_connection_that_did_not_open_says_why_in_safe_words() {
        let dir = tempfile::tempdir().unwrap();
        let sessions = Sessions::default();
        let keyring = Keyring::memory();
        let mut asks = shop(dir.path());
        asks.password = PasswordMode::Ask;
        let ran = sessions
            .run(9, run(asks, "SELECT 1 AS one", Vec::new()), &keyring)
            .await;
        assert_eq!(ran.unwrap_err(), RunFailure::AsksPassword);
        let mut kept = shop(dir.path());
        kept.password = PasswordMode::Keyring;
        let ran = sessions
            .run(10, run(kept, "SELECT 1 AS one", Vec::new()), &keyring)
            .await;
        assert_eq!(ran.unwrap_err(), RunFailure::NoKeyringPassword);
        // Anything else: the general words, the reason only in the log.
        let mut gone = shop(dir.path());
        gone.spec = ConnectSpec::sqlite(dir.path().join("missing.db"));
        let ran = sessions
            .run(11, run(gone, "SELECT 1 AS one", Vec::new()), &keyring)
            .await;
        assert_eq!(ran.unwrap_err(), RunFailure::NotOpened);
    }

    #[test]
    fn a_cancel_is_sent_again_until_the_run_ends_and_then_stops() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .start_paused(true)
            .build()
            .unwrap();
        runtime.block_on(async {
            let alive = Arc::new(std::sync::atomic::AtomicBool::new(true));
            let sent = Arc::new(std::sync::atomic::AtomicU32::new(0));
            let (still, count) = (Arc::clone(&alive), Arc::clone(&sent));
            let task = tokio::spawn(keep_cancelling(
                move || {
                    still
                        .load(std::sync::atomic::Ordering::SeqCst)
                        .then_some(())
                },
                move |()| {
                    count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    async {}
                },
            ));
            // A first cancel lost before the statement started: more follow.
            tokio::time::sleep(Duration::from_secs(4)).await;
            let before = sent.load(std::sync::atomic::Ordering::SeqCst);
            assert!(before >= 2, "{before}");
            // The run ends: no more, and the task ends.
            alive.store(false, std::sync::atomic::Ordering::SeqCst);
            tokio::time::sleep(Duration::from_secs(30)).await;
            assert!(task.is_finished());
            assert!(sent.load(std::sync::atomic::Ordering::SeqCst) <= before + 1);
        });
        // A run that never ends: the cancels stop at their bound.
        runtime.block_on(async {
            let sent = Arc::new(std::sync::atomic::AtomicU32::new(0));
            let count = Arc::clone(&sent);
            keep_cancelling(
                || Some(()),
                move |()| {
                    count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    async {}
                },
            )
            .await;
            assert_eq!(sent.load(std::sync::atomic::Ordering::SeqCst), MAX_CANCELS);
        });
    }

    #[test]
    fn what_is_over_the_budget_is_cut_and_said() {
        let big = "x".repeat(100 * 1024);
        let answer = Answer {
            columns: Vec::new(),
            masked: Vec::new(),
            rows: (0..4)
                .map(|_| vec![Value::Text(big.clone().into())])
                .collect(),
            truncated: false,
            elapsed: Duration::ZERO,
        };
        let kept = within_budget(answer);
        assert_eq!(kept.rows.len(), 2);
        assert!(kept.truncated);
    }
}
