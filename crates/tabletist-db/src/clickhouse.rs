//! ClickHouse over its HTTP interface. A `Connection` opens a session of it
//! (`conn`) on one server that shows it its own statements (`check`), and
//! reads what the server holds (`catalog`), a table's rows (`rows`) and a
//! script that `sql::clickhouse` has checked (`script`) (see
//! `docs/superpowers/specs/2026-10-31-clickhouse-read-only-engine-design.md`).
//!
//! Each statement is one POST (`http`). Rows come back as
//! `TabSeparatedWithNamesAndTypes`, read a line at a time (`read`), so a
//! page stops reading where it is full. Every statement carries its own
//! `query_id`, which is how [`Canceller`] stops it: `KILL QUERY` on another
//! connection, for a dropped connection does not stop a query on its own.
//! It does under `cancel_http_readonly_queries_on_client_close`, which
//! every statement sets too: that is what stops one the server had not
//! registered yet when the kill came.
//!
//! A program that uses this module and has a logger must keep the lines of
//! `ureq_proto` out of it, whatever its level: at trace that crate writes
//! every byte of a request and of its answer, the password, the statement
//! and the rows among them. The app does so in `src/entrypoint.rs`
//! (`log_filter`, and `without_agents_words` for a `RUST_LOG`).

mod catalog;
mod check;
mod conn;
mod http;
mod read;
mod rows;
mod script;
pub(crate) mod types;

use std::hash::{BuildHasher, RandomState};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use tokio::io::{AsyncReadExt, BufReader};

pub use check::Server;
pub(crate) use conn::Conn;
use http::Http;
pub use http::{Endpoint, Login};
use read::{MAX_HELD, Read, read_tsv};

use crate::{Error, Result, RowPage, Value};

/// A session with one server. It takes its callers' statements one at a
/// time, and stops one left mid-run before it sends the next. That is no
/// promise that two never run on the server at once: a statement the
/// server registers only after the kill and the count found nothing can
/// run beside the next, until the server sees its connection closed and
/// cancels it (see the module's note).
pub struct Session {
    http: Arc<Http>,
    /// Held while a statement runs, so `running` names the one there is,
    /// and after one left mid-run until it is stopped or that failed.
    one_at_a_time: Arc<tokio::sync::Mutex<()>>,
    /// The `query_id` of the statement running now, which [`Canceller`]
    /// kills, or of one left mid-run that is not known to have stopped.
    running: Arc<Mutex<Option<String>>>,
}

/// Stops the statement a [`Session`] runs. Doing so when nothing runs does
/// nothing.
#[derive(Clone)]
pub struct Canceller {
    http: Arc<Http>,
    running: Arc<Mutex<Option<String>>>,
}

/// What a page of rows is read with, beside what every statement has. The
/// connection's own statements go without: an older server may not know one
/// of these, and still opens.
const ROWS: &[(&str, &str)] = &[
    // How a cell is written, whatever the user's profile says: a moment as
    // the server's clock shows it, an interval as its number, and a decimal
    // with every digit of its scale.
    ("date_time_output_format", "simple"),
    ("interval_output_format", "numeric"),
    ("output_format_decimal_trailing_zeros", "1"),
    // A cap of the user's that is met is an error, where `break` or `any`
    // would give a part of the rows, or a sum of a part of them, and say
    // nothing. The caps stay as they are.
    ("read_overflow_mode", "throw"),
    ("read_overflow_mode_leaf", "throw"),
    ("timeout_overflow_mode", "throw"),
    ("timeout_overflow_mode_leaf", "throw"),
    ("group_by_overflow_mode", "throw"),
    ("sort_overflow_mode", "throw"),
    ("distinct_overflow_mode", "throw"),
    ("set_overflow_mode", "throw"),
    ("join_overflow_mode", "throw"),
    ("transfer_overflow_mode", "throw"),
    // Not caps: rows left out of every answer.
    ("limit", "0"),
    ("offset", "0"),
];

impl Session {
    /// Opens the transport, and says nothing to the server yet: the login is
    /// not checked, and until [`Self::check`] said which server it is, no
    /// count says that a statement stopped.
    pub async fn connect(endpoint: Endpoint, login: Login) -> Result<Self> {
        Ok(Self {
            http: Arc::new(Http::connect(endpoint, login).await?),
            one_at_a_time: Arc::default(),
            running: Arc::default(),
        })
    }

    /// Whether the session's requests go over TLS. `prefer` falls back to
    /// plain HTTP where the server has no TLS on the port.
    pub fn is_encrypted(&self) -> bool {
        self.http.is_encrypted()
    }

    pub fn canceller(&self) -> Canceller {
        Canceller {
            http: Arc::clone(&self.http),
            running: Arc::clone(&self.running),
        }
    }

    /// Asks the server who it is, by the one statement of [`check`]. The
    /// first answer names the session's server, and one from another is a
    /// lost connection from then on. Its errors hold no word of the
    /// server's.
    pub async fn check(&self) -> Result<Server> {
        let page = self
            .run(
                check::statement,
                &[],
                1,
                &[("max_execution_time", check::MAX_SECONDS)],
            )
            .await
            .map_err(check::quiet)?;
        let server = Server::read(&page)?;
        if *self.http.server.get_or_init(|| server.id.clone()) != server.id {
            return Err(Error::ConnectionLost(check::TWO_SERVERS.into()));
        }
        Ok(server)
    }

    /// Waits until a statement left mid-run was stopped, or could not be
    /// within [`STOP_TIMEOUT`]: for a session that takes no other.
    async fn settle(&self) {
        let _ = tokio::time::timeout(STOP_TIMEOUT, self.one_at_a_time.lock()).await;
    }

    pub async fn server_version(&self) -> Result<String> {
        let page = self.select_page("SELECT version()", 1).await?;
        match page.rows.first().and_then(|row| row.first()) {
            Some(Value::Text(version)) => Ok(version.to_string()),
            _ => Err(Error::query("the server did not say its version")),
        }
    }

