//! Runs the built binary, the way a launcher or a packager would.

// `allow-unwrap-in-tests` does not cover helpers in an integration-test crate.
#![allow(clippy::unwrap_used)]

use std::process::Command;

fn tabletist() -> Command {
    Command::new(env!("CARGO_BIN_EXE_tabletist"))
}

#[test]
fn version_prints_the_package_version() {
    let output = tabletist()
        .arg("--version")
        .output()
        .expect("run tabletist");
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(
        stdout.trim(),
        format!("tabletist {}", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn demo_flags_require_demo() {
    let output = tabletist()
        .args(["--demo-shot", "out.png"])
        .output()
        .expect("run tabletist");
    assert!(
        !output.status.success(),
        "--demo-shot without --demo must be rejected"
    );
}

/// An update's helper relaunches the app with `--update-receipt` (or, after
/// a rollback, `--update-error`, and from fastframe 0.15.5 on
/// `--update-failure` beside it) beside the arguments it was started with.
/// Those flags are taken out before clap reads the rest; clap alone would
/// refuse them. A helper older than 0.15.5 sends `--update-error` alone.
#[test]
fn update_flags_are_taken_out_before_the_arguments_are_read() {
    for flags in [
        &[
            "--update-receipt",
            "/missing/.tabletist-update-0000000000000000/handoff.json",
        ][..],
        &[
            "--update-error",
            "The update could not start. The previous version has been restored.",
        ],
        &[
            "--update-error",
            "The update did not finish, so nothing changed. Restart to try again.",
            "--update-failure",
            "the new version did not start within a minute",
        ],
    ] {
        let output = tabletist()
            .args(flags)
            .arg("--version")
            .output()
            .expect("run tabletist");
        assert!(output.status.success(), "{flags:?}: {output:?}");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout).trim(),
            format!("tabletist {}", env!("CARGO_PKG_VERSION"))
        );
    }
}

/// The helper starts the new version with `--relaunch` after the launch's
/// own arguments, and that version reads it: every release accepts it,
/// and `--help` does not list it.
#[test]
fn the_relaunch_flag_is_read_and_not_listed() {
    let output = tabletist()
        .args(["--relaunch", "--version"])
        .output()
        .expect("run tabletist");
    assert!(output.status.success(), "{output:?}");
    let help = tabletist().arg("--help").output().expect("run tabletist");
    assert!(!String::from_utf8_lossy(&help.stdout).contains("--relaunch"));
}

/// `--apply-update <job>` makes the process the helper, before anything
/// else: with no job to read it fails and exits, and never opens a window.
#[test]
fn the_helper_flag_runs_the_helper_and_nothing_else() {
    let output = tabletist()
        .args([
            "--apply-update",
            "/missing/.tabletist-update-0000000000000000/handoff.json",
        ])
        .output()
        .expect("run tabletist");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
}

/// A release build on Windows is a GUI program (`src/main.rs`), and the
/// relay is that same program: CI runs the relay's tests below on it too,
/// and this says that they ran on what a person installs.
#[cfg(all(windows, not(debug_assertions)))]
#[test]
fn a_release_build_on_windows_is_a_gui_program() {
    let exe = std::fs::read(env!("CARGO_BIN_EXE_tabletist")).unwrap();
    let field = |at: usize, len: usize| &exe[at..at + len];
    // Where the PE header starts, from the DOS header.
    let pe = u32::from_le_bytes(field(0x3c, 4).try_into().unwrap()) as usize;
    assert_eq!(field(pe, 4), b"PE\0\0");
    // The optional header follows the signature and the 20 bytes of the
    // file header; its subsystem is 68 bytes in, for 32 and 64 bits alike.
    let subsystem = u16::from_le_bytes(field(pe + 24 + 68, 2).try_into().unwrap());
    // IMAGE_SUBSYSTEM_WINDOWS_GUI.
    assert_eq!(subsystem, 2);
}

/// A program's subsystem, from its PE header: 2 for a windowed program, 3
/// for a console one.
#[cfg(all(windows, not(debug_assertions), feature = "console"))]
fn subsystem(program: &str) -> u16 {
    let exe = std::fs::read(program).unwrap();
    let field = |at: usize, len: usize| &exe[at..at + len];
    let pe = u32::from_le_bytes(field(0x3c, 4).try_into().unwrap()) as usize;
    assert_eq!(field(pe, 4), b"PE\0\0");
    u16::from_le_bytes(field(pe + 24 + 68, 2).try_into().unwrap())
}

/// The console program a Windows release ships beside the windowed one as
/// `tabletist.com` (`src/console.rs`), built with the `console` feature:
/// it runs a command where it was typed, and says how it ended.
#[cfg(feature = "console")]
mod console {
    use std::process::Command;

    fn console() -> Command {
        Command::new(env!("CARGO_BIN_EXE_tabletist-console"))
    }

    #[test]
    fn the_console_program_runs_the_commands_and_says_how_each_ended() {
        let version = console().arg("--version").output().unwrap();
        assert!(version.status.success());
        assert_eq!(
            String::from_utf8_lossy(&version.stdout).trim(),
            format!("tabletist {}", env!("CARGO_PKG_VERSION"))
        );
        let help = console().arg("--help").output().unwrap();
        assert!(String::from_utf8_lossy(&help.stdout).contains("query"));
        // Without the app: said on stderr, with its exit code.
        let dir = tempfile::tempdir().unwrap();
        let output = console()
            .args(["connections", "--format", "json", "--endpoint"])
            .arg(dir.path().join("run"))
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(3));
        let error: serde_json::Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(error["error"]["code"], "not_running");
        // A usage error is clap's, as the windowed program's is.
        let wrong = console().args(["query", "Bookshop"]).output().unwrap();
        assert_eq!(wrong.status.code(), Some(2));
    }

    /// With no command it opens the window from the program beside it,
    /// and says so where there is none.
    #[test]
    fn without_a_command_it_starts_the_window_from_the_program_beside_it() {
        let dir = tempfile::tempdir().unwrap();
        let alone = dir
            .path()
            .join(format!("tabletist-console{}", std::env::consts::EXE_SUFFIX));
        std::fs::copy(env!("CARGO_BIN_EXE_tabletist-console"), &alone).unwrap();
        let output = Command::new(&alone).output().unwrap();
        assert_eq!(output.status.code(), Some(1));
        let said = String::from_utf8_lossy(&output.stderr);
        assert!(said.contains("could not start the window from"), "{said}");
        assert!(output.stdout.is_empty());
    }

    /// What a Windows release ships as `tabletist.com` is a console
    /// program, beside the windowed `tabletist.exe`.
    #[cfg(all(windows, not(debug_assertions)))]
    #[test]
    fn on_windows_it_is_a_console_program() {
        assert_eq!(super::subsystem(env!("CARGO_BIN_EXE_tabletist-console")), 3);
        assert_eq!(super::subsystem(env!("CARGO_BIN_EXE_tabletist")), 2);
    }
}

