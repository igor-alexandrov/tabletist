//! `tabletist connections`, `schemas`, `tables`, `describe`, `search`,
//! `capabilities` and `query`: the connections agents may use, from a
//! terminal or a script.
//!
//! Each command is a client of the running app, as `tabletist mcp` is: it
//! reaches the app's endpoint (`crate::endpoint`), proves the key, asks
//! one [`Request`] and reads one [`Response`]. It never reads a password,
//! the connections file or a database itself, and it has an agent's
//! rights, no more: the app's agent server answers it as it answers an
//! agent, and writes each call to the same log.
//!
//! It runs before the logger, the settings and the window. stdout has the
//! answer and nothing else; why a command failed goes to stderr, and its
//! exit code says what kind of failure it was ([`exit`]).
//!
//! The front end, the formats and the exit codes are `tabletist_cli`'s,
//! shared with the standalone command line, and re-exported here; this
//! module asks the app ([`DesktopAsker`]).

pub mod doctor;
pub use tabletist_cli::output;

pub use tabletist_cli::front::*;

/// The Agent Skill that teaches the command line, whose marked part is
/// what Settings' Copy agent instructions copies.
const SKILL: &str = include_str!("../../../skills/tabletist/SKILL.md");

/// The skill's agent instructions, with `word` (see
/// `endpoint::CommandLine`) for each `tabletist` that names the program:
/// one source for the skill and the button.
pub fn agent_instructions(word: &str) -> String {
    let marked = SKILL
        .split_once("<!-- agent-instructions:start -->")
        .and_then(|(_, rest)| rest.split_once("<!-- agent-instructions:end -->"))
        .map_or("", |(marked, _)| marked)
        .trim();
    if word == "tabletist" {
        return marked.to_owned();
    }
    marked
        .replace("`tabletist`", &format!("`{word}`"))
        .replace("`tabletist ", &format!("`{word} "))
}

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use tabletist_access::wire::{self, Request, Response};

use crate::endpoint::reach::Unreached;

/// Runs a command to its end against the running app, and says how it
/// ended.
pub fn main(invocation: Invocation) -> ExitCode {
    let dir = invocation
        .endpoint
        .clone()
        .unwrap_or_else(|| crate::paths::AppDirs::discover().agents_dir());
    tabletist_cli::front::main(invocation, DesktopAsker { dir })
}

/// Asks the running app, through its endpoint in `dir`.
pub struct DesktopAsker {
    pub dir: PathBuf,
}

impl Asker for DesktopAsker {
    async fn ask(&self, request: &Request) -> Outcome {
        let asked = ask(&self.dir, request).await;
        #[cfg(any(unix, windows))]
        if matches!(&asked, Outcome::Failed(failed) if failed.code == "not_running") {
            return instead(&self.dir, request, asked).await;
        }
        asked
    }

    #[cfg(any(unix, windows))]
    async fn note(&self, response: &Response) -> Option<String> {
        let pending = tabletist_access::proposals::Status::Pending.key();
        match response {
            Response::Proposal { proposal } if proposal.status == pending => {}
            _ => return None,
        }
        reviewer(&self.dir).await
    }
}

/// What the person can do to see a proposal that a background service with
/// no window open holds. Asking changes nothing, and opens nothing.
#[cfg(any(unix, windows))]
async fn reviewer(dir: &Path) -> Option<String> {
    use crate::control::{self, Ask, ReviewCode, Told};
    let asked = tokio::time::timeout(REACH_TIME, control::ask(dir, Ask::Status {}));
    let Ok(Ok(Told::Status(status))) = asked.await else {
        return None;
    };
    if status.desktops > 0 {
        return None;
    }
    Some(
        match status.review_why {
            None => {
                "No Tabletist window is open to review it. The person can open Tabletist: the \
                 background service opens a window that shows it."
            }
            Some(ReviewCode::NoDisplay) => {
                "The background service was started with no display and cannot open a window to \
                 review it. The person can stop the service, which discards what waits, and \
                 start it from a desktop session."
            }
            Some(ReviewCode::NotSupported) => {
                "The background service opens no window on this system, so nobody can approve it \
                 there. The person can stop the service, which discards what waits, and serve \
                 from Tabletist's own window."
            }
        }
        .to_owned(),
    )
}

/// What a request that found nobody comes to: a background service that is
/// paused takes none, and says why when it is asked how it is. Where it
/// says that it serves, it came back in between, and the request is made
/// once more. Asking changes nothing, and nothing is started.
#[cfg(any(unix, windows))]
async fn instead(dir: &Path, request: &Request, asked: Outcome) -> Outcome {
    use crate::control::{self, Ask, State, Told};
    let Ok(Told::Status(status)) = control::ask(dir, Ask::Status {}).await else {
        return asked;
    };
    match (status.state, status.why) {
        (State::Serving, _) => ask(dir, request).await,
        (State::Paused, Some(why)) => Outcome::Failed(Failed::new(
            "not_running",
            format!("Tabletist's background service is paused. {}", why.said()),
        )),
        (State::Paused, None) | (State::Stopping, _) => asked,
    }
}