    /// Runs `sql`, which must not name a `FORMAT`, under the server's
    /// `readonly = 1`, and keeps its first `limit` rows. The server then
    /// refuses a top-level `SETTINGS` that changes anything (code 164),
    /// which could otherwise change how the rows are written and so what
    /// they are read as. That is no fence on its own: `BACKUP` and `KILL`
    /// still run, and `SELECT file('…')` reads a server's file, so `sql`
    /// must be a read we trust.
    ///
    /// A result is whole or an error. One that would hold more than 64 MiB
    /// here is an error, and so is one that a cap of the user's profile cuts
    /// short, whatever the profile makes of it.
    ///
    /// A page that fills before the answer ends comes back at once, and the
    /// rest of its statement is stopped behind it: the session's next
    /// statement waits for that.
    pub async fn select_page(&self, sql: &str, limit: u32) -> Result<RowPage> {
        self.run(|_| sql.to_owned(), &[], limit, ROWS).await
    }

    /// [`Self::select_page`] of the statement `sql` writes for its own
    /// `query_id`, with `settings` beside those every statement has. Each
    /// of `params` is the text that a `{p1:String}` of it stands for, in
    /// their order.
    async fn run(
        &self,
        sql: impl FnOnce(&str) -> String,
        params: &[String],
        limit: u32,
        settings: &[(&str, &str)],
    ) -> Result<RowPage> {
        self.run_within(sql, params, limit, settings, MAX_HELD)
            .await
            .map(|(page, _)| page)
    }

    /// [`Self::run`] of an answer that may hold `budget` bytes here, and
    /// what it holds.
    async fn run_within(
        &self,
        sql: impl FnOnce(&str) -> String,
        params: &[String],
        limit: u32,
        settings: &[(&str, &str)],
        budget: usize,
    ) -> Result<(RowPage, usize)> {
        let turn = Arc::clone(&self.one_at_a_time).lock_owned().await;
        // A statement left mid-run that could not be stopped then: it is
        // stopped now, or nothing else runs.
        let left = self
            .running
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(left) = left {
            stop(&self.http, &left).await?;
        }
        let started = Instant::now();
        let id = query_id();
        *self.running.lock().unwrap_or_else(PoisonError::into_inner) = Some(id.clone());
        let running = Running {
            slot: Arc::clone(&self.running),
            abandoned: Some(Abandoned {
                http: Arc::clone(&self.http),
                id: id.clone(),
                turn,
            }),
        };
        let mut ended = false;
        let read = self
            .read_rows(
                &sql(&id),
                params,
                (limit, budget),
                &id,
                settings,
                &mut ended,
            )
            .await;
        if ended {
            running.ended();
        } else {
            // A full page, a lost connection or an answer that makes no
            // sense says nothing of the statement, which may run on: it is
            // stopped as a dropped one is, its `query_id` kept and the
            // session's turn held meanwhile.
            drop(running);
        }
        let Read {
            columns,
            rows,
            more,
            held,
        } = read?;
        let page = RowPage {
            columns,
            rows,
            has_more: more,
            ordered_by_key: false,
            elapsed: started.elapsed(),
            positions: None,
        };
        Ok((page, held))
    }

    /// `ended` is set once the statement is known to have ended, or never
    /// to have been sent.
    async fn read_rows(
        &self,
        sql: &str,
        params: &[String],
        (limit, budget): (u32, usize),
        id: &str,
        more: &[(&str, &str)],
        ended: &mut bool,
    ) -> Result<Read> {
        let settings = [
            ("query_id", id),
            ("readonly", "1"),
            ("default_format", "TabSeparatedWithNamesAndTypes"),
            // What `read_tsv` takes for a null, a boolean and the
            // end of a line, whatever the user's profile says.
            ("format_tsv_null_representation", "\\N"),
            ("bool_true_representation", "true"),
            ("bool_false_representation", "false"),
            ("output_format_tsv_crlf_end_of_line", "0"),
            // No cap of ours on the result: reading stops where a page is
            // full, and the statement is stopped there. One of the user's
            // that is met is an error, where `break` would give what came
            // before it for the whole.
            ("result_overflow_mode", "throw"),
            // Rows that are none of the result's, which `read_tsv` refuses.
            ("extremes", "0"),
            // The server cancels the statement when its connection
            // closes, as when its future is dropped, even if the
            // `KILL QUERY` came before the server registered it
            // and found nothing. Read only, as `readonly` makes it.
            ("cancel_http_readonly_queries_on_client_close", "1"),
        ];
        let answer = self
            .http
            .post_with(sql, params, &[&settings, more].concat())
            .await
            // The server's error, or no connection to send it on.
            .inspect_err(|failure| *ended = failure.ended)?;
        let tag = answer.header("x-clickhouse-exception-tag");
        read_tsv(
            BufReader::new(answer.body),
            limit,
            budget,
            tag.as_deref(),
            ended,
        )
        .await
    }
}

impl Canceller {
    /// Asks the server to stop the statement, and returns once it took
    /// that, or with [`Error::Timeout`] after 5 seconds, connecting
    /// included. The statement may then still run, and can be cancelled
    /// again: a cancel never clears its `query_id`. A refusal is said by its
    /// code, without the server's words.
    pub async fn cancel(&self) -> Result<()> {
        let Some(id) = self
            .running
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
        else {
            return Ok(());
        };
        tokio::time::timeout(STOP_TIMEOUT, kill(&self.http, &id))
            .await
            .unwrap_or(Err(Error::Timeout))
            .map_err(|error| match error {
                Error::Query { code, .. } => Error::query(match code {
                    Some(code) => format!("ClickHouse refused the cancel (error {code})"),
                    None => "the server did not take the cancel".to_owned(),
                }),
                other => check::quiet(other),
            })
    }
}

/// Sends `KILL QUERY` for the statement `id`, and returns once the server
/// took it.
async fn kill(http: &Http, id: &str) -> Result<()> {
    // `id` is ours (`query_id`): letters, digits and dashes only.
    let sql = format!("KILL QUERY WHERE query_id = '{id}' ASYNC FORMAT Null");
    said(http, &sql, &[]).await?;
    Ok(())
}

