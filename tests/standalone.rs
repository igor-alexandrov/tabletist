//! Standalone mode through the built `tabletist --standalone`: the
//! scenarios both programs share (`crates/tabletist-cli/tests/standalone/`),
//! run here against the desktop binary Cargo built for this package, and
//! what is the desktop's alone: parity with the app over its endpoint, no
//! fallback without `--standalone`, and the conflicts with its window and
//! updater flags. `crates/tabletist-cli/tests/standalone.rs` runs the same
//! scenarios against `tabletist-cli`; both check the same transcript.
//!
//! Where the namespace cannot be had, each jailed test says it was skipped;
//! with `TABLETIST_STANDALONE_REQUIRED=1` it fails instead.
#![cfg(target_os = "linux")]
// `allow-unwrap-in-tests` does not cover helpers in an integration-test crate.
#![allow(clippy::unwrap_used)]

#[macro_use]
#[path = "../crates/tabletist-cli/tests/standalone/jail.rs"]
mod jail;
#[path = "../crates/tabletist-cli/tests/standalone/scenarios.rs"]
mod scenarios;
#[path = "../crates/tabletist-cli/tests/standalone/servers.rs"]
mod servers;

use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use jail::*;

/// The program under test: the desktop's, in standalone mode.
const PROGRAM: Program = Program {
    binary: env!("CARGO_BIN_EXE_tabletist"),
    leading: &["--standalone"],
    asks_the_app_without_leading: true,
};

/// Without `--standalone` a command asks the app, and says it is not
/// running where nothing listens: never a fallback to a profile.
#[test]
fn the_desktop_never_falls_back_to_standalone() {
    let home = tempfile::tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_tabletist"))
        .args(["connections", "--format", "json"])
        .env("HOME", home.path())
        .env("XDG_RUNTIME_DIR", home.path())
        .env("XDG_DATA_HOME", home.path())
        .env("XDG_CONFIG_HOME", home.path())
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(refused(&output), (Some(3), "not_running".into()));
}

/// Refused as clap refuses a conflict, before anything is read: the
/// window's flags and an update's, in either order, `--profile` alone and
/// no command; a missing or malformed profile is `invalid_arguments`.
#[test]
fn the_desktops_conflicts_are_refused_before_anything_is_read() {
    let usage = |words: &[&str]| -> Output {
        Command::new(env!("CARGO_BIN_EXE_tabletist"))
            .args(words)
            .stdin(Stdio::null())
            .output()
            .unwrap()
    };
    for words in [
        &["--standalone", "--profile", "p", "--apply-update", "x"][..],
        &["--apply-update", "x", "--standalone", "--profile", "p"],
        &["--standalone", "--profile", "p", "--verbose", "connections"],
        &["--standalone", "--profile", "p", "--demo", "connections"],
        &[
            "--standalone",
            "--profile",
            "p",
            "--relaunch",
            "connections",
        ],
        &["--profile", "p", "connections"],
        &["--standalone", "--profile", "p"],
    ] {
        let output = usage(words);
        assert_eq!(output.status.code(), Some(2), "{words:?}: {output:?}");
        assert!(output.stdout.is_empty(), "{words:?}");
    }
    let output = usage(&["--standalone", "connections", "--format", "json"]);
    assert_eq!(refused(&output), (Some(2), "invalid_arguments".into()));
    let output = usage(&[
        "--standalone",
        "--profile",
        "Bad/Name",
        "connections",
        "--format",
        "json",
    ]);
    assert_eq!(refused(&output), (Some(2), "invalid_arguments".into()));
    // Its notes begin with its own name.
    let output = usage(&[
        "--standalone",
        "--profile",
        "p",
        "propose",
        "shop",
        "--json-stdin",
        "--format",
        "table",
    ]);
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(said.starts_with("tabletist: `tabletist propose`"), "{said}");
    // The app alone serves Redis: refused before a profile is asked for,
    // and nothing of the key is said.
    for command in [
        &["keys", "cache", "--pattern", "zzsecret*"][..],
        &["inspect", "cache", "zzsecret"],
        &["ttl", "cache", "zzsecret"],
    ] {
        let mut words = vec!["--standalone"];
        words.extend(command);
        words.extend(["--format", "json"]);
        let output = usage(&words);
        assert_eq!(refused(&output), (Some(2), "not_in_standalone".into()));
        assert!(!String::from_utf8_lossy(&output.stderr).contains("zzsecret"));
    }
}