/// [`ask`], and nothing more where nobody answers.
#[cfg(any(unix, windows))]
pub(crate) async fn ask_at(dir: &Path, request: &Request) -> Outcome {
    ask(dir, request).await
}

/// How long a command tries the endpoint: the app may be starting.
const REACH_TIME: Duration = Duration::from_millis(500);

/// The most bytes of the app's answer: an answer is kept under 256 kB of
/// JSON, which the wire writes in more words.
const MAX_RESPONSE: u64 = 64 * 1024 * 1024;

/// What a command says when the app could not be reached.
fn unreached(unreached: Unreached) -> Failed {
    match unreached {
        Unreached::NotRunning => Failed::new(
            "not_running",
            "Tabletist is not running, or programmatic access is off in it. Open Tabletist \
             and turn on Allow programmatic access in Settings › Agents, then try again. To \
             serve programs with no window, the person can run `tabletist service start`.",
        ),
        Unreached::Busy => Failed::new("endpoint_busy", crate::endpoint::BUSY),
        Unreached::NotProven => Failed::new(
            "not_proven",
            "What answered at Tabletist's endpoint did not prove it holds Tabletist's key, and \
             was told nothing. Open Tabletist, then try again.",
        ),
        Unreached::NoAnswer => Failed::new("no_answer", "Tabletist did not answer."),
        // The app's own words: too many agents connected, or stopping.
        Unreached::Refused(said) => Failed::new("endpoint_busy", said),
    }
}

/// The revision of the protocol (`wire::REVISION`) that first had
/// `request`: an app of an older one is not asked it.
fn needs(request: &Request) -> u32 {
    request.revision()
}

/// Reaches the app, asks `request`, and reads the answer.
#[cfg(any(unix, windows))]
async fn ask(dir: &Path, request: &Request) -> Outcome {
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt};
    // Too long for the app to read: said before anything is sent.
    let line = match line(request) {
        Ok(line) => line,
        Err(failed) => return Outcome::Failed(failed),
    };
    let (stream, answer) = match crate::endpoint::reach::greet_telling(
        dir,
        Some(crate::endpoint::Client::Cli),
        // Published queries are told to a session of revision 3.
        Some(wire::REVISION),
        REACH_TIME,
    )
    .await
    {
        Ok(greeted) => greeted,
        Err(not) if not.proven => return Outcome::Broke(unreached(not.why)),
        Err(not) => return Outcome::Failed(unreached(not.why)),
    };
    match answer {
        crate::endpoint::Answer::Cli { protocol, revision }
            if protocol == wire::PROTOCOL && revision < needs(request) =>
        {
            return Outcome::Broke(Failed::new(
                "app_too_old",
                "The Tabletist that is running is older than this command, and cannot answer \
                 it. Update Tabletist, or quit it and open it again after an update.",
            ));
        }
        crate::endpoint::Answer::Cli { protocol, .. } if protocol == wire::PROTOCOL => {}
        crate::endpoint::Answer::Cli { .. } => {
            return Outcome::Broke(Failed::new(
                "app_too_new",
                "The Tabletist that is running speaks a later version of the command line's \
                 protocol. Run the tabletist that came with it.",
            ));
        }
        // An app from before the command line: it took this for an agent.
        crate::endpoint::Answer::Ok
        | crate::endpoint::Answer::Prove { .. }
        | crate::endpoint::Answer::Refused(_) => {
            return Outcome::Broke(Failed::new(
                "app_too_old",
                "The Tabletist that is running is older than this command. Quit Tabletist and \
                 open it again, then try again.",
            ));
        }
    }
    let (reader, mut writer) = tokio::io::split(stream);
    let lost = |what: &str| {
        Outcome::Broke(Failed::new(
            "transport",
            format!("The connection to Tabletist {what}."),
        ))
    };
    if writer.write_all(&line).await.is_err() || writer.flush().await.is_err() {
        return lost("closed before the request was sent");
    }
    // The writing half stays open: its end would tell the app that the
    // command is gone, which stops the call.
    let mut reader = tokio::io::BufReader::new(reader).take(MAX_RESPONSE);
    let mut answer = Vec::new();
    match reader.read_until(b'\n', &mut answer).await {
        Ok(0) => return lost("closed before it answered"),
        Ok(_) if answer.last() == Some(&b'\n') => {}
        Ok(_) => return lost("closed half way through its answer"),
        Err(_) => return lost("broke"),
    }
    drop(writer);
    match serde_json::from_slice::<Response>(&answer) {
        Ok(response) => Outcome::Answered(Box::new(response)),
        Err(_) => Outcome::Broke(Failed::new(
            "transport",
            "Tabletist's answer could not be read. Run the tabletist that came with the app.",
        )),
    }
}