/// The most of an answer to a kill, or to the count after it, that is read:
/// a kill's row repeats the statement, whose length nothing bounds.
const MAX_KILL_ANSWER: u64 = 64 * 1024;

/// Has the server end the lines of a kill's answer and of the count's as
/// they are read here, whatever the user's profile says.
const LINES_END: (&str, &str) = ("output_format_tsv_crlf_end_of_line", "0");

/// The whole answer to `sql`, or an error when it is cut short or longer
/// than [`MAX_KILL_ANSWER`].
async fn said(http: &Http, sql: &str, settings: &[(&str, &str)]) -> Result<String> {
    let answer = http.post(sql, settings).await?;
    let mut text = String::new();
    answer
        .body
        .take(MAX_KILL_ANSWER + 1)
        .read_to_string(&mut text)
        .await
        .map_err(|error| Error::ConnectionLost(format!("could not cancel: {error}")))?;
    if text.len() as u64 > MAX_KILL_ANSWER {
        return Err(Error::ConnectionLost(
            "could not cancel: the server's answer is too long".into(),
        ));
    }
    Ok(text)
}

/// Kills the statement `id` and waits for it to stop: `Ok` once the server
/// runs nothing under `id`, an error when it could not say so within
/// [`STOP_TIMEOUT`] (the server unreachable, or the statement refusing to
/// stop).
async fn stop(http: &Http, id: &str) -> Result<()> {
    match tokio::time::timeout(STOP_TIMEOUT, killed(http, id)).await {
        Ok(Ok(true)) => Ok(()),
        _ => Err(Error::ConnectionLost(format!(
            "a statement left mid-run may still run on the server ({id})"
        ))),
    }
}

/// Sends a `KILL QUERY` that waits (`SYNC`), and says whether the statement
/// ended: its row says `finished`, or the kill found nothing and the server
/// counts nothing running under `id`. An answer without a row is no proof
/// alone, for 25.8 then sends no byte at all. Nor is a count of nothing: it
/// is taken only from the server the session was checked on, and only where
/// it counts itself, or it may be that of a server the statement never ran
/// on, or of a user who is shown no statement.
async fn killed(http: &Http, id: &str) -> Result<bool> {
    // `id` is ours (`query_id`): letters, digits and dashes only.
    let sql = format!("KILL QUERY WHERE query_id = '{id}' SYNC FORMAT TabSeparatedWithNames");
    let answer = said(http, &sql, &[LINES_END]).await?;
    if !answer.is_empty() && answer != KILL_NAMES {
        return Ok(kill_finished(&answer, id));
    }
    let Some(server) = http.server.get() else {
        return Ok(false);
    };
    let sql = format!(
        "SELECT toString(serverUUID()), countIf(query_id = '{id}'), \
         countIf(query_id = currentQueryID()) FROM system.processes \
         WHERE query_id = '{id}' OR query_id = currentQueryID() FORMAT TabSeparated"
    );
    let counted = said(http, &sql, &[("extremes", "0"), LINES_END]).await?;
    Ok(counted == format!("{server}\t0\t1\n"))
}

/// The names a `KILL QUERY` answers with in `TabSeparatedWithNames`.
const KILL_NAMES: &str = "kill_status\tquery_id\tuser\tquery\n";

/// Whether a `KILL QUERY ... SYNC` answer in `TabSeparatedWithNames` says
/// the statement `id` ended. Its rows follow the kill as it goes, so the
/// last one is where it ended: whole, of `id`, and `finished`.
fn kill_finished(answer: &str, id: &str) -> bool {
    let Some(rows) = answer
        .strip_prefix(KILL_NAMES)
        .and_then(|rows| rows.strip_suffix('\n'))
    else {
        return false;
    };
    let last = rows.rsplit('\n').next().unwrap_or_default();
    let fields: Vec<_> = last.split('\t').collect();
    matches!(fields[..], ["finished", of, _, _] if of == id)
}

/// How long a statement left mid-run is waited for while it is killed.
/// Past it, the session runs nothing until a later try stops it. Also how
/// long a [`Canceller`] waits for its kill to be taken.
const STOP_TIMEOUT: Duration = Duration::from_secs(5);

/// The running statement, whose `query_id` is cleared when it ends, so a
/// later cancel kills nothing.
///
/// A dropped connection does not stop a query, so a statement whose
/// future is dropped mid-run, whose connection is lost, or whose answer is
/// not read to its end (a full page) is stopped first: its `query_id`
/// stays for a [`Canceller`], and the session takes no other statement,
/// until the server says it ended or [`STOP_TIMEOUT`] is over. When it does
/// not say so, the `query_id` stays, and the next statement stops it before
/// it runs or fails. A kill that finds nothing may come before the server
/// registered the statement; its closed connection cancels that one, which
/// can run beside the next until then (see [`Session`]).
struct Running {
    slot: Arc<Mutex<Option<String>>>,
    /// Until the statement ends: what killing it takes.
    abandoned: Option<Abandoned>,
}

struct Abandoned {
    http: Arc<Http>,
    id: String,
    turn: tokio::sync::OwnedMutexGuard<()>,
}

impl Running {
    /// The statement ended (with its rows or an error): nothing to kill.
    fn ended(mut self) {
        let turn = self.abandoned.take();
        // The `query_id` is cleared before the turn goes: the next
        // statement sets its own.
        drop(self);
        drop(turn);
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let slot = Arc::clone(&self.slot);
        let clear = move || *slot.lock().unwrap_or_else(PoisonError::into_inner) = None;
        let Some(Abandoned { http, id, turn }) = self.abandoned.take() else {
            return clear();
        };
        // With no runtime nothing can stop it now: the `query_id` stays,
        // for the next statement to stop first.
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        runtime.spawn(async move {
            if stop(&http, &id).await.is_ok() {
                clear();
            }
            drop(turn);
        });
    }
}