/// `tabletist mcp`, the relay an agent starts, against the app's backend
/// serving agents in a folder of the test's own: through a socket on Linux
/// and macOS, a named pipe on Windows.
#[cfg(any(unix, windows))]
mod mcp {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::path::{Path, PathBuf};
    use std::process::{Child, Stdio};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use serde_json::{Value, json};
    use tabletist::backend::{
        AgentsCommand, AgentsEvent, Backend, Command, Event, Waker, agentable,
    };
    use tabletist::connections::{
        AgentAccess, Agents, ConnectionId, PasswordMode, SavedConnection,
    };
    use tabletist::env::Environment;
    use tabletist::secrets::Keyring;
    use tabletist_db::{ConnectSpec, HostKeys};

    use super::tabletist;

    const WAIT: Duration = Duration::from_secs(20);

    /// In the database's path, which nothing an agent is sent may hold.
    const MARKER: &str = "PRIVATE-7f3a";

    fn relay(endpoint: &Path, cwd: &Path) -> Child {
        tabletist()
            .arg("mcp")
            .arg("--endpoint")
            .arg(endpoint)
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("run tabletist mcp")
    }

    fn line(message: &Value) -> Vec<u8> {
        let mut line = serde_json::to_vec(message).unwrap();
        line.push(b'\n');
        line
    }