/// Nothing to reach here (`endpoint::AVAILABLE`).
#[cfg(not(any(unix, windows)))]
async fn ask(_dir: &Path, _request: &Request) -> Outcome {
    let _ = (REACH_TIME, MAX_RESPONSE, unreached);
    Outcome::Failed(Failed::new(
        "not_running",
        "Agents cannot reach Tabletist on this system.",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_agent_instructions_name_the_program_as_a_shell_finds_it() {
        let plain = agent_instructions("tabletist");
        assert!(plain.starts_with("To read a database"), "{plain}");
        assert!(plain.contains("`tabletist doctor --format json`"));
        assert!(!plain.contains("<!--"));
        let path = "'/Users/ada/My Apps/tabletist'";
        let named = agent_instructions(path);
        assert!(named.contains(&format!("`{path} doctor --format json`")));
        assert!(named.contains(&format!("use the `{path}` command")));
        assert!(!named.contains("`tabletist"), "{named}");
        // Tabletist, the app, keeps its name.
        assert!(named.contains("in Tabletist"));
    }

    /// A command line greets as revision 3, and asks an app of revision 2
    /// nothing of published queries: `app_too_old`, before a request is
    /// sent. Asked what that app knows, it asks it as before.
    #[cfg(unix)]
    #[tokio::test]
    async fn an_app_of_revision_two_is_asked_no_published_query() {
        for (request, refused) in [
            (
                Request::Run(wire::RunAsked {
                    connection: "Bookshop · dev".into(),
                    query: "monthly_revenue".into(),
                    publication: String::new(),
                    values: wire::Values::default(),
                    asked: tabletist_access::Asked::default(),
                }),
                true,
            ),
            (
                Request::Queries(wire::QueriesAsked {
                    connection: "Bookshop · dev".into(),
                }),
                true,
            ),
            (Request::Connections, false),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let at = dir.path().join("run");
            let app = crate::endpoint::reach::testing::app_of_revision(&at, 2).await;
            let invocation = Invocation {
                request,
                format: Some(Format::Json),
                endpoint: Some(at.clone()),
                pins: Pins::default(),
            };
            let outcome = asked(&DesktopAsker { dir: at.clone() }, &invocation).await;
            let (said, sent) = app.await.unwrap();
            assert_eq!(said, Some(wire::REVISION));
            match refused {
                true => {
                    assert!(
                        matches!(&outcome, Outcome::Broke(failed) if failed.code == "app_too_old"),
                        "{outcome:?}"
                    );
                    assert!(!sent);
                }
                false => assert!(sent, "{outcome:?}"),
            }
        }
    }

    /// An app of the first revision is asked what it knows, and never a
    /// search or a status, which it would refuse as a request it cannot
    /// read.
    #[test]
    fn a_request_says_the_revision_it_needs() {
        let asked = tabletist_access::search::Asked {
            pattern: "order".into(),
            ..Default::default()
        };
        assert_eq!(needs(&Request::Connections), 1);
        assert_eq!(
            needs(&Request::Describe {
                connection: "Bookshop".into(),
                table: "orders".into(),
            }),
            1
        );
        assert_eq!(
            needs(&Request::Search {
                connection: "Bookshop".into(),
                asked,
            }),
            2
        );
        assert_eq!(needs(&Request::Status), 2);
        // A published query is asked of an app of revision 3 only: an
        // older one is `app_too_old` before anything is sent.
        let inspect = Request::Inspect(wire::InspectAsked {
            connection: "Bookshop".into(),
            query: "monthly_revenue".into(),
        });
        assert_eq!(needs(&inspect), 3);
        const { assert!(wire::REVISION >= 2) };
    }

    /// The command line against the app's own agent server, on an endpoint
    /// of its own: the greeting, the gateway, the log.
    #[cfg(any(unix, windows))]
    mod served {
        use std::path::PathBuf;
        use std::time::{Duration, Instant};

        use serde_json::{Value as Json, json};
        use tabletist_access::wire::{Request, Response};
        use tabletist_access::{Asked, Cell};

        use super::super::{Outcome, ask};
        use crate::backend::{AgentsCommand, AgentsEvent, Backend, Command, Event, Waker};
        use crate::connections::{
            AgentAccess, Agents as AgentSettings, ConnectionId, PasswordMode, SavedConnection,
        };
        use crate::env::Environment;
        use crate::secrets::Keyring;

        const WAIT: Duration = Duration::from_secs(20);

        /// In the database file's name, which nothing a command is told may
        /// hold.
        const MARKER: &str = "PRIVATE-cli-7f3a";

        fn saved(
            id: &str,
            name: &str,
            access: AgentAccess,
            path: &std::path::Path,
        ) -> SavedConnection {
            SavedConnection {
                id: ConnectionId(id.into()),
                name: name.into(),
                group: None,
                environment: Environment::Dev,
                // A person may write here: an agent's session never does.
                read_only: Some(false),
                password: PasswordMode::None,
                ssh_secret: PasswordMode::None,
                password_command: Vec::new(),
                spec: tabletist_db::ConnectSpec::sqlite(path),
                agents: AgentSettings {
                    access,
                    ..AgentSettings::default()
                },
            }
        }

        /// The app's agent server, serving `saved` at an endpoint of its
        /// own.
        struct App {
            backend: Backend,
            dir: tempfile::TempDir,
            runtime: tokio::runtime::Runtime,
        }

        impl App {
            fn start(saved: impl FnOnce(&std::path::Path) -> Vec<SavedConnection>) -> Self {
                Self::start_with(|file| crate::backend::agentable(&saved(file)))
            }

            /// The app, letting agents use `connections`, made for the
            /// Bookshop's file. The file's name is in nothing a command
            /// is told ([`MARKER`]).
            fn start_with(
                connections: impl FnOnce(&std::path::Path) -> Vec<crate::backend::Agentable>,
            ) -> Self {
                let dir = tempfile::tempdir().unwrap();
                let file = dir.path().join(format!("{MARKER}.db"));
                tabletist_db::fixtures::write_sqlite_bookshop(&file).unwrap();
                let mut app = Self {
                    runtime: tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                        .unwrap(),
                    backend: Backend::start_with(Waker::default(), Keyring::memory()),
                    dir,
                };
                app.policy(connections(&file));
                app.backend.send(Command::Agents(AgentsCommand::Start {
                    log: app.dir.path().join("agents.sqlite3"),
                    log_days: 30,
                    endpoint: Some(app.dir.path().join("run")),
                }));
                loop {
                    match app.backend.wait(WAIT) {
                        Some(Event::Agents(AgentsEvent::Started { .. })) => break,
                        Some(Event::Agents(AgentsEvent::Failed(why))) => panic!("{why}"),
                        Some(_) => {}
                        None => panic!("the server did not start"),
                    }
                }
                app
            }

            /// What agents may use from now on.
            fn policy(&mut self, connections: Vec<crate::backend::Agentable>) {
                self.backend.send(Command::Agents(AgentsCommand::Policy {
                    connections,
                    offered: Vec::new(),
                    host_keys: tabletist_db::HostKeys::default(),
                    notes: crate::backend::NotesById::new(),
                }));
            }

            /// The Bookshop's file.
            fn file(&self) -> PathBuf {
                self.dir.path().join(format!("{MARKER}.db"))
            }

            fn endpoint(&self) -> PathBuf {
                self.dir.path().join("run")
            }

            fn ask(&self, request: Request) -> Response {
                asked(&self.endpoint(), &request)
            }

            fn query(&self, sql: &str, params: Vec<Json>, asked: Asked) -> Response {
                self.ask(Request::Query {
                    connection: "Bookshop · dev".into(),
                    sql: sql.into(),
                    params,
                    asked,
                })
            }

            /// The calls in the log, the newest first, once `count` are.
            fn logged(&self, count: usize) -> Vec<tabletist_access::Entry> {
                let path = self.dir.path().join("agents.sqlite3");
                let deadline = Instant::now() + WAIT;
                loop {
                    let calls = self.runtime.block_on(async {
                        let log = tabletist_access::Log::open_to_read(&path).unwrap().unwrap();
                        log.latest(100).await.unwrap()
                    });
                    if calls.len() >= count {
                        return calls;
                    }
                    assert!(
                        Instant::now() < deadline,
                        "{} calls in the log, and {count} were awaited",
                        calls.len()
                    );
                    std::thread::sleep(Duration::from_millis(20));
                }
            }

            /// Speaks MCP on the same endpoint: see [`mcp_on`].
            fn mcp(&self, tool: &str, arguments: Json) -> Json {
                mcp_on(&self.endpoint(), tool, arguments)
            }
        }

        /// What a command is answered at `endpoint`, on a runtime of its
        /// own. Nothing in it names the Bookshop's file.
        fn asked(endpoint: &std::path::Path, request: &Request) -> Response {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            match runtime.block_on(ask(endpoint, request)) {
                Outcome::Answered(response) => {
                    let said = serde_json::to_string(&response).unwrap();
                    assert!(!said.contains(MARKER), "{said}");
                    *response
                }
                other => panic!("{other:?}"),
            }
        }

        /// Speaks MCP at `endpoint`, as `tabletist mcp` relays an agent: one
        /// tool call, its result's JSON, or a refusal's code and sentence.
        fn mcp_on(endpoint: &std::path::Path, tool: &str, arguments: Json) -> Json {
            use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            runtime.block_on(async {
                let (stream, answer) =
                    crate::endpoint::reach::greet(endpoint, None, Duration::from_secs(2))
                        .await
                        .unwrap();
                assert_eq!(answer, crate::endpoint::Answer::Ok);
                let (read, mut write) = tokio::io::split(stream);
                let mut lines = tokio::io::BufReader::new(read).lines();
                let messages = [
                    json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
                        "protocolVersion": "2025-06-18",
                        "capabilities": {},
                        "clientInfo": { "name": "test", "version": "1" },
                    }}),
                    json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
                    json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {
                        "name": tool, "arguments": arguments,
                    }}),
                ];
                let mut last = Json::Null;
                for message in messages {
                    write
                        .write_all(format!("{message}\n").as_bytes())
                        .await
                        .unwrap();
                    if message.get("id").is_some() {
                        let line = lines.next_line().await.unwrap().unwrap();
                        last = serde_json::from_str(&line).unwrap();
                    }
                }
                // A refusal is said in a sentence, with its code beside it.
                if last["result"]["isError"] == json!(true) {
                    return last["result"]["structuredContent"].clone();
                }
                let text = last["result"]["content"][0]["text"]
                    .as_str()
                    .unwrap()
                    .to_owned();
                serde_json::from_str(&text).unwrap()
            })
        }

        fn shop(path: &std::path::Path) -> Vec<SavedConnection> {
            let mut masked = saved("shop", "Bookshop", AgentAccess::Read, path);
            masked.agents.tables =
                tabletist_db::agent::Tables::AllExcept(vec!["book_covers".parse().unwrap()]);
            masked.agents.masked = vec!["customers.email".parse().unwrap()];
            vec![
                masked,
                saved("off", "Ledger", AgentAccess::Off, path),
                saved("other", "Second shop", AgentAccess::Read, path),
            ]
        }

        fn refused(response: &Response) -> (&str, &str) {
            match response {
                Response::Refused { code, message } => (code, message),
                other => panic!("{other:?}"),
            }
        }

        #[test]
        fn the_command_line_reads_what_an_agent_may_and_nothing_more() {
            let app = App::start(shop);
            // Only the connections open to agents, by the names MCP has.
            let Response::Connections { connections, .. } = app.ask(Request::Connections) else {
                panic!()
            };
            let names: Vec<&str> = connections.iter().map(|info| info.name.as_str()).collect();
            assert_eq!(names, ["Bookshop · dev", "Second shop · dev"]);
            assert_eq!(connections[0].person.hidden, ["book_covers"]);
            assert!(!connections[0].capabilities.write);

            // An Off connection and one that is not there answer alike.
            let off = app.ask(Request::Schemas {
                connection: "Ledger · dev".into(),
            });
            let none = app.ask(Request::Schemas {
                connection: "Nothing".into(),
            });
            assert_eq!(refused(&off).0, "unknown_connection");
            assert_eq!(refused(&none).0, "unknown_connection");
            assert_eq!(
                refused(&off).1.replace("Ledger · dev", "X"),
                refused(&none).1.replace("Nothing", "X")
            );

            let Response::Schemas { schemas } = app.ask(Request::Schemas {
                connection: "Bookshop · dev".into(),
            }) else {
                panic!()
            };
            assert_eq!(schemas.home.as_deref(), Some("main"));

            // The hidden table is not listed.
            let Response::Tables { schema, tables } = app.ask(Request::Tables {
                connection: "Bookshop · dev".into(),
                schema: None,
            }) else {
                panic!()
            };
            assert_eq!(schema, "main");
            let listed: Vec<&str> = tables.iter().map(|object| object.name.as_str()).collect();
            assert!(
                listed.contains(&"books") && !listed.contains(&"book_covers"),
                "{listed:?}"
            );
            let unknown = app.ask(Request::Tables {
                connection: "Bookshop · dev".into(),
                schema: Some("elsewhere".into()),
            });
            assert_eq!(refused(&unknown).0, "unknown_schema");

            // Described, the masked column says nothing of its values.
            let Response::Described { table } = app.ask(Request::Describe {
                connection: "Bookshop · dev".into(),
                table: "customers".into(),
            }) else {
                panic!()
            };
            let email = table
                .columns
                .iter()
                .find(|column| column.name == "email")
                .unwrap();
            assert!(email.masked && email.comment.is_none() && email.default.is_none());
            for (table, code) in [
                ("book_covers", "table_hidden"),
                ("nothing", "unknown_table"),
            ] {
                let response = app.ask(Request::Describe {
                    connection: "Bookshop · dev".into(),
                    table: table.into(),
                });
                assert_eq!(refused(&response).0, code, "{table}");
            }

            // A read, its values bound, within the least of the limits.
            let Response::Rows { rows } = app.query(
                "SELECT id, title, price FROM books WHERE id > ? ORDER BY id",
                vec![json!(2)],
                Asked {
                    rows: Some(3),
                    timeout_ms: None,
                },
            ) else {
                panic!()
            };
            assert_eq!(rows.rows.len(), 3);
            assert_eq!(rows.rows[0][0], Cell::Int(3));
            assert_eq!(rows.cut, Some(tabletist_access::Cut::RowLimit));
            // Asking for more than the connection allows is the connection's.
            let Response::Rows { rows } = app.query(
                "SELECT id FROM books",
                Vec::new(),
                Asked {
                    rows: Some(1_000_000),
                    timeout_ms: Some(3_600_000),
                },
            ) else {
                panic!()
            };
            assert_eq!(rows.rows.len(), 12);
            // A masked column answers •••.
            let Response::Rows { rows } = app.query(
                "SELECT name, email FROM customers LIMIT 1",
                Vec::new(),
                Asked::default(),
            ) else {
                panic!()
            };
            assert!(rows.columns[1].masked);
            assert_eq!(
                rows.rows[0][1],
                Cell::Text(tabletist_db::agent::MASKED.into())
            );

            // What an agent may not run, the command line may not either.
            for (sql, code) in [
                ("DELETE FROM books", "not_read_only"),
                ("SELECT 1; SELECT 2", "too_many_statements"),
                ("SELECT * FROM book_covers", "table_hidden"),
                (
                    "SELECT name FROM customers WHERE email = 'a'",
                    "masked_column_used",
                ),
            ] {
                let response = app.query(sql, Vec::new(), Asked::default());
                assert_eq!(refused(&response).0, code, "{sql}");
            }
            let wrong = app.query("SELECT ?", vec![json!([1])], Asked::default());
            assert_eq!(refused(&wrong).0, "invalid_params");
            let nothing = app.query(
                "SELECT 1",
                Vec::new(),
                Asked {
                    rows: Some(0),
                    timeout_ms: None,
                },
            );
            assert_eq!(refused(&nothing).0, "invalid_arguments");

            // Each call is in the log, said to have come by the command
            // line; the statement and its values are there, and no row.
            let logged = app.logged(16);
            assert!(logged.iter().all(|entry| entry.transport == "cli"));
            assert!(
                logged
                    .iter()
                    .all(|entry| entry.agent == tabletist_access::CLI_AGENT)
            );
            let read = logged
                .iter()
                .find(|entry| entry.params.as_deref() == Some("[2]"))
                .unwrap();
            assert_eq!(read.tool, "run_query");
            assert_eq!(read.result, "ok");
            assert_eq!(read.rows, Some(3));
            assert_eq!(read.ran_as.as_deref(), Some("read-only transaction"));
            let operations: std::collections::HashSet<&str> =
                logged.iter().map(|entry| entry.tool.as_str()).collect();
            for operation in [
                "list_connections",
                "list_schemas",
                "list_tables",
                "describe_table",
                "run_query",
            ] {
                assert!(operations.contains(operation), "{operation}");
            }
            let off = logged
                .iter()
                .find(|entry| entry.result == "refused" && entry.connection.is_none())
                .unwrap();
            assert_eq!(off.code.as_deref(), Some("unknown_connection"));
        }

        #[test]
        fn the_command_line_and_mcp_answer_alike() {
            let app = App::start(shop);
            let sql = "SELECT b.id, b.title, b.price, c.email, b.title AS id \
                       FROM books b, customers c WHERE b.id <= ? ORDER BY b.id, c.id LIMIT 4";
            let Response::Rows { rows } = app.query(sql, vec![json!(2)], Asked::default()) else {
                panic!()
            };
            let mcp = app.mcp(
                "run_query",
                json!({ "connection": "Bookshop · dev", "sql": sql, "params": [2] }),
            );
            let mut ours = Json::Object(rows.json());
            let mut theirs = mcp;
            // How long each took is its own.
            ours["took_ms"] = json!(0);
            theirs["took_ms"] = json!(0);
            assert_eq!(ours, theirs);
            // Two columns of one name keep their own values.
            assert_eq!(rows.columns[0].name, rows.columns[4].name);
            assert_ne!(rows.rows[0][0], rows.rows[0][4]);
            // Refused alike.
            let ours = app.query("UPDATE books SET price = 0", Vec::new(), Asked::default());
            let theirs = app.mcp(
                "run_query",
                json!({ "connection": "Bookshop · dev", "sql": "UPDATE books SET price = 0" }),
            );
            assert_eq!(refused(&ours).0, "not_read_only");
            assert_eq!(theirs["refused"], "not_read_only");
            // The same sentence, which names the command for the command
            // line and the tool for MCP.
            assert_eq!(
                refused(&ours).1,
                theirs["message"]
                    .as_str()
                    .unwrap()
                    .replace("run_query", "tabletist query")
            );
            // The same connections, the same entries.
            let Response::Connections { connections, .. } = app.ask(Request::Connections) else {
                panic!()
            };
            let listed = app.mcp("list_connections", json!({}));
            let ours: Vec<Json> = connections
                .iter()
                .map(tabletist_access::ConnectionInfo::json)
                .collect();
            assert_eq!(Json::Array(ours), listed["connections"]);
            let logged = app.logged(6);
            let transports: std::collections::HashSet<&str> = logged
                .iter()
                .map(|entry| entry.transport.as_str())
                .collect();
            assert_eq!(transports, ["cli", "stdio"].into_iter().collect());
        }

        /// Minutes of work: six copies of the forty order items, crossed.
        fn slow() -> String {
            let tables: Vec<String> = (1..=6).map(|n| format!("order_items t{n}")).collect();
            let sum: Vec<String> = (1..=6).map(|n| format!("t{n}.quantity")).collect();
            format!(
                "SELECT count(*) FROM {} WHERE {} < 0",
                tables.join(", "),
                sum.join(" + ")
            )
        }

        fn slow_query() -> Request {
            Request::Query {
                connection: "Bookshop · dev".into(),
                sql: slow(),
                params: Vec::new(),
                asked: Asked::default(),
            }
        }

        /// Waits until a call that came at `since` or after has begun: a
        /// call's events from before do not count.
        fn calling(app: &mut App, since: std::time::SystemTime) {
            let deadline = Instant::now() + WAIT;
            loop {
                if let Some(Event::Agents(AgentsEvent::Sessions(open))) =
                    app.backend.wait(Duration::from_millis(50))
                    && open
                        .iter()
                        .any(|session| session.last_call_at.is_some_and(|at| at >= since))
                {
                    return;
                }
                assert!(Instant::now() < deadline, "no call began");
            }
        }

        /// How a call that began, and whose connection was taken away or
        /// changed, ends without its statement running to its end: as
        /// cancelled where it was running, or, where the change came
        /// first, refused.
        const ENDED: [&str; 4] = [
            "cancelled",
            "connection_unavailable",
            "unknown_connection",
            "table_hidden",
        ];

        #[test]
        fn command_lines_and_agents_read_at_once() {
            let app = App::start(shop);
            let endpoint = app.endpoint();
            let threads: Vec<_> = (0..8)
                .map(|n| {
                    let endpoint = endpoint.clone();
                    std::thread::spawn(move || match n % 4 {
                        // Two connections, each one call at a time: the
                        // others wait their turn.
                        0 => {
                            let read = mcp_on(
                                &endpoint,
                                "run_query",
                                json!({ "connection": "Second shop · dev",
                                        "sql": "SELECT count(*) FROM books" }),
                            );
                            assert_eq!(read["rows"], json!([[12]]));
                        }
                        _ => {
                            let connection = match n % 2 {
                                0 => "Second shop · dev",
                                _ => "Bookshop · dev",
                            };
                            let Response::Rows { rows } = asked(
                                &endpoint,
                                &Request::Query {
                                    connection: connection.into(),
                                    sql: "SELECT count(*) FROM books".into(),
                                    params: Vec::new(),
                                    asked: Asked::default(),
                                },
                            ) else {
                                panic!()
                            };
                            assert_eq!(rows.rows[0][0], Cell::Int(12));
                        }
                    })
                })
                .collect();
            for thread in threads {
                thread.join().unwrap();
            }
            let logged = app.logged(8);
            assert_eq!(logged.len(), 8);
            assert!(
                logged.iter().all(|entry| entry.result == "ok"),
                "{logged:?}"
            );
        }

        #[test]
        fn a_server_that_stops_ends_a_commands_call() {
            let mut app = App::start(shop);
            let endpoint = app.endpoint();
            let since = std::time::SystemTime::now();
            let running = std::thread::spawn(move || asked(&endpoint, &slow_query()));
            calling(&mut app, since);
            app.backend.send(Command::Agents(AgentsCommand::Stop));
            let response = running.join().unwrap();
            assert_eq!(refused(&response).0, "server_stopped");
            assert_eq!(super::super::exit_code("server_stopped"), 8);
            // Agents off: as if Tabletist were not running.
            let outcome = app
                .runtime
                .block_on(ask(&app.endpoint(), &Request::Connections));
            assert!(
                matches!(&outcome, Outcome::Failed(failed) if failed.code == "not_running"),
                "{outcome:?}"
            );
        }

        #[test]
        fn a_connection_turned_off_meanwhile_ends_a_commands_call() {
            let mut app = App::start(shop);
            let endpoint = app.endpoint();
            // Opened once already: the call below goes straight to its statement.
            let Response::Rows { .. } = app.query("SELECT 1", Vec::new(), Asked::default()) else {
                panic!()
            };
            let since = std::time::SystemTime::now();
            let running = std::thread::spawn(move || asked(&endpoint, &slow_query()));
            calling(&mut app, since);
            let started = Instant::now();
            let mut off = shop(&app.file());
            off[0].agents.access = AgentAccess::Off;
            app.policy(crate::backend::agentable(&off));
            // The statement takes minutes: ended, whatever it had got to.
            let response = running.join().unwrap();
            assert!(ENDED.contains(&refused(&response).0), "{response:?}");
            assert!(started.elapsed() < Duration::from_secs(8));
            let next = app.ask(Request::Schemas {
                connection: "Bookshop · dev".into(),
            });
            assert_eq!(refused(&next).0, "unknown_connection");
        }

        #[test]
        fn a_call_that_waited_while_the_rules_changed_runs_nothing() {
            let mut app = App::start(shop);
            let endpoint = app.endpoint();
            let since = std::time::SystemTime::now();
            let holding = std::thread::spawn({
                let endpoint = endpoint.clone();
                move || asked(&endpoint, &slow_query())
            });
            calling(&mut app, since);
            // A call is noted as it comes, before it has the connection: so
            // the slow one is seen reading the file before the next is sent,
            // which then waits its turn behind it.
            let file = app.file();
            assert!(
                crate::fixtures::seen_within(WAIT, || crate::fixtures::sqlite_file_read(&file)),
                "the slow call never read the file"
            );
            // Read under the rules as they are, then waits its turn.
            let since = std::time::SystemTime::now();
            let waiting = std::thread::spawn(move || {
                asked(
                    &endpoint,
                    &Request::Query {
                        connection: "Bookshop · dev".into(),
                        sql: "SELECT count(*) FROM books".into(),
                        params: Vec::new(),
                        asked: Asked::default(),
                    },
                )
            });
            calling(&mut app, since);
            // Books hidden meanwhile: the call holding the connection ends,
            // and the one that waited is not run under the old rules.
            let mut hidden = shop(&app.file());
            hidden[0].agents.tables = tabletist_db::agent::Tables::AllExcept(vec![
                "book_covers".parse().unwrap(),
                "books".parse().unwrap(),
            ]);
            app.policy(crate::backend::agentable(&hidden));
            let held = holding.join().unwrap();
            assert!(ENDED.contains(&refused(&held).0), "{held:?}");
            // Refused as changed where it had read the old rules, or as
            // hidden where it read the new: never run under the old. The
            // first is `access`'s own test's, step by step.
            let waited = waiting.join().unwrap();
            let (code, message) = refused(&waited);
            match code {
                "connection_unavailable" => assert!(message.contains("changed"), "{message}"),
                other => assert_eq!(other, "table_hidden"),
            }
            // Called again, it is the rules as they are now.
            let again = app.query("SELECT count(*) FROM books", Vec::new(), Asked::default());
            assert_eq!(refused(&again).0, "table_hidden");
        }

        #[test]
        fn an_administrators_rule_holds_for_the_command_line() {
            let app = App::start_with(|file| {
                let mut connections = crate::backend::agentable(&[saved(
                    "shop",
                    "Bookshop",
                    AgentAccess::Read,
                    file,
                )]);
                connections[0].sources.administrator = vec![tabletist_db::agent::Source {
                    tables: tabletist_db::agent::Tables::AllExcept(vec![
                        "publishers".parse().unwrap(),
                    ]),
                    masked: vec!["customers.phone".parse().unwrap()],
                }];
                connections
            });
            let Response::Capabilities { connection } = app.ask(Request::Capabilities {
                connection: "Bookshop · dev".into(),
            }) else {
                panic!()
            };
            assert_eq!(connection.administrator.len(), 1);
            assert_eq!(connection.administrator[0].hidden, ["publishers"]);
            assert_eq!(connection.administrator[0].masked, ["customers.phone"]);
            let described = app.ask(Request::Describe {
                connection: "Bookshop · dev".into(),
                table: "publishers".into(),
            });
            assert_eq!(refused(&described).0, "table_hidden");
            let read = app.query("SELECT * FROM publishers", Vec::new(), Asked::default());
            assert_eq!(refused(&read).0, "table_hidden");
            let Response::Rows { rows } = app.query(
                "SELECT name, phone FROM customers LIMIT 1",
                Vec::new(),
                Asked::default(),
            ) else {
                panic!()
            };
            assert!(rows.columns[1].masked);
        }

        #[test]
        fn a_command_that_goes_away_stops_its_statement() {
            let app = App::start(shop);
            // Minutes of work: six copies of the forty order items, crossed.
            let tables: Vec<String> = (1..=6).map(|n| format!("order_items t{n}")).collect();
            let sum: Vec<String> = (1..=6).map(|n| format!("t{n}.quantity")).collect();
            let slow = format!(
                "SELECT count(*) FROM {} WHERE {} < 0",
                tables.join(", "),
                sum.join(" + ")
            );
            let request = Request::Query {
                connection: "Bookshop · dev".into(),
                sql: slow,
                params: Vec::new(),
                asked: Asked::default(),
            };
            let started = Instant::now();
            let gone = app.runtime.block_on(async {
                tokio::time::timeout(Duration::from_millis(500), ask(&app.endpoint(), &request))
                    .await
            });
            assert!(gone.is_err(), "the statement ended by itself");
            let logged = app.logged(1);
            assert_eq!(logged[0].tool, "run_query");
            assert_eq!(logged[0].result, "cancelled");
            assert!(
                started.elapsed() < Duration::from_secs(8),
                "{:?}",
                started.elapsed()
            );
            // And the connection is free for the next.
            let Response::Rows { rows } =
                app.query("SELECT count(*) FROM books", Vec::new(), Asked::default())
            else {
                panic!()
            };
            assert_eq!(rows.rows[0][0], Cell::Int(12));
        }

        #[test]
        fn an_app_that_is_not_there_is_said_to_be_so() {
            let dir = tempfile::tempdir().unwrap();
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            let outcome = runtime.block_on(ask(&dir.path().join("run"), &Request::Connections));
            match outcome {
                Outcome::Failed(failed) => {
                    assert_eq!(failed.code, "not_running");
                    assert_eq!(super::super::exit_code(&failed.code), 3);
                }
                other => panic!("{other:?}"),
            }
        }
    }
}