/// A `query_id` no other statement has. The server holds it, so it must
/// differ from other machines' and other copies' too: a pid repeats across
/// containers, so the process's part is random (`RandomState` keys come
/// from the system's randomness), and a counter tells this process's apart.
fn query_id() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    static PROCESS: OnceLock<u64> = OnceLock::new();
    let process = *PROCESS.get_or_init(|| RandomState::new().hash_one(std::process::id()));
    format!(
        "tabletist-{process:016x}-{}",
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::ssh::Tunnel;
    use crate::{HostKeys, Secrets, SshAuth, SshSpec, SshStage, TlsMode};

    #[test]
    fn a_query_id_holds_a_random_part_for_the_process() {
        let first = query_id();
        let second = query_id();
        assert_ne!(first, second);
        // `tabletist-<16 hex digits, random per process>-<counter>`: a
        // pid alone repeats across machines and containers.
        let (process, _) = first
            .strip_prefix("tabletist-")
            .and_then(|rest| rest.split_once('-'))
            .unwrap();
        assert_eq!(process.len(), 16, "{first}");
        assert!(process.bytes().all(|b| b.is_ascii_hexdigit()), "{first}");
        assert_eq!(
            first.rsplit_once('-').unwrap().0,
            second.rsplit_once('-').unwrap().0
        );
        // `Canceller::cancel` quotes it as it is.
        assert!(
            first
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        );
    }

    #[test]
    fn a_kill_is_finished_by_its_last_row() {
        let finished = |rows: &str| kill_finished(&format!("{KILL_NAMES}{rows}"), "q");
        assert!(finished("finished\tq\tu\tSELECT 1\n"));
        assert!(finished(
            "waiting\tq\tu\tSELECT 1\nfinished\tq\tu\tSELECT 1\n"
        ));
        assert!(!finished("waiting\tq\tu\tSELECT 1\n"));
        assert!(!finished("cant_cancel\tq\tu\tSELECT 1\n"));
        // Another statement's, and one with no end.
        assert!(!finished("finished\tq2\tu\tSELECT 1\n"));
        assert!(!finished("finished\tq\tu\tSELECT 1"));
        // No row, and not the answer a kill gives: nothing says it stopped.
        assert!(!finished(""));
        assert!(!kill_finished("", "q"));
        assert!(!kill_finished("Code: 497. Not enough privileges\n", "q"));
    }

    type Heard = Arc<Mutex<Vec<String>>>;

    /// A server that never answers a statement (or with `cut`, begins its
    /// answer and closes the connection), and answers each `KILL QUERY` and
    /// each count of what runs with the next of `answers` (the last one
    /// again once they run out), `{id}` in it being the `query_id` asked
    /// for. One that begins with `HTTP/` is sent as it is, and the
    /// connection closed. Gives its port, the texts of the kills and counts,
    /// and those of the statements whose connections closed.
    async fn kill_server(answers: Vec<String>, cut: bool) -> (u16, Heard, Heard) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let kills = Heard::default();
        let statements = Heard::default();
        let heard = Arc::clone(&kills);
        let closed = Arc::clone(&statements);
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let heard = Arc::clone(&heard);
                let closed = Arc::clone(&closed);
                let answers = answers.clone();
                tokio::spawn(async move {
                    use tokio::io::AsyncWriteExt;
                    let mut chunk = [0; 1024];
                    loop {
                        let mut request = Vec::new();
                        loop {
                            match socket.read(&mut chunk).await {
                                Ok(0) | Err(_) => {
                                    if !request.is_empty() {
                                        let text = String::from_utf8_lossy(&request);
                                        closed.lock().unwrap().push(text.into_owned());
                                    }
                                    return;
                                }
                                Ok(n) => request.extend_from_slice(&chunk[..n]),
                            }
                            if request.ends_with(b"SYNC FORMAT TabSeparatedWithNames")
                                || request.ends_with(b"FORMAT TabSeparated")
                            {
                                break;
                            }
                            if cut && request.ends_with(b"\r\n\r\nSELECT 1") {
                                let begun =
                                    b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\nx\nUInt8\n";
                                let _ = socket.write_all(begun).await;
                                return;
                            }
                        }
                        let answer = {
                            let mut heard = heard.lock().unwrap();
                            let text = String::from_utf8_lossy(&request).into_owned();
                            let id = text
                                .split_once("query_id = '")
                                .and_then(|(_, rest)| rest.split_once('\''))
                                .map(|(id, _)| id.to_owned())
                                .unwrap();
                            heard.push(text);
                            answers[(heard.len() - 1).min(answers.len() - 1)].replace("{id}", &id)
                        };
                        if answer.starts_with("HTTP/") {
                            let _ = socket.write_all(answer.as_bytes()).await;
                            return;
                        }
                        let response = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{answer}",
                            answer.len()
                        );
                        if socket.write_all(response.as_bytes()).await.is_err() {
                            return;
                        }
                    }
                });
            }
        });
        (port, kills, statements)
    }

    async fn session_on(port: u16) -> Session {
        let endpoint = Endpoint {
            host: "127.0.0.1".into(),
            port,
            via: None,
            tls: TlsMode::Disable,
            ca_file: None,
        };
        let login = Login {
            user: "u".into(),
            password: "p".into(),
            database: String::new(),
        };
        let session = Session::connect(endpoint, login).await.unwrap();
        // As its check would have said.
        session.http.server.set(SERVER.into()).unwrap();
        session
    }

    const SERVER: &str = "bfe604b9-c12a-49aa-9bc1-73c64d3921bf";

    /// The count's answer: how many statements of the id, and of its own,
    /// `server` runs.
    fn counted(server: &str, running: u8, own: u8) -> String {
        format!("{server}\t{running}\t{own}\n")
    }

    /// Starts `SELECT 1`, which the server never answers, drops it mid-run
    /// and gives its `query_id`.
    async fn drop_mid_run(session: &Session) -> String {
        let mut page = Box::pin(session.select_page("SELECT 1", 1));
        let waited = tokio::time::timeout(Duration::from_millis(100), &mut page).await;
        assert!(waited.is_err());
        let id = session.running.lock().unwrap().clone().unwrap();
        drop(page);
        id
    }

    const FINISHED: &str = "kill_status\tquery_id\tuser\tquery\n\
        waiting\t{id}\tu\tSELECT 1\nfinished\t{id}\tu\tSELECT 1\n";
    const CANT_CANCEL: &str = "kill_status\tquery_id\tuser\tquery\n\
        cant_cancel\t{id}\tu\tSELECT 1\n";

    #[tokio::test]
    async fn a_statement_dropped_mid_run_is_stopped_before_the_next() {
        let (port, kills, statements) = kill_server(vec![FINISHED.into()], false).await;
        let session = session_on(port).await;
        let id = drop_mid_run(&session).await;

        // The session's next statement waits for the statement to end.
        let turn = session.one_at_a_time.lock().await;
        let kills = kills.lock().unwrap().clone();
        assert_eq!(kills.len(), 1);
        assert!(
            kills[0].ends_with(&format!(
                "KILL QUERY WHERE query_id = '{id}' SYNC FORMAT TabSeparatedWithNames"
            )),
            "{kills:?}"
        );
        assert_eq!(session.running.lock().unwrap().clone(), None);
        drop(turn);

        // Its connection closed, which cancels it on the server should the
        // kill have come before the server registered it.
        let statement = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if let Some(statement) = statements.lock().unwrap().first() {
                    return statement.clone();
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        let request_line = statement.lines().next().unwrap();
        for setting in [
            &format!("query_id={id}"),
            "cancel_http_readonly_queries_on_client_close=1",
            "readonly=1",
            "format_tsv_null_representation=%5CN",
            "bool_true_representation=true",
            "bool_false_representation=false",
            "output_format_tsv_crlf_end_of_line=0",
        ] {
            let query = request_line.split(['?', '&', ' ']);
            assert!(
                query.into_iter().any(|sent| sent == setting),
                "{setting}: {request_line}"
            );
        }
    }

    #[tokio::test]
    async fn a_statement_not_known_to_have_stopped_blocks_the_next_until_it_has() {
        // The kill is refused, then the server's answer is no kill's, then
        // the statement ends.
        let (port, kills, _) = kill_server(
            vec![
                CANT_CANCEL.into(),
                "Code: 497. Not enough privileges\n".into(),
                FINISHED.into(),
            ],
            false,
        )
        .await;
        let session = session_on(port).await;
        let id = drop_mid_run(&session).await;
        drop(session.one_at_a_time.lock().await);
        // Not stopped: its id stays, for a cancel and for the next statement.
        assert_eq!(session.running.lock().unwrap().clone(), Some(id.clone()));

        // The next statement tries again, and runs nothing when it fails.
        let error = session.select_page("SELECT 2", 1).await.unwrap_err();
        assert!(matches!(error, Error::ConnectionLost(_)), "{error:?}");
        assert_eq!(session.running.lock().unwrap().clone(), Some(id.clone()));
        assert_eq!(kills.lock().unwrap().len(), 2);

        // Once it ended, the next statement runs.
        let mut page = Box::pin(session.select_page("SELECT 3", 1));
        let waited = tokio::time::timeout(Duration::from_millis(100), &mut page).await;
        assert!(waited.is_err());
        let kills = kills.lock().unwrap().clone();
        assert_eq!(kills.len(), 3);
        assert!(kills.iter().all(|kill| kill.contains(&format!("'{id}'"))));
        let running = session.running.lock().unwrap().clone().unwrap();
        assert_ne!(running, id);
    }

    #[tokio::test]
    async fn a_statement_cut_off_mid_answer_is_stopped_before_the_next() {
        let (port, kills, _) = kill_server(vec![FINISHED.into()], true).await;
        let session = session_on(port).await;
        let error = session.select_page("SELECT 1", 1).await.unwrap_err();
        assert!(matches!(error, Error::ConnectionLost(_)), "{error:?}");

        // Its `query_id` was kept for the kill, and the next statement
        // waits for it.
        let turn = session.one_at_a_time.lock().await;
        let kills = kills.lock().unwrap().clone();
        assert_eq!(kills.len(), 1, "{kills:?}");
        assert!(
            kills[0].contains("KILL QUERY WHERE query_id = 'tabletist-"),
            "{kills:?}"
        );
        assert_eq!(session.running.lock().unwrap().clone(), None);
        drop(turn);
    }

    /// A server that answers `SELECT 1` with `first`, sent as it is (then
    /// closing the connection with `close`, or leaving it open as one with
    /// more to send does), each kill with [`FINISHED`] once `kills` lets it,
    /// and any other statement with a whole page. Gives its port and the
    /// statements it was sent, in order.
    async fn page_server(
        first: &'static str,
        close: bool,
        kills: Arc<tokio::sync::Semaphore>,
    ) -> (u16, Heard) {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let asked = Heard::default();
        let heard = Arc::clone(&asked);
        tokio::spawn(async move {
            while let Ok((socket, _)) = listener.accept().await {
                let heard = Arc::clone(&heard);
                let kills = Arc::clone(&kills);
                tokio::spawn(async move {
                    let mut socket = BufReader::new(socket);
                    loop {
                        let mut length = 0;
                        loop {
                            let mut line = String::new();
                            if !matches!(socket.read_line(&mut line).await, Ok(1..)) {
                                return;
                            }
                            let line = line.trim_end().to_ascii_lowercase();
                            if let Some(value) = line.strip_prefix("content-length:") {
                                length = value.trim().parse().unwrap();
                            }
                            if line.is_empty() {
                                break;
                            }
                        }
                        let mut sql = vec![0; length];
                        if socket.read_exact(&mut sql).await.is_err() {
                            return;
                        }
                        let sql = String::from_utf8(sql).unwrap();
                        heard.lock().unwrap().push(sql.clone());
                        let body = if sql == "SELECT 1" {
                            let _ = socket.write_all(first.as_bytes()).await;
                            if close {
                                return;
                            }
                            continue;
                        } else if sql.starts_with("KILL") {
                            kills.acquire().await.unwrap().forget();
                            FINISHED.replace("{id}", sql.split('\'').nth(1).unwrap())
                        } else {
                            "x\nUInt8\n2\n".to_owned()
                        };
                        let answer = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
                            body.len()
                        );
                        if socket.write_all(answer.as_bytes()).await.is_err() {
                            return;
                        }
                    }
                });
            }
        });
        (port, asked)
    }

    #[tokio::test]
    async fn an_answer_not_read_to_its_end_is_stopped_before_the_next() {
        // More of each answer was promised and never comes.
        let cases = [
            (
                "a full page",
                "HTTP/1.1 200 OK\r\nContent-Length: 99\r\n\r\nx\nUInt8\n1\n2\n",
                true,
            ),
            (
                "an empty row where none can be",
                "HTTP/1.1 200 OK\r\nContent-Length: 99\r\n\r\nx\nUInt8\n1\n\n",
                false,
            ),
            (
                "names and types that disagree",
                "HTTP/1.1 200 OK\r\nContent-Length: 99\r\n\r\nx\ty\nUInt8\n",
                false,
            ),
            (
                "a row of another width",
                "HTTP/1.1 200 OK\r\nContent-Length: 99\r\n\r\nx\nUInt8\n1\t2\n",
                false,
            ),
        ];
        let soon = Duration::from_secs(4);
        for (case, first, a_page) in cases {
            let kills = Arc::new(tokio::sync::Semaphore::new(0));
            let (port, asked) = page_server(first, false, Arc::clone(&kills)).await;
            let session = session_on(port).await;

            // It comes back while the kill is still unanswered.
            let page = tokio::time::timeout(soon, session.select_page("SELECT 1", 1))
                .await
                .expect(case);
            assert_eq!(page.is_ok(), a_page, "{case}: {page:?}");
            let id = session.running.lock().unwrap().clone().expect(case);
            assert!(session.one_at_a_time.try_lock().is_err(), "{case}");

            // The next waits for the kill, and runs once it is answered.
            let mut next = Box::pin(session.select_page("SELECT 2", 1));
            let waited = tokio::time::timeout(Duration::from_millis(100), &mut next).await;
            assert!(waited.is_err(), "{case}");
            assert!(
                !asked.lock().unwrap().contains(&"SELECT 2".into()),
                "{case}"
            );
            kills.add_permits(1);
            tokio::time::timeout(soon, next).await.expect(case).unwrap();
            let asked = asked.lock().unwrap().clone();
            assert_eq!(asked.len(), 3, "{case}: {asked:?}");
            assert!(
                asked[1].starts_with(&format!("KILL QUERY WHERE query_id = '{id}' SYNC")),
                "{case}: {asked:?}"
            );
            assert_eq!(asked[2], "SELECT 2", "{case}");
        }
    }

    /// Runs `request`, which must not end, until the server of `asked` was
    /// sent `count` statements in all.
    async fn run_until_asked<T: std::fmt::Debug>(
        request: &mut (impl Future<Output = T> + Unpin),
        asked: &Heard,
        count: usize,
    ) {
        tokio::time::timeout(Duration::from_secs(10), async {
            while asked.lock().unwrap().len() < count {
                let waited = tokio::time::timeout(Duration::from_millis(10), &mut *request).await;
                assert!(waited.is_err(), "{waited:?}");
            }
        })
        .await
        .expect("the server was not asked");
    }

    #[tokio::test]
    async fn a_cancel_the_server_does_not_answer_times_out_alone() {
        // It takes the statement and the kill, and answers neither.
        let kills = Arc::new(tokio::sync::Semaphore::new(0));
        let (port, asked) = page_server("", false, kills).await;
        let session = session_on(port).await;
        let mut page = Box::pin(session.select_page("SELECT 1", 1));
        run_until_asked(&mut page, &asked, 1).await;
        assert_eq!(*asked.lock().unwrap(), ["SELECT 1"]);
        let id = session.running.lock().unwrap().clone().unwrap();

        let canceller = session.canceller();
        let mut cancel = Box::pin(canceller.cancel());
        run_until_asked(&mut cancel, &asked, 2).await;
        assert!(asked.lock().unwrap()[1].contains(&format!("'{id}' ASYNC")));

        // The server has the kill: from here only the clock moves.
        tokio::time::pause();
        let cancelled = tokio::time::timeout(STOP_TIMEOUT * 2, &mut cancel)
            .await
            .expect("the cancel has no end");
        assert_eq!(cancelled, Err(Error::Timeout));
        // The statement goes on, however long, and can be cancelled again.
        let waited = tokio::time::timeout(Duration::from_secs(3600), &mut page).await;
        assert!(waited.is_err());
        assert_eq!(session.running.lock().unwrap().clone(), Some(id));
    }

    #[tokio::test]
    async fn an_error_cut_short_says_nothing_of_the_statement() {
        // Whole, it is the server's error, and the statement ended.
        let whole = "HTTP/1.1 500 Internal Server Error\r\n\
             X-ClickHouse-Exception-Code: 159\r\nContent-Length: 10\r\n\r\nCode: 159.";
        let kills = Arc::new(tokio::sync::Semaphore::new(0));
        let (port, asked) = page_server(whole, false, kills).await;
        let session = session_on(port).await;
        let error = session.select_page("SELECT 1", 1).await.unwrap_err();
        assert_eq!(error, Error::Timeout);
        assert_eq!(session.running.lock().unwrap().clone(), None);
        session.select_page("SELECT 2", 1).await.unwrap();
        assert_eq!(*asked.lock().unwrap(), ["SELECT 1", "SELECT 2"]);

        // Cut, by its length or before its last chunk, it is a lost
        // connection: stopped before the next, and not sent again.
        for cut in [
            "HTTP/1.1 500 Internal Server Error\r\n\
             X-ClickHouse-Exception-Code: 159\r\nContent-Length: 99\r\n\r\nCode: 159.",
            "HTTP/1.1 500 Internal Server Error\r\n\
             X-ClickHouse-Exception-Code: 159\r\nTransfer-Encoding: chunked\r\n\r\n\
             a\r\nCode: 159.\r\n",
        ] {
            let kills = Arc::new(tokio::sync::Semaphore::new(0));
            let (port, asked) = page_server(cut, true, Arc::clone(&kills)).await;
            let session = session_on(port).await;
            let error = session.select_page("SELECT 1", 1).await.unwrap_err();
            assert!(matches!(error, Error::ConnectionLost(_)), "{error:?}");
            let id = session.running.lock().unwrap().clone().unwrap();
            assert!(session.one_at_a_time.try_lock().is_err());
            kills.add_permits(1);
            session.select_page("SELECT 2", 1).await.unwrap();
            let asked = asked.lock().unwrap().clone();
            assert_eq!(asked.len(), 3, "{asked:?}");
            assert_eq!([&asked[0], &asked[2]], ["SELECT 1", "SELECT 2"]);
            assert!(
                asked[1].starts_with(&format!("KILL QUERY WHERE query_id = '{id}' SYNC")),
                "{asked:?}"
            );
        }
    }

    #[tokio::test]
    async fn an_answer_read_to_its_end_needs_no_kill() {
        let cases = [
            (
                "a page",
                "HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nx\nUInt8\n1\n",
                false,
            ),
            (
                "a page in chunks",
                "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n\
                 a\r\nx\nUInt8\n1\n\r\n0\r\n\r\n",
                false,
            ),
            (
                "no columns",
                "HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n",
                false,
            ),
            (
                "an error",
                "HTTP/1.1 404 Not Found\r\nX-ClickHouse-Exception-Code: 60\r\n\
                 Content-Length: 9\r\n\r\nCode: 60.",
                false,
            ),
            (
                // As 25.8 ends it: the connection closes with no last chunk.
                "an error among the rows",
                "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n\
                 a\r\nx\nUInt8\n1\n\r\n1a\r\n__exception__\r\nCode: 395.\n\r\n",
                true,
            ),
        ];
        for (case, first, close) in cases {
            // A kill would never be answered.
            let kills = Arc::new(tokio::sync::Semaphore::new(0));
            let (port, asked) = page_server(first, close, kills).await;
            let session = session_on(port).await;
            let page = session.select_page("SELECT 1", 1).await;
            assert_eq!(page.is_ok(), case.starts_with("a page"), "{case}: {page:?}");
            assert!(
                !matches!(page, Err(Error::ConnectionLost(_))),
                "{case}: {page:?}"
            );
            assert_eq!(session.running.lock().unwrap().clone(), None, "{case}");
            assert!(session.one_at_a_time.try_lock().is_ok(), "{case}");
            session.select_page("SELECT 2", 1).await.unwrap();
            assert_eq!(*asked.lock().unwrap(), ["SELECT 1", "SELECT 2"], "{case}");
        }
    }

    #[tokio::test]
    async fn a_kill_that_found_nothing_is_confirmed_by_a_count() {
        // 25.8 answers with no byte where nothing matches, not with names.
        for nothing in ["", KILL_NAMES] {
            let (port, asked, _) =
                kill_server(vec![nothing.into(), counted(SERVER, 0, 1)], false).await;
            let session = session_on(port).await;
            let id = drop_mid_run(&session).await;
            drop(session.one_at_a_time.lock().await);
            assert_eq!(session.running.lock().unwrap().clone(), None, "{nothing:?}");
            let asked = asked.lock().unwrap().clone();
            assert_eq!(asked.len(), 2, "{asked:?}");
            assert!(
                asked[1].ends_with(&format!(
                    "SELECT toString(serverUUID()), countIf(query_id = '{id}'), \
                     countIf(query_id = currentQueryID()) FROM system.processes \
                     WHERE query_id = '{id}' OR query_id = currentQueryID() \
                     FORMAT TabSeparated"
                )),
                "{asked:?}"
            );
            // Neither answer is read right with `\r\n`, which a user's
            // profile may ask for.
            let settings = |request: &str| -> Vec<String> {
                let query = request.split(' ').nth(1).unwrap().split_once('?').unwrap();
                query.1.split('&').map(str::to_owned).collect()
            };
            let lines_end = "output_format_tsv_crlf_end_of_line=0";
            assert_eq!(settings(&asked[0]), [lines_end]);
            assert_eq!(settings(&asked[1]), ["extremes=0", lines_end]);
        }
    }

    #[tokio::test]
    async fn an_answer_that_does_not_show_the_end_keeps_the_statement() {
        let long = format!(
            "{KILL_NAMES}finished\t{{id}}\tu\t{}\n",
            "x".repeat(64 * 1024)
        );
        let none = counted(SERVER, 0, 1);
        let cases: [(&str, Vec<String>); 16] = [
            ("still counted", vec!["".into(), counted(SERVER, 1, 1)]),
            (
                "a count that misses itself",
                vec!["".into(), counted(SERVER, 0, 0)],
            ),
            (
                "another server's count",
                vec![
                    "".into(),
                    counted("11111111-c12a-49aa-9bc1-73c64d3921bf", 0, 1),
                ],
            ),
            ("a count of no server's", vec!["".into(), counted("", 0, 1)]),
            ("a count alone", vec!["".into(), "0\n".into()]),
            ("a blank count", vec!["".into(), "".into()]),
            (
                "a count with no end",
                vec!["".into(), none.trim_end().to_owned()],
            ),
            ("a count and more", vec!["".into(), format!("{none}{none}")]),
            (
                "a count cut short",
                vec![
                    "".into(),
                    format!("HTTP/1.1 200 OK\r\nContent-Length: 90\r\n\r\n{none}"),
                ],
            ),
            ("a blank line", vec!["\n".into(), none.clone()]),
            (
                "names cut short",
                vec!["kill_status\tquery".into(), none.clone()],
            ),
            (
                "a kill cut before any row",
                vec![
                    "HTTP/1.1 200 OK\r\nContent-Length: 90\r\n\r\n".into(),
                    none.clone(),
                ],
            ),
            (
                // No length was promised, so only the row shows the cut.
                "a row cut short",
                vec![format!(
                    "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n{KILL_NAMES}finished\t{{id}}\tu\tSEL"
                )],
            ),
            (
                "a row of another width",
                vec![format!("{KILL_NAMES}finished\t{{id}}\n")],
            ),
            (
                "another statement's row",
                vec![format!(
                    "{KILL_NAMES}finished\ttabletist-0-1\tu\tSELECT 1\n"
                )],
            ),
            ("a row past the cap", vec![long]),
        ];
        for (case, answers) in cases {
            let (port, _, _) = kill_server(answers, false).await;
            let session = session_on(port).await;
            let id = drop_mid_run(&session).await;
            drop(session.one_at_a_time.lock().await);
            assert_eq!(session.running.lock().unwrap().clone(), Some(id), "{case}");
        }
    }

    /// A session no check has told its server takes no count's word.
    #[tokio::test]
    async fn an_unchecked_session_takes_no_count_for_an_end() {
        let (port, asked, _) = kill_server(vec!["".into(), counted(SERVER, 0, 1)], false).await;
        let mut session = session_on(port).await;
        Arc::get_mut(&mut session.http).unwrap().server = OnceLock::new();
        let id = drop_mid_run(&session).await;
        drop(session.one_at_a_time.lock().await);
        assert_eq!(session.running.lock().unwrap().clone(), Some(id));
        assert_eq!(asked.lock().unwrap().len(), 1);
    }

    /// Against the server of TABLETIST_TEST_CLICKHOUSE_URL, if it is set.
    #[tokio::test]
    async fn a_server_that_runs_nothing_under_an_id_needs_no_stopping() {
        let Ok(url) = std::env::var("TABLETIST_TEST_CLICKHOUSE_URL") else {
            eprintln!("skipped: TABLETIST_TEST_CLICKHOUSE_URL is not set");
            return;
        };
        let url = url::Url::parse(&url).unwrap();
        let endpoint = Endpoint {
            host: url.host_str().unwrap().to_owned(),
            port: url.port().unwrap(),
            via: None,
            tls: TlsMode::Disable,
            ca_file: None,
        };
        let login = Login {
            user: url.username().to_owned(),
            password: url.password().unwrap_or_default().to_owned(),
            database: url.path().trim_start_matches('/').to_owned(),
        };
        let session = Session::connect(endpoint, login).await.unwrap();
        assert!(stop(&session.http, &query_id()).await.is_err());
        session.check().await.unwrap();
        stop(&session.http, &query_id()).await.unwrap();
    }

    /// The compose SSH server and its password, from
    /// TABLETIST_TEST_SSH_URL (`ssh://user:password@host:port`), or `None`.
    /// Only with TABLETIST_TEST_CLICKHOUSE_URL set too: the PostgreSQL and
    /// MySQL suites set the SSH variable without starting ClickHouse.
    fn ssh() -> Option<(SshSpec, Secrets)> {
        if std::env::var_os("TABLETIST_TEST_CLICKHOUSE_URL").is_none() {
            eprintln!("skipped: TABLETIST_TEST_CLICKHOUSE_URL is not set");
            return None;
        }
        let Ok(url) = std::env::var("TABLETIST_TEST_SSH_URL") else {
            eprintln!("skipped: TABLETIST_TEST_SSH_URL is not set");
            return None;
        };
        let url = url::Url::parse(&url).unwrap();
        Some((
            SshSpec {
                host: url.host_str().unwrap().to_owned(),
                port: url.port(),
                user: url.username().to_owned(),
                auth: SshAuth::Password,
            },
            Secrets {
                ssh_password: url.password().map(str::to_owned),
                ..Secrets::default()
            },
        ))
    }

    /// A tunnel to `clickhouse:port` in the compose network, trusting the
    /// SSH server's key as the app does: from the first refusal.
    async fn tunnel(ssh: &SshSpec, secrets: &Secrets, port: u16) -> Tunnel {
        let error = match Tunnel::open(ssh, "clickhouse", port, secrets, &HostKeys::default()).await
        {
            Ok(_) => panic!("the host key was trusted before it was learned"),
            Err(error) => error,
        };
        let Error::Ssh {
            stage:
                SshStage::HostKeyUnknown {
                    host,
                    port: ssh_port,
                    fingerprint,
                },
            ..
        } = error
        else {
            panic!("{error:?}");
        };
        let mut keys = HostKeys::default();
        keys.trust(&host, ssh_port, &fingerprint);
        Tunnel::open(ssh, "clickhouse", port, secrets, &keys)
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn a_tunnel_carries_the_session_and_tls_checks_the_real_host() {
        let Some((ssh, secrets)) = ssh() else { return };
        let login = Login {
            user: "tabletist".into(),
            password: "tabletist".into(),
            database: "tabletist".into(),
        };

        let plain = tunnel(&ssh, &secrets, 8123).await;
        let endpoint = Endpoint {
            host: "clickhouse".into(),
            port: 8123,
            via: Some(plain.port),
            tls: TlsMode::Disable,
            ca_file: None,
        };
        let session = Session::connect(endpoint, login.clone()).await.unwrap();
        assert!(!session.server_version().await.unwrap().is_empty());

        // The certificate names `clickhouse`, not 127.0.0.1 where the
        // tunnel listens: verify-full passes only by the real host's name.
        let tls = tunnel(&ssh, &secrets, 8443).await;
        let ca_file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../compose/clickhouse/ca.pem");
        let endpoint = Endpoint {
            host: "clickhouse".into(),
            port: 8443,
            via: Some(tls.port),
            tls: TlsMode::VerifyFull,
            ca_file: Some(ca_file),
        };
        let session = Session::connect(endpoint, login).await.unwrap();
        assert!(session.is_encrypted());
        assert!(!session.server_version().await.unwrap().is_empty());
    }
}