/// The desktop app over its endpoint, serving what the Bookshop profile
/// serves: the same answers, but for each publication's token, which the
/// app takes from its approval record and the profile makes from itself.
mod parity {
    use super::*;
    use tabletist::backend::{
        AgentsCommand, AgentsEvent, Backend, Command as Ask, Event, Offering, Operation, Waker,
        agentable, offering,
    };
    use tabletist::connections::{
        AgentAccess, Agents, ConnectionId, PasswordMode, SavedConnection,
    };
    use tabletist::env::Environment;
    use tabletist::secrets::Keyring;
    use tabletist_access::contract::{ParamType, Parameter};
    use tabletist_access::{Approved, ApprovedColumn, Level};
    use tabletist_db::agent::{Limits, Tables};
    use tabletist_db::{ConnectSpec, Dialect, HostKeys};

    struct App {
        _backend: Backend,
        dir: tempfile::TempDir,
    }

    fn saved(dir: &Path, id: &str, agents: Agents) -> SavedConnection {
        let database = dir.join(format!("{id}.db"));
        tabletist_db::fixtures::write_sqlite_bookshop(&database).unwrap();
        SavedConnection {
            id: ConnectionId(id.into()),
            name: id.into(),
            group: None,
            environment: Environment::None,
            read_only: None,
            password: PasswordMode::None,
            ssh_secret: PasswordMode::None,
            password_command: Vec::new(),
            onepassword: None,
            spec: ConnectSpec::sqlite(database),
            agents,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn approved(
        connection: &str,
        name: &str,
        title: &str,
        sql: &str,
        parameters: Vec<Parameter>,
        slots: Vec<usize>,
        column: &str,
        limits: Limits,
    ) -> Approved {
        Approved {
            publication: format!("pub_{:0>32}", name.len()),
            query: format!("q-{name}"),
            connection: connection.into(),
            revision: 1,
            name: name.into(),
            title: title.into(),
            description: String::new(),
            parameters,
            slots,
            sql: sql.into(),
            dialect: Dialect::Sqlite,
            columns: vec![ApprovedColumn {
                name: column.into(),
                kind: "text".into(),
            }],
            limits,
        }
    }

    impl App {
        fn start() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let all = [
                saved(
                    dir.path(),
                    "shop",
                    Agents {
                        access: AgentAccess::Read,
                        rows: 100,
                        timeout_secs: 10,
                        tables: Tables::AllExcept(vec!["customers".parse().unwrap()]),
                        masked: vec!["orders.email".parse().unwrap()],
                        proposals: None,
                        keys: None,
                    },
                ),
                saved(
                    dir.path(),
                    "reports",
                    Agents {
                        access: AgentAccess::Published,
                        rows: 500,
                        timeout_secs: 2,
                        ..Agents::default()
                    },
                ),
            ];
            let shop_limits = Limits {
                rows: 100,
                timeout: Duration::from_secs(10),
            };
            let report_limits = Limits {
                rows: 500,
                timeout: Duration::from_secs(2),
            };
            let offered: Vec<Offering> = offering(&all)
                .into_iter()
                .map(|agentable| {
                    let (level, operations) = match agentable.id.0.as_str() {
                        "shop" => (
                            Level::Read,
                            vec![approved(
                                "shop",
                                "books_by_author",
                                "Books by an author",
                                "SELECT title FROM books WHERE author_id = ? ORDER BY id",
                                vec![Parameter {
                                    name: "author".into(),
                                    kind: ParamType::Integer,
                                    description: String::new(),
                                    nullable: false,
                                    choices: None,
                                }],
                                vec![0],
                                "title",
                                shop_limits,
                            )],
                        ),
                        _ => (
                            Level::Published,
                            vec![approved(
                                "reports",
                                "titles",
                                "Every title",
                                "SELECT title FROM books ORDER BY id",
                                Vec::new(),
                                Vec::new(),
                                "title",
                                report_limits,
                            )],
                        ),
                    };
                    Offering {
                        agentable,
                        level,
                        operations: operations
                            .into_iter()
                            .map(|approved| Operation {
                                approved,
                                attached: Vec::new(),
                            })
                            .collect(),
                    }
                })
                .collect();
            let mut backend = Backend::start_with(Waker::default(), Keyring::memory());
            backend.send(Ask::Agents(AgentsCommand::Policy {
                redis: Vec::new(),
                offered,
                connections: agentable(&all),
                notes: Default::default(),
                host_keys: HostKeys::default(),
            }));
            backend.send(Ask::Agents(AgentsCommand::Start {
                log: dir.path().join("agents.sqlite3"),
                log_days: 30,
                endpoint: Some(dir.path().join("run")),
            }));
            let deadline = Instant::now() + Duration::from_secs(20);
            'started: loop {
                for event in backend.poll() {
                    match event {
                        Event::Agents(AgentsEvent::Started { .. }) => break 'started,
                        Event::Agents(AgentsEvent::Failed(why)) => panic!("{why}"),
                        _ => {}
                    }
                }
                assert!(Instant::now() < deadline, "the app did not start");
                std::thread::sleep(Duration::from_millis(20));
            }
            Self {
                _backend: backend,
                dir,
            }
        }

        fn run(&self, arguments: &[&str]) -> Output {
            Command::new(env!("CARGO_BIN_EXE_tabletist"))
                .args(arguments)
                .arg("--endpoint")
                .arg(self.dir.path().join("run"))
                .stdin(Stdio::null())
                .output()
                .unwrap()
        }
    }