    fn initialize(id: u64) -> Value {
        json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": { "name": "claude-code", "version": "1" },
            },
        })
    }

    fn call(id: u64, name: &str, arguments: Value) -> Value {
        json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "tools/call",
            "params": { "name": name, "arguments": arguments },
        })
    }

    /// The lines of the child's stdout as they come, read on a thread of
    /// their own so that a test that waits cannot wait for good.
    fn lines_of(child: &mut Child) -> mpsc::Receiver<String> {
        let stdout = child.stdout.take().unwrap();
        let (send, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { return };
                if send.send(line).is_err() {
                    return;
                }
            }
        });
        lines
    }

    fn stderr_of(child: &mut Child) -> String {
        let mut stderr = String::new();
        child
            .stderr
            .take()
            .unwrap()
            .read_to_string(&mut stderr)
            .unwrap();
        stderr
    }

    /// Waits for the child to end, at most [`WAIT`].
    fn ended(child: &mut Child) -> std::process::ExitStatus {
        let deadline = Instant::now() + WAIT;
        loop {
            if let Some(status) = child.try_wait().unwrap() {
                return status;
            }
            assert!(Instant::now() < deadline, "tabletist mcp did not end");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn agents_said(backend: &mut Backend) -> AgentsEvent {
        let deadline = Instant::now() + WAIT;
        loop {
            for event in backend.poll() {
                // The sessions as they change, and the calls as they end,
                // are said beside what the server does.
                match event {
                    Event::Agents(AgentsEvent::Sessions(_) | AgentsEvent::Called(_)) => {}
                    Event::Agents(event) => return event,
                    _ => {}
                }
            }
            assert!(
                Instant::now() < deadline,
                "the backend said nothing of agents"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Asks the relay that answers the agent's first request with why it
    /// stopped, and returns that and what stderr says.
    fn refused(endpoint: &Path, cwd: &Path) -> (String, String) {
        let mut child = relay(endpoint, cwd);
        child
            .stdin
            .take()
            .unwrap()
            .write_all(&line(&initialize(7)))
            .unwrap();
        let lines = lines_of(&mut child);
        let status = ended(&mut child);
        assert_eq!(status.code(), Some(1));
        let said: Vec<String> = lines.try_iter().collect();
        assert_eq!(said.len(), 1, "one line and nothing else: {said:?}");
        let answer: Value = serde_json::from_str(&said[0]).unwrap();
        assert_eq!(answer["id"], 7);
        let message = answer["error"]["message"].as_str().unwrap().to_owned();
        (message, stderr_of(&mut child))
    }

    #[test]
    fn without_the_app_the_first_request_is_answered_with_why_and_it_ends() {
        let dir = tempfile::tempdir().unwrap();
        let (message, stderr) = refused(&dir.path().join("run"), dir.path());
        assert_eq!(message, tabletist::endpoint::NOT_RUNNING);
        assert!(
            stderr.contains(tabletist::endpoint::NOT_RUNNING),
            "{stderr}"
        );
        // Deprecated, said once, on stderr: stdout held the one answer.
        assert_eq!(
            stderr.matches("Tabletist MCP is deprecated").count(),
            1,
            "{stderr}"
        );
    }

    /// What the app hears of an agent through the backend: each event of
    /// agents but the sessions, until `found` says one is the one.
    fn heard(backend: &mut Backend, found: impl Fn(&AgentsEvent) -> bool) -> AgentsEvent {
        let deadline = Instant::now() + WAIT;
        loop {
            for event in backend.poll() {
                if let Event::Agents(event) = event
                    && found(&event)
                {
                    return event;
                }
            }
            assert!(Instant::now() < deadline, "the backend did not say it");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn the_app_hears_each_call_and_stops_a_session_it_names() {
        let dir = tempfile::tempdir().unwrap();
        let database = dir.path().join("shop.db");
        tabletist_db::fixtures::write_sqlite_bookshop(&database).unwrap();
        let connection = SavedConnection {
            id: ConnectionId("shop".into()),
            name: "Bookshop".into(),
            group: None,
            environment: Environment::Dev,
            read_only: None,
            password: PasswordMode::None,
            ssh_secret: PasswordMode::None,
            password_command: Vec::new(),
            spec: ConnectSpec::sqlite(database),
            agents: Agents {
                access: AgentAccess::Read,
                ..Agents::default()
            },
        };
        let endpoint: PathBuf = dir.path().join("run");
        let mut backend = Backend::start_with(Waker::default(), Keyring::memory());
        backend.send(Command::Agents(AgentsCommand::Policy {
            connections: agentable(&[connection]),
            host_keys: HostKeys::default(),
        }));
        backend.send(Command::Agents(AgentsCommand::Start {
            log: dir.path().join("agents.sqlite3"),
            log_days: 30,
            endpoint: Some(endpoint.clone()),
        }));
        assert_eq!(
            agents_said(&mut backend),
            AgentsEvent::Started { kept_aside: None }
        );
        let mut child = relay(&endpoint, dir.path());
        let mut stdin = child.stdin.take().unwrap();
        let lines = lines_of(&mut child);
        stdin.write_all(&line(&initialize(0))).unwrap();
        lines.recv_timeout(WAIT).expect("initialized");
        let initialized = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
        stdin.write_all(&line(&initialized)).unwrap();
        let query = "SELECT count(*)\n  FROM books";
        let arguments = json!({ "connection": "Bookshop · dev", "sql": query, "params": [] });
        stdin
            .write_all(&line(&call(1, "run_query", arguments)))
            .unwrap();
        lines.recv_timeout(WAIT).expect("an answer");
        // The call, as it ended: where, what, and how, without its values.
        let AgentsEvent::Called(called) = heard(&mut backend, |event| {
            matches!(event, AgentsEvent::Called(_))
        }) else {
            unreachable!()
        };
        assert_eq!(called.connection.as_deref(), Some("shop"));
        assert_eq!(called.tool, "run_query");
        assert_eq!(
            called.request.as_deref(),
            Some("SELECT count(*) FROM books")
        );
        assert_eq!((called.result.as_str(), called.rows), ("ok", Some(1)));
        // Stopped by its id, the session lets its agent go, and the relay
        // ends.
        backend.send(Command::Agents(AgentsCommand::StopSession(
            called.session.clone(),
        )));
        assert!(ended(&mut child).success());
        let gone = heard(
            &mut backend,
            |event| matches!(event, AgentsEvent::Sessions(open) if open.is_empty()),
        );
        assert_eq!(gone, AgentsEvent::Sessions(Vec::new()));
        // One that is gone is nothing to stop.
        backend.send(Command::Agents(AgentsCommand::StopSession(called.session)));
        backend.send(Command::Agents(AgentsCommand::Stop));
        assert_eq!(agents_said(&mut backend), AgentsEvent::Stopped);
    }

    #[test]
    fn an_agent_reads_through_the_relay_and_nothing_private_comes_back() {
        let dir = tempfile::tempdir().unwrap();
        let database = dir.path().join(format!("{MARKER}.db"));
        tabletist_db::fixtures::write_sqlite_bookshop(&database).unwrap();
        let connection = SavedConnection {
            id: ConnectionId("shop".into()),
            name: "Bookshop".into(),
            group: None,
            environment: Environment::Dev,
            read_only: None,
            password: PasswordMode::None,
            ssh_secret: PasswordMode::None,
            password_command: Vec::new(),
            spec: ConnectSpec::sqlite(database),
            agents: Agents {
                access: AgentAccess::Read,
                ..Agents::default()
            },
        };
        let endpoint: PathBuf = dir.path().join("run");
        let log = dir.path().join("agents.sqlite3");
        let mut backend = Backend::start_with(Waker::default(), Keyring::memory());
        backend.send(Command::Agents(AgentsCommand::Policy {
            connections: agentable(&[connection]),
            host_keys: HostKeys::default(),
        }));
        backend.send(Command::Agents(AgentsCommand::Start {
            log: log.clone(),
            log_days: 30,
            endpoint: Some(endpoint.clone()),
        }));
        assert_eq!(
            agents_said(&mut backend),
            AgentsEvent::Started { kept_aside: None }
        );
        let project = dir.path().join("bookshop-repo");
        std::fs::create_dir(&project).unwrap();
        let mut child = relay(&endpoint, &project);
        let mut stdin = child.stdin.take().unwrap();
        let lines = lines_of(&mut child);
        let mut seen = String::new();
        let mut answer = |message: Value, answered: bool| {
            stdin.write_all(&line(&message)).unwrap();
            if !answered {
                return Value::Null;
            }
            let said = lines.recv_timeout(WAIT).expect("an answer");
            seen.push_str(&said);
            serde_json::from_str::<Value>(&said).unwrap()
        };
        assert!(answer(initialize(0), true)["result"].is_object());
        // A notification, which nothing answers.
        let initialized = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
        answer(initialized, false);
        let listed = answer(call(1, "list_connections", json!({})), true);
        let text = listed["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .to_owned();
        assert!(text.contains("\"name\":\"Bookshop · dev\""), "{text}");
        let ran = answer(
            call(
                2,
                "run_query",
                json!({ "connection": "Bookshop · dev", "sql": "SELECT count(*) FROM books" }),
            ),
            true,
        );
        let text = ran["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .to_owned();
        assert!(text.contains("\"rows\":[[12]]"), "{text}");
        // A table that is not there: the database's error comes back.
        let failed = answer(
            call(
                3,
                "run_query",
                json!({ "connection": "Bookshop · dev", "sql": "SELECT * FROM no_such_table" }),
            ),
            true,
        );
        assert_eq!(failed["result"]["isError"], true, "{failed}");
        // The agent's end ends the session, and the relay with it.
        drop(stdin);
        assert!(ended(&mut child).success());
        let stderr = stderr_of(&mut child);
        assert!(!seen.contains(MARKER), "{seen}");
        assert!(!stderr.contains(MARKER), "{stderr}");
        // The app was told of the session, and where it works.
        let deadline = Instant::now() + WAIT;
        let told = loop {
            let told = backend.poll().into_iter().any(|event| {
                matches!(&event, Event::Agents(AgentsEvent::Sessions(open))
                    if open.iter().any(|session| session.connections == ["shop"]
                        && session.project.as_deref() == Some("bookshop-repo")))
            });
            if told || Instant::now() > deadline {
                break told;
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        assert!(told, "the backend says where the session works");
        // The log has the calls, under the project's name.
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let entries = runtime.block_on(async {
            tabletist_access::Log::open(&log)
                .unwrap()
                .log
                .latest(10)
                .await
                .unwrap()
        });
        assert_eq!(entries.len(), 3);
        assert!(
            entries
                .iter()
                .all(|entry| entry.project.as_deref() == Some("bookshop-repo")),
            "{entries:?}"
        );
        // A key that is not the one the app made.
        std::fs::write(endpoint.join("mcp.key"), "0".repeat(64)).unwrap();
        let (message, _) = refused(&endpoint, &project);
        assert!(message.contains("key"), "{message}");
        // Stopped, nothing answers: as if the app were not running.
        backend.send(Command::Agents(AgentsCommand::Stop));
        assert_eq!(agents_said(&mut backend), AgentsEvent::Stopped);
        // The key is the test's own now, and stays.
        for file in ["mcp.sock", "mcp.pipe"] {
            assert!(!endpoint.join(file).exists(), "{file}");
        }
        let (message, _) = refused(&endpoint, &project);
        assert_eq!(message, tabletist::endpoint::NOT_RUNNING);
    }
}

#[test]
fn the_commands_are_listed_and_query_says_its_inputs() {
    let help = tabletist().arg("--help").output().expect("run tabletist");
    assert!(help.status.success());
    let said = String::from_utf8_lossy(&help.stdout);
    for command in [
        "connections",
        "capabilities",
        "schemas",
        "tables",
        "describe",
        "query",
        "search",
        "doctor",
        "completions",
        "mcp",
    ] {
        assert!(said.contains(command), "{command}: {said}");
    }
    let query = tabletist()
        .args(["query", "--help"])
        .output()
        .expect("run tabletist");
    let said = String::from_utf8_lossy(&query.stdout);
    for option in [
        "--file",
        "--stdin",
        "--params",
        "--limit",
        "--timeout",
        "--format",
    ] {
        assert!(said.contains(option), "{option}: {said}");
    }
}

#[test]
fn a_query_takes_its_statement_from_one_place_and_says_so_otherwise() {
    let dir = tempfile::tempdir().unwrap();
    let endpoint = dir.path().join("run");
    for arguments in [
        // None.
        &["query", "Bookshop"][..],
        // Two.
        &["query", "Bookshop", "SELECT 1", "--stdin"],
        &["query", "Bookshop", "--file", "a.sql", "--stdin"],
        // A limit of nothing, and a time of nothing.
        &["query", "Bookshop", "SELECT 1", "--limit", "0"],
        &["query", "Bookshop", "SELECT 1", "--timeout", "0"],
        &["query", "Bookshop", "SELECT 1", "--format", "xml"],
    ] {
        let output = tabletist()
            .args(arguments)
            .arg("--endpoint")
            .arg(&endpoint)
            .output()
            .expect("run tabletist");
        assert_eq!(output.status.code(), Some(2), "{arguments:?}");
        assert!(output.stdout.is_empty(), "{arguments:?}");
    }
    // Parameters that are no JSON array: said as JSON, on stderr.
    let output = tabletist()
        .args([
            "query", "Bookshop", "SELECT ?", "--params", "{", "--format", "json",
        ])
        .arg("--endpoint")
        .arg(&endpoint)
        .output()
        .expect("run tabletist");
    assert_eq!(output.status.code(), Some(2));
    let error: serde_json::Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(error["error"]["code"], "invalid_params");
    assert!(output.stdout.is_empty());
}

#[test]
fn without_the_app_a_command_says_so_and_ends_with_its_code() {
    let dir = tempfile::tempdir().unwrap();
    let output = tabletist()
        .args(["connections", "--format", "json", "--endpoint"])
        .arg(dir.path().join("run"))
        .output()
        .expect("run tabletist");
    assert_eq!(output.status.code(), Some(3));
    assert!(output.stdout.is_empty());
    let error: serde_json::Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(error["error"]["code"], "not_running");
    let output = tabletist()
        .args(["connections", "--format", "table", "--endpoint"])
        .arg(dir.path().join("run"))
        .output()
        .expect("run tabletist");
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(
        said.starts_with("tabletist: Tabletist is not running")
            && said.ends_with("(not_running)\n"),
        "{said}"
    );
}

/// Help as JSON needs no app, and says what clap parses.
#[test]
fn help_as_json_needs_no_app() {
    let output = tabletist()
        .args(["help", "--json"])
        .env("HOME", "/nonexistent")
        .output()
        .expect("run tabletist");
    assert!(output.status.success());
    let help: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(help["schema_version"], 1);
    let names: Vec<&str> = help["commands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|command| command["name"].as_str().unwrap())
        .collect();
    for name in ["search", "doctor", "query", "mcp"] {
        assert!(names.contains(&name), "{names:?}");
    }
    for command in ["query", "describe", "search"] {
        let output = tabletist()
            .args(["help", command, "--json"])
            .output()
            .expect("run tabletist");
        assert!(output.status.success(), "{command}");
        let help: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(help["name"], command);
        assert_eq!(help["schema_version"], 1);
    }
    // Plain help as before, and a command that is not one.
    let plain = tabletist().args(["help", "query"]).output().unwrap();
    assert!(String::from_utf8_lossy(&plain.stdout).contains("Usage: tabletist query"));
    let wrong = tabletist().args(["help", "nothing"]).output().unwrap();
    assert_eq!(wrong.status.code(), Some(2));
    let mcp = tabletist().args(["mcp", "--help"]).output().unwrap();
    assert!(String::from_utf8_lossy(&mcp.stdout).contains("Tabletist MCP is deprecated"));
}

/// A connection named with a leading `-` is read as one past `--`: the
/// command goes on to look for the app (3), and is no usage error (2).
#[test]
fn a_connection_named_like_an_option_is_taken_past_the_options() {
    let dir = tempfile::tempdir().unwrap();
    let statement = dir.path().join("statement.sql");
    std::fs::write(&statement, "SELECT 1").unwrap();
    for args in [
        &["tables", "--", "-Production"][..],
        &["describe", "--", "-Production", "orders"],
        &["query", "--stdin", "--", "-Production"],
        &["tables", "--", "-Production · dev"],
        &["describe", "--", "-Production · dev", "orders"],
        &["query", "--stdin", "--", "-Production · dev"],
    ] {
        let output = tabletist()
            .args(&args[..1])
            .arg("--endpoint")
            .arg(dir.path().join("run"))
            .args(&args[1..])
            .stdin(std::fs::File::open(&statement).unwrap())
            .output()
            .expect("run tabletist");
        assert_eq!(
            output.status.code(),
            Some(3),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

/// An output that refuses what is written (a full disk) is said on
/// stderr, and the command fails (1): help and doctor alike.
#[cfg(target_os = "linux")]
#[test]
fn an_output_that_cannot_be_written_is_said_and_fails() {
    let dir = tempfile::tempdir().unwrap();
    for (args, says) in [
        (&["help"][..], "could not write the help"),
        (&["help", "--json"], "could not write the help"),
        (
            &["doctor", "--format", "json"],
            "could not write the report",
        ),
        (&["doctor"], "could not write the report"),
    ] {
        let output = tabletist()
            .args(args)
            .args(if args[0] == "doctor" {
                vec![
                    std::ffi::OsString::from("--endpoint"),
                    dir.path().join("run").into(),
                ]
            } else {
                Vec::new()
            })
            .env("HOME", dir.path())
            .env("XDG_CONFIG_HOME", dir.path().join("config"))
            .stdout(
                std::fs::File::options()
                    .write(true)
                    .open("/dev/full")
                    .unwrap(),
            )
            .output()
            .expect("run tabletist");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{args:?}: {stderr}");
        assert!(stderr.contains(says), "{args:?}: {stderr}");
    }
}

/// A reader that goes away is no failure: help ends as it would have, and
/// doctor with the status of what it found (here, the app closed: 3).
#[test]
fn a_reader_that_went_away_is_no_failure() {
    let dir = tempfile::tempdir().unwrap();
    for (args, code) in [
        (&["help", "--json"][..], 0),
        (&["help"], 0),
        (&["doctor", "--format", "json"], 3),
    ] {
        let mut command = tabletist();
        command.args(args);
        if args[0] == "doctor" {
            command.arg("--endpoint").arg(dir.path().join("run"));
        }
        let mut child = command
            .env("HOME", dir.path())
            .env("XDG_CONFIG_HOME", dir.path().join("config"))
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .expect("run tabletist");
        // Closed before the program writes, as a pager that quit is.
        drop(child.stdout.take());
        let output = child.wait_with_output().unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(code), "{args:?}: {stderr}");
        assert!(!stderr.contains("could not write"), "{args:?}: {stderr}");
    }
}

/// Doctor with the app closed: what to do, and exit 3, opening nothing.
#[test]
fn the_doctor_runs_with_the_app_closed() {
    let dir = tempfile::tempdir().unwrap();
    let output = tabletist()
        .args(["doctor", "--format", "json", "--endpoint"])
        .arg(dir.path().join("run"))
        .env("HOME", dir.path())
        .env("XDG_CONFIG_HOME", dir.path().join("config"))
        .env("XDG_DATA_HOME", dir.path().join("data"))
        .env("XDG_STATE_HOME", dir.path().join("state"))
        .output()
        .expect("run tabletist");
    assert_eq!(output.status.code(), Some(3));
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["app"]["reached"], false);
    // The machine's own policy is read where it is (/etc/tabletist on
    // Linux), and may turn access off first: doctor's own tests, with a
    // policy file of their own, tell the two apart.
    assert!(
        ["access_off", "policy_off"].contains(&report["status"].as_str().unwrap()),
        "{report}"
    );
    assert!(!report["actions"].as_array().unwrap().is_empty());
    // A report is one object or lines for a person: no CSV or JSON Lines
    // that would be read as rows.
    for format in ["csv", "jsonl"] {
        let output = tabletist()
            .args(["doctor", "--format", format])
            .output()
            .expect("run tabletist");
        assert_eq!(output.status.code(), Some(2), "{format}");
        assert!(output.stdout.is_empty(), "{format}");
    }
}

#[test]
fn each_shell_gets_its_completions() {
    for (shell, says) in [
        ("bash", "_tabletist()"),
        ("zsh", "#compdef tabletist"),
        ("fish", "complete -c tabletist"),
        ("powershell", "Register-ArgumentCompleter"),
    ] {
        let output = tabletist()
            .args(["completions", shell])
            .output()
            .expect("run tabletist");
        assert!(output.status.success(), "{shell}");
        let script = String::from_utf8_lossy(&output.stdout);
        assert!(script.contains(says), "{shell}");
        assert!(script.contains("query"), "{shell}");
    }
}

/// The commands against the app's agent server, run as a person or a
/// script runs them.
#[cfg(any(unix, windows))]
mod command_line {
    use std::io::{Read, Write};
    use std::path::PathBuf;
    use std::process::{Output, Stdio};
    use std::time::{Duration, Instant};

    use serde_json::{Value, json};
    use tabletist::backend::{
        AgentsCommand, AgentsEvent, Backend, Command, Event, Waker, agentable,
    };
    use tabletist::connections::{
        AgentAccess, Agents, ConnectionId, PasswordMode, SavedConnection,
    };
    use tabletist::env::Environment;
    use tabletist::secrets::Keyring;
    use tabletist_db::{ConnectSpec, HostKeys};

    use super::tabletist;

    const WAIT: Duration = Duration::from_secs(20);

    /// The app, serving one Bookshop to agents, and where it listens.
    struct Served {
        backend: Backend,
        dir: tempfile::TempDir,
    }

    impl Served {
        fn start() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let database = dir.path().join("shop.db");
            tabletist_db::fixtures::write_sqlite_bookshop(&database).unwrap();
            let connection = SavedConnection {
                id: ConnectionId("shop".into()),
                name: "Bookshop".into(),
                group: None,
                environment: Environment::Dev,
                read_only: None,
                password: PasswordMode::None,
                ssh_secret: PasswordMode::None,
                password_command: Vec::new(),
                spec: ConnectSpec::sqlite(database),
                agents: Agents {
                    access: AgentAccess::Read,
                    ..Agents::default()
                },
            };
            let mut backend = Backend::start_with(Waker::default(), Keyring::memory());
            backend.send(Command::Agents(AgentsCommand::Policy {
                connections: agentable(&[connection]),
                host_keys: HostKeys::default(),
            }));
            backend.send(Command::Agents(AgentsCommand::Start {
                log: dir.path().join("agents.sqlite3"),
                log_days: 30,
                endpoint: Some(dir.path().join("run")),
            }));
            let deadline = Instant::now() + WAIT;
            'started: loop {
                for event in backend.poll() {
                    match event {
                        Event::Agents(AgentsEvent::Started { .. }) => break 'started,
                        Event::Agents(AgentsEvent::Failed(why)) => panic!("{why}"),
                        _ => {}
                    }
                }
                assert!(Instant::now() < deadline, "the server did not start");
                std::thread::sleep(Duration::from_millis(20));
            }
            Self { backend, dir }
        }

        fn endpoint(&self) -> PathBuf {
            self.dir.path().join("run")
        }

        fn command(&self, arguments: &[&str]) -> std::process::Command {
            let mut command = tabletist();
            command
                .args(arguments)
                .arg("--endpoint")
                .arg(self.endpoint());
            command
        }

        fn run(&self, arguments: &[&str]) -> Output {
            self.command(arguments).output().expect("run tabletist")
        }

        /// The calls in the log, the newest first, once there are `count`.
        fn logged(&self, count: usize) -> Vec<tabletist_access::Entry> {
            let path = self.dir.path().join("agents.sqlite3");
            let runtime = tokio::runtime::Runtime::new().unwrap();
            let deadline = Instant::now() + WAIT;
            loop {
                let calls = runtime.block_on(async {
                    tabletist_access::Log::open_to_read(&path)
                        .unwrap()
                        .unwrap()
                        .latest(100)
                        .await
                        .unwrap()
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
    }

    impl Served {
        /// Waits until a command's session has made a call.
        #[cfg(unix)]
        fn wait_for_a_call(&mut self) {
            let deadline = Instant::now() + WAIT;
            loop {
                for event in self.backend.poll() {
                    if let Event::Agents(AgentsEvent::Sessions(open)) = event
                        && open.iter().any(|session| {
                            session.transport == tabletist_access::Transport::Cli
                                && session.last_call_at.is_some()
                        })
                    {
                        return;
                    }
                }
                assert!(Instant::now() < deadline, "no command called");
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }

    impl Drop for Served {
        fn drop(&mut self) {
            self.backend.send(Command::Agents(AgentsCommand::Stop));
        }
    }

    fn json_of(output: &Output) -> Value {
        assert!(
            output.status.success(),
            "{:?}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).unwrap()
    }

    #[test]
    fn a_script_reads_the_bookshop_in_every_format() {
        let served = Served::start();
        // Not a terminal: JSON, unasked.
        let listed = json_of(&served.run(&["connections"]));
        assert_eq!(listed["connections"][0]["name"], "Bookshop · dev");
        assert_eq!(
            listed["connections"][0]["limits"],
            json!({ "rows": 500, "timeout_seconds": 10 })
        );
        let tables = json_of(&served.run(&["tables", "Bookshop · dev"]));
        assert_eq!(tables["schema"], "main");
        let described = json_of(&served.run(&["describe", "Bookshop · dev", "books"]));
        assert_eq!(described["name"], "books");
        assert_eq!(described["primary_key"], json!(["id"]));

        // Bound, never written into the statement.
        let read = json_of(&served.run(&[
            "query",
            "Bookshop · dev",
            "SELECT id, title FROM books WHERE title = ?",
            "--params",
            r#"["Lanterns"]"#,
        ]));
        assert_eq!(read["rows"], json!([[3, "Lanterns"]]));
        assert_eq!(read["columns"][0]["kind"], "numeric");
        let quoted = json_of(&served.run(&[
            "query",
            "Bookshop · dev",
            "SELECT count(*) FROM books WHERE title = ?",
            "--params",
            r#"["x' OR '1'='1"]"#,
        ]));
        assert_eq!(quoted["rows"], json!([[0]]));

        // From a file, and from stdin.
        let file = served.dir.path().join("report.sql");
        std::fs::write(&file, "SELECT 'é' AS a, NULL AS a, '' AS b").unwrap();
        let csv = served.run(&[
            "query",
            "Bookshop · dev",
            "--file",
            file.to_str().unwrap(),
            "--format",
            "csv",
        ]);
        assert!(csv.status.success());
        assert_eq!(String::from_utf8_lossy(&csv.stdout), "a,a,b\né,,\"\"\n");
        let mut child = served
            .command(&["query", "Bookshop · dev", "--stdin", "--format", "jsonl"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(b"SELECT id FROM books ORDER BY id LIMIT 2")
            .unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success());
        let lines: Vec<Value> = String::from_utf8_lossy(&output.stdout)
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(lines.len(), 4);
        assert_eq!(lines[1], json!([1]));
        assert_eq!(lines[3]["row_count"], 2);

        // A limit that cuts, and the table a person reads.
        let table = served.run(&[
            "query",
            "Bookshop · dev",
            "SELECT id FROM books ORDER BY id",
            "--limit",
            "2",
            "--format",
            "table",
        ]);
        let said = String::from_utf8_lossy(&table.stdout);
        assert!(said.starts_with("id\n──\n 1\n 2\n(2 rows, "), "{said}");
        assert!(said.contains("row limit"), "{said}");
        assert!(!said.contains('\x1b'));

        // Refused, with a code and the exit code that goes with it.
        for (arguments, code, exit) in [
            (
                vec!["query", "Bookshop · dev", "DELETE FROM books"],
                "not_read_only",
                5,
            ),
            (
                vec!["query", "Nothing", "SELECT 1"],
                "unknown_connection",
                4,
            ),
            (
                vec!["describe", "Bookshop · dev", "nothing"],
                "unknown_table",
                4,
            ),
            (
                vec!["query", "Bookshop · dev", "SELECT * FROM nothing"],
                "query_failed",
                6,
            ),
        ] {
            let output = served.run(&arguments);
            assert_eq!(output.status.code(), Some(exit), "{arguments:?}");
            assert!(output.stdout.is_empty(), "{arguments:?}");
            let error: Value = serde_json::from_slice(&output.stderr).unwrap();
            assert_eq!(error["error"]["code"], code, "{arguments:?}");
        }
        let logged = served.logged(12);
        assert!(logged.iter().all(|entry| entry.transport == "cli"));
        let bound = logged
            .iter()
            .find(|entry| entry.params.as_deref() == Some(r#"["Lanterns"]"#))
            .unwrap();
        assert_eq!(bound.result, "ok");
    }

    /// Search finds names and nothing else, and is logged as a call.
    #[test]
    fn a_script_searches_the_bookshops_names() {
        let served = Served::start();
        let found = json_of(&served.run(&["search", "Bookshop · dev", "CUSTOMER"]));
        let matches = found["matches"].as_array().unwrap();
        assert!(
            matches
                .iter()
                .any(|found| found["table"] == "customers" && found["kind"] == "table"),
            "{found}"
        );
        assert!(
            matches
                .iter()
                .any(|found| found["table"] == "orders" && found["column"] == "customer_id"),
            "{found}"
        );
        assert_eq!(found["truncated"], false);
        assert_eq!(found["columns"], "searched");
        let views =
            json_of(&served.run(&["search", "Bookshop · dev", "customer", "--type", "view"]));
        assert_eq!(views["matches"].as_array().unwrap().len(), 1);
        let logged = served.logged(2);
        assert!(
            logged
                .iter()
                .all(|call| call.tool == "search_schema" && call.transport == "cli")
        );
        // A limit out of bounds is the command's to refuse.
        let wrong = served.run(&["search", "Bookshop · dev", "id", "--limit", "501"]);
        assert_eq!(wrong.status.code(), Some(2));
    }

    /// Doctor asks the app, which says how many connections are open,
    /// and reads no database: nothing is logged.
    #[test]
    fn the_doctor_finds_the_app_ready() {
        let served = Served::start();
        let home = tempfile::tempdir().unwrap();
        let output = served
            .command(&["doctor", "--format", "json"])
            .env("HOME", home.path())
            .env("XDG_CONFIG_HOME", home.path().join("config"))
            .env("XDG_DATA_HOME", home.path().join("data"))
            .env("XDG_STATE_HOME", home.path().join("state"))
            .output()
            .unwrap();
        let report = json_of(&output);
        assert_eq!(report["status"], "ready", "{report}");
        assert_eq!(report["app"]["connections"], 1);
        assert_eq!(report["app"]["version"], env!("CARGO_PKG_VERSION"));
        assert_eq!(report["revision"], 2);
        assert!(report["actions"].as_array().unwrap().is_empty());
        std::thread::sleep(Duration::from_millis(200));
        let path = served.dir.path().join("agents.sqlite3");
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let calls = runtime.block_on(async {
            tabletist_access::Log::open_to_read(&path)
                .unwrap()
                .unwrap()
                .latest(10)
                .await
                .unwrap()
        });
        assert!(calls.is_empty(), "{calls:?}");
    }

    #[test]
    fn a_reader_that_stops_early_ends_the_command_quietly() {
        let served = Served::start();
        // Far more than a pipe holds before its reader reads.
        let sql = "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n \
                   WHERE i < 400) SELECT i, printf('%.400c', 'x') FROM n";
        let mut child = served
            .command(&["query", "Bookshop · dev", sql, "--format", "csv"])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stdout = child.stdout.take().unwrap();
        let mut first = [0u8; 16];
        stdout.read_exact(&mut first).unwrap();
        drop(stdout);
        let output = child.wait_with_output().unwrap();
        assert_eq!(output.status.code(), Some(0));
        let said = String::from_utf8_lossy(&output.stderr);
        assert!(!said.contains("panicked"), "{said}");
    }

    /// How long a command takes against a running app, beside the
    /// program's own start (`--version`) and an MCP client's session
    /// through `tabletist mcp`. Run by hand, in release:
    /// `cargo test --release --test cli -- --ignored --nocapture measure`.
    #[test]
    #[ignore = "a measurement, run by hand"]
    fn measure_the_command_line() {
        use std::io::BufRead;
        let served = Served::start();
        let runs = 30;
        let timed = |what: &str, run: &mut dyn FnMut()| {
            run();
            let mut took: Vec<Duration> = (0..runs)
                .map(|_| {
                    let started = Instant::now();
                    run();
                    started.elapsed()
                })
                .collect();
            took.sort();
            let ms = |at: usize| took[at].as_secs_f64() * 1_000.0;
            println!(
                "{what:<44} median {:>6.1} ms   p90 {:>6.1} ms   min {:>6.1} ms",
                ms(runs / 2),
                ms(runs * 9 / 10),
                ms(0)
            );
        };
        timed("tabletist --version", &mut || {
            assert!(
                tabletist()
                    .arg("--version")
                    .output()
                    .unwrap()
                    .status
                    .success()
            );
        });
        timed("tabletist connections --format json", &mut || {
            assert!(
                served
                    .run(&["connections", "--format", "json"])
                    .status
                    .success()
            );
        });
        timed("tabletist describe books --format json", &mut || {
            let output = served.run(&["describe", "Bookshop · dev", "books", "--format", "json"]);
            assert!(output.status.success());
        });
        timed("tabletist query count(*) --format json", &mut || {
            let output = served.run(&[
                "query",
                "Bookshop · dev",
                "SELECT count(*) FROM books",
                "--format",
                "json",
            ]);
            assert!(output.status.success());
        });
        timed("tabletist query 500 rows --format csv", &mut || {
            let output = served.run(&[
                "query",
                "Bookshop · dev",
                "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 500) \
                 SELECT i, printf('%.100c', 'x') FROM n",
                "--format",
                "csv",
            ]);
            assert!(output.status.success());
        });
        timed("tabletist mcp: initialize + run_query", &mut || {
            let mut child = tabletist()
                .args(["mcp", "--endpoint"])
                .arg(served.endpoint())
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let mut stdin = child.stdin.take().unwrap();
            let mut lines = std::io::BufReader::new(child.stdout.take().unwrap()).lines();
            let messages = [
                json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
                    "protocolVersion": "2025-11-25", "capabilities": {},
                    "clientInfo": { "name": "measure", "version": "1" } } }),
                json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
                json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {
                    "name": "run_query", "arguments": {
                        "connection": "Bookshop · dev", "sql": "SELECT count(*) FROM books" } } }),
            ];
            for message in messages {
                writeln!(stdin, "{message}").unwrap();
                if message.get("id").is_some() {
                    lines.next().unwrap().unwrap();
                }
            }
            drop(stdin);
            child.wait().unwrap();
        });
    }

    /// `tabletist.com` reads the Bookshop as `tabletist` does.
    #[cfg(feature = "console")]
    #[test]
    fn the_console_program_reads_through_the_app() {
        let served = Served::start();
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_tabletist-console"))
            .args([
                "query",
                "Bookshop · dev",
                "SELECT count(*) FROM books",
                "--endpoint",
            ])
            .arg(served.endpoint())
            .output()
            .unwrap();
        assert_eq!(json_of(&output)["rows"], json!([[12]]));
        let logged = served.logged(1);
        assert_eq!(logged[0].transport, "cli");
    }

    /// Ctrl+C while the answer is written to a reader that stopped
    /// reading: the command still ends, with 130.
    #[cfg(unix)]
    #[test]
    fn an_answer_nobody_reads_does_not_keep_ctrl_c_from_ending_the_command() {
        let mut served = Served::start();
        // Far more than a pipe holds before its reader reads.
        let sql = "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n \
                   WHERE i < 400) SELECT i, printf('%.400c', 'x') FROM n";
        let mut child = served
            .command(&["query", "Bookshop · dev", sql, "--format", "csv"])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // Its first bytes are read, so the answer is being written; then its
        // stdout is held and never read again, and the pipe fills.
        let mut stdout = child.stdout.take().unwrap();
        let (began, writing) = std::sync::mpsc::channel();
        let (release, held) = std::sync::mpsc::channel::<()>();
        let reader = std::thread::spawn(move || {
            let mut first = [0u8; 2];
            let read = stdout.read_exact(&mut first).map(|()| first);
            let _ = began.send(read);
            let _ = held.recv();
            drop(stdout);
        });
        let first = writing
            .recv_timeout(WAIT)
            .expect("no answer began")
            .unwrap();
        assert_eq!(&first, b"i,");
        served.wait_for_a_call();
        let interrupted = std::process::Command::new("kill")
            .args(["-INT", &child.id().to_string()])
            .status()
            .unwrap();
        assert!(interrupted.success());
        let deadline = Instant::now() + Duration::from_secs(10);
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break status;
            }
            if Instant::now() > deadline {
                child.kill().unwrap();
                panic!("Ctrl+C did not end a command whose answer nobody reads");
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        assert_eq!(status.code(), Some(130));
        let mut said = String::new();
        std::io::Read::read_to_string(&mut child.stderr.take().unwrap(), &mut said).unwrap();
        // Interrupted while the answer was written, not before it came.
        assert!(said.contains("while the answer was written"), "{said}");
        release.send(()).unwrap();
        reader.join().unwrap();
    }

    /// Ctrl+C: the command ends with 130, and the app stops the statement.
    #[cfg(unix)]
    #[test]
    fn an_interrupted_query_is_stopped_at_the_database() {
        let mut served = Served::start();
        let tables: Vec<String> = (1..=6).map(|n| format!("order_items t{n}")).collect();
        let sum: Vec<String> = (1..=6).map(|n| format!("t{n}.quantity")).collect();
        let slow = format!(
            "SELECT count(*) FROM {} WHERE {} < 0",
            tables.join(", "),
            sum.join(" + ")
        );
        let child = served
            .command(&["query", "Bookshop · dev", &slow])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // Once the app has the command's call: the statement takes minutes.
        served.wait_for_a_call();
        let interrupted = std::process::Command::new("kill")
            .args(["-INT", &child.id().to_string()])
            .status()
            .unwrap();
        assert!(interrupted.success());
        let started = Instant::now();
        let output = child.wait_with_output().unwrap();
        let said = String::from_utf8_lossy(&output.stderr);
        assert_eq!(
            output.status.code(),
            Some(130),
            "{:?}: {said}",
            output.status
        );
        let error: Value = serde_json::from_str(&said).unwrap();
        assert_eq!(error["error"]["code"], "cancelled");
        assert!(output.stdout.is_empty());
        let logged = served.logged(1);
        assert_eq!(logged[0].tool, "run_query");
        assert_eq!(logged[0].result, "cancelled");
        assert!(started.elapsed() < Duration::from_secs(10));
    }
}