    /// An answer without its publications' tokens.
    fn untokened(output: &Output) -> String {
        let text = untimed(&output.stdout);
        let mut words: Vec<String> = Vec::new();
        for word in text.split_inclusive(['"', ',', '\n', ' ']) {
            if word.starts_with("pub_") {
                words.push("pub_*".into());
                words.push(
                    word.chars()
                        .last()
                        .filter(|c| !c.is_alphanumeric() && *c != '_')
                        .map(String::from)
                        .unwrap_or_default(),
                );
            } else {
                words.push(word.into());
            }
        }
        words.concat()
    }

    #[test]
    fn the_app_and_standalone_answer_alike() {
        jailed!();
        let app = App::start();
        let mut jail = Jail::new();
        jail.bookshop("/srv/tabletist/snapshots/shop.sqlite3");
        jail.bookshop("/srv/tabletist/snapshots/reports.sqlite3");
        let profile =
            bookshop_profile("").replace("rows = 100\n", "rows = 100\ntimeout_secs = 10\n");
        // The app's published connection offers only `titles`, and no
        // descriptions are shared with it.
        let profile = profile[..profile.find("[[connections.shop.tables]]").unwrap()].to_owned()
            + &profile[profile.find("[connections.reports]").unwrap()
                ..profile
                    .find("[[connections.reports.queries]]\nname = \"paused\"")
                    .unwrap()];
        jail.profile("bookshop", &profile);
        jail.audit("bookshop");
        let asks: Vec<Vec<&str>> = vec![
            vec!["connections", "--format", "json"],
            vec!["capabilities", "shop", "--format", "json"],
            vec!["capabilities", "reports", "--format", "json"],
            vec!["schemas", "shop", "--format", "json"],
            vec!["tables", "shop", "--format", "json"],
            vec!["describe", "shop", "books", "--format", "json"],
            vec!["describe", "shop", "customers", "--format", "json"],
            vec!["search", "shop", "title", "--format", "json"],
            vec![
                "query",
                "shop",
                "SELECT id, title FROM books ORDER BY id",
                "--format",
                "json",
            ],
            vec![
                "query",
                "shop",
                "SELECT id FROM order_items",
                "--limit",
                "1000",
                "--format",
                "csv",
            ],
            vec![
                "query",
                "shop",
                "SELECT email FROM orders ORDER BY id LIMIT 2",
                "--format",
                "json",
            ],
            vec![
                "query",
                "shop",
                "SELECT id FROM orders WHERE email = 'x'",
                "--format",
                "json",
            ],
            vec![
                "query",
                "shop",
                "SELECT * FROM customers",
                "--format",
                "json",
            ],
            vec!["query", "shop", "DELETE FROM books", "--format", "json"],
            vec!["queries", "shop", "--format", "json"],
            vec!["queries", "reports", "--format", "json"],
            vec!["queries", "reports", "titles", "--format", "json"],
            vec!["run", "reports", "titles", "--format", "json"],
            vec![
                "run",
                "shop",
                "books_by_author",
                "--param",
                "author=1",
                "--format",
                "json",
            ],
            vec![
                "run",
                "shop",
                "books_by_author",
                "--param",
                "author=x",
                "--format",
                "json",
            ],
            vec!["run", "reports", "nothing", "--format", "json"],
            vec!["tables", "reports", "--format", "json"],
            vec!["tables", "archive", "--format", "json"],
        ];
        let (mut answered, mut tokens) = (0, 0);
        for ask in asks {
            let desktop = app.run(&ask);
            answered += usize::from(desktop.status.success() && !desktop.stdout.is_empty());
            tokens += String::from_utf8_lossy(&desktop.stdout)
                .matches("pub_")
                .count();
            let standalone = jail.run(PROGRAM, &args("bookshop", &ask));
            assert_eq!(
                desktop.status.code(),
                standalone.status.code(),
                "{ask:?}: {desktop:?} {standalone:?}"
            );
            assert_eq!(untokened(&desktop), untokened(&standalone), "{ask:?}");
            assert_eq!(
                String::from_utf8_lossy(&desktop.stderr),
                String::from_utf8_lossy(&standalone.stderr),
                "{ask:?}"
            );
        }
        assert_eq!(answered, 15);
        assert!(tokens > 0);
    }
}
