//! A Tabletist of the test's own: its folders, its Bookshop, what its
//! person approved, and the processes the test starts, which end with it.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::time::{Duration, Instant};

use serde_json::Value as Json;
use tabletist_access::contract::{ParamType, Parameter};
use tabletist_core::approvals::keys::KeysGrant;
use tabletist_core::approvals::store::{self, Asking, DiskRecord, KeyringAnchor};
use tabletist_core::approvals::{
    Column, Edit, Granted, Guards, Level, Limits, ProposeGrant, ToPublish,
};
use tabletist_core::connections::target::keys_target;
use tabletist_core::connections::{
    AgentAccess, Agents, ConnectionId, PasswordMode, SavedConnection, SavedConnections,
};
use tabletist_core::env::Environment;
use tabletist_core::managed::Managed;
use tabletist_core::paths::AppDirs;
use tabletist_core::programs::Files;
use tabletist_core::proposals::{AllowedTable, Operation, Proposals};
use tabletist_core::secrets::{Keyring, approvals_account};
use tabletist_db::agent::{ColumnName, Tables};

use crate::store::FileStore;

/// Longer than any command may take: a test that reaches it hangs.
pub const WAIT: Duration = Duration::from_secs(40);

/// In the Bookshop's file name, which nothing may be told.
pub const MARKER: &str = "PRIVATE-service-41c9";

pub const SHOP: &str = "Bookshop · dev";
/// A connection of the same Bookshop that offers its published queries and
/// no more.
pub const COUNTER: &str = "Counter · dev";

/// A read that goes on for minutes unless it is stopped.
pub const LONG: &str = "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n \
                        WHERE i < 4000000000) SELECT count(*) FROM n";

pub struct Place {
    root: tempfile::TempDir,
    pub dirs: AppDirs,
}

/// What a command said.
#[derive(Debug)]
pub struct Said {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

impl Said {
    /// The one JSON object on stdout.
    pub fn json(&self) -> Json {
        assert_eq!(self.code, 0, "{self:?}");
        serde_json::from_str(&self.stdout).unwrap_or_else(|_| panic!("{self:?}"))
    }

    /// The code of the refusal on stderr; stdout is clean then.
    pub fn refusal(&self) -> String {
        assert_eq!(self.stdout, "", "{self:?}");
        let line = self.stderr.lines().last().unwrap_or_default();
        let said: Json = serde_json::from_str(line).unwrap_or_else(|_| panic!("{self:?}"));
        said["error"]["code"].as_str().unwrap().to_owned()
    }
}

/// How long an output may stay open once its command ended: only something
/// else that holds it, a process the command started, keeps it so.
const LETS_GO: Duration = Duration::from_secs(10);

/// One output of a command, read as it comes.
struct Heard {
    name: &'static str,
    said: Arc<Mutex<Vec<u8>>>,
    over: mpsc::Receiver<()>,
}

impl Heard {
    fn from(name: &'static str, pipe: Option<impl Read + Send + 'static>) -> Self {
        let said = Arc::new(Mutex::new(Vec::new()));
        let (tell, over) = mpsc::channel::<()>();
        let kept = Arc::clone(&said);
        std::thread::spawn(move || {
            let _over = tell;
            let Some(mut pipe) = pipe else { return };
            let mut part = [0; 4096];
            while let Ok(read @ 1..) = pipe.read(&mut part) {
                let mut kept = kept.lock().unwrap_or_else(PoisonError::into_inner);
                kept.extend_from_slice(&part[..read]);
            }
        });
        Self { name, said, over }
    }

    /// Whether it is at its end before `deadline`.
    fn ends(&self, deadline: Instant) -> bool {
        let left = deadline.saturating_duration_since(Instant::now());
        self.over.recv_timeout(left) != Err(mpsc::RecvTimeoutError::Timeout)
    }

    fn text(&self) -> String {
        let said = self.said.lock().unwrap_or_else(PoisonError::into_inner);
        String::from_utf8_lossy(&said).into_owned()
    }
}

/// What `child` said, once it ended, within `wait`, and its output did too;
/// or which of the two did not come, with what was said until then. A read
/// to the end alone would wait for whoever else holds the output, however
/// long that is.
pub fn ended(mut child: Child, wait: Duration) -> Result<Said, String> {
    let outputs = [
        Heard::from("stdout", child.stdout.take()),
        Heard::from("stderr", child.stderr.take()),
    ];
    let said = |code| Said {
        code,
        stdout: outputs[0].text(),
        stderr: outputs[1].text(),
    };
    let id = child.id();
    let deadline = Instant::now() + wait;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => {}
            waited => {
                let _ = child.kill();
                let _ = child.wait();
                let said = said(-1);
                return Err(format!(
                    "process {id} did not end within {wait:?}: {waited:?}, {said:?}"
                ));
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    let deadline = Instant::now() + LETS_GO;
    let held: Vec<_> = outputs
        .iter()
        .filter(|output| !output.ends(deadline))
        .map(|output| output.name)
        .collect();
    let said = said(status.code().unwrap_or(-1));
    match held.is_empty() {
        true => Ok(said),
        false => Err(format!(
            "process {id} ended, and another holds its {held:?} still: {said:?}"
        )),
    }
}

impl Place {
    /// A Bookshop served at Read, with `staff` hidden and the customers'
    /// addresses masked, and the same file offering one published query:
    /// all approved, and nothing running.
    pub fn new() -> Self {
        let place = Self::unapproved();
        place.approve();
        place
    }

    /// The same, asked for by the files and approved by nobody.
    pub fn unapproved() -> Self {
        let root = tempfile::Builder::new()
            .prefix("tabletist-p42-")
            .tempdir()
            .unwrap();
        let dirs = AppDirs::at(root.path());
        dirs.ensure().unwrap();
        let place = Self { root, dirs };
        let books = rusqlite::Connection::open(place.file()).unwrap();
        books
            .execute_batch(
                "CREATE TABLE books (id INTEGER PRIMARY KEY, title TEXT);
                 INSERT INTO books VALUES (1, 'Dune'), (2, 'Emma'), (3, 'Momo');
                 CREATE TABLE staff (id INTEGER PRIMARY KEY, name TEXT);
                 INSERT INTO staff VALUES (1, 'Mei Arakawa');
                 CREATE TABLE customers (id INTEGER PRIMARY KEY, name TEXT, email TEXT);
                 INSERT INTO customers VALUES (1, 'Ada', 'ada@example.com');",
            )
            .unwrap();
        place.set_access(true);
        place.save(&place.connections());
        place
    }

    pub fn root(&self) -> &Path {
        self.root.path()
    }

    /// The folder of the lock and the endpoints.
    pub fn endpoint(&self) -> PathBuf {
        self.dirs.agents_dir()
    }

    pub fn file(&self) -> PathBuf {
        self.root().join(format!("{MARKER}.db"))
    }

    pub fn connections(&self) -> Vec<SavedConnection> {
        let saved = |id: &str, name: &str, access| SavedConnection {
            id: ConnectionId(id.into()),
            name: name.into(),
            group: None,
            environment: Environment::Dev,
            read_only: Some(false),
            password: PasswordMode::None,
            ssh_secret: PasswordMode::None,
            password_command: Vec::new(),
            onepassword: None,
            spec: tabletist_db::ConnectSpec::sqlite(self.file()),
            agents: Agents {
                access,
                tables: Tables::AllExcept(vec!["staff".parse().unwrap()]),
                masked: vec!["customers.email".parse::<ColumnName>().unwrap()],
                timeout_secs: tabletist_core::connections::MAX_AGENT_TIMEOUT_SECS,
                ..Agents::default()
            },
        };
        vec![
            saved("shop", "Bookshop", AgentAccess::Read),
            saved("counter", "Counter", AgentAccess::Published),
        ]
    }

    /// Writes the connections, as an editor outside the app would.
    pub fn save(&self, connections: &[SavedConnection]) {
        let mut saved = SavedConnections::default();
        for connection in connections {
            saved.upsert(connection.clone());
        }
        saved.save(&self.dirs.connections_file()).unwrap();
        let text = std::fs::read_to_string(self.dirs.connections_file()).unwrap();
        assert!(SavedConnections::parse(&text).is_some(), "{text}");
    }

    /// The settings' switch for programs, as an editor would set it.
    pub fn set_access(&self, on: bool) {
        self.write(
            &self.dirs.settings_file(),
            &format!("[mcp]\nenabled = {on}\n"),
        );
    }

    pub fn write(&self, file: &Path, text: &str) {
        tabletist_core::util::write_atomic(file, text.as_bytes()).unwrap();
    }

    /// Puts the keyring in `state` (see `store.rs`), or takes it out of it.
    pub fn keyring(&self, state: &str, on: bool) {
        let file = self.root().join(format!("keyring.{state}"));
        match on {
            true => std::fs::write(file, "").unwrap(),
            false => std::fs::remove_file(file).unwrap(),
        }
    }

    /// How often the keyring would have asked the person something.
    pub fn prompts(&self) -> usize {
        std::fs::read_to_string(self.root().join("keyring.prompts"))
            .map_or(0, |asked| asked.lines().count())
    }

    /// A Bookshop where programs may propose changes of `books`, asked for
    /// by the files and approved, too.
    pub fn proposing() -> Self {
        let place = Self::unapproved();
        place.save(&place.with_proposals());
        place.approve_all(&place.with_proposals());
        place
    }

    pub fn with_proposals(&self) -> Vec<SavedConnection> {
        let mut connections = self.connections();
        connections[0].agents.proposals = Some(Proposals {
            tables: vec![AllowedTable {
                table: "main.books".parse().unwrap(),
                operations: vec![Operation::Update],
            }],
            limits: Default::default(),
        });
        connections
    }

    /// Runs `work` with the record's anchor, as the desktop has it: with
    /// the person there. What it asked them is not counted.
    pub fn as_desktop<T>(&self, work: impl FnOnce(&mut KeyringAnchor, &mut DiskRecord) -> T) -> T {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let mut anchor = KeyringAnchor {
            keyring: Keyring::start(FileStore::new(self.root())),
            asking: Asking::Person,
            account: approvals_account(&self.dirs.state),
            runtime: runtime.handle().clone(),
        };
        let mut file = DiskRecord {
            path: self.dirs.approvals_file(),
        };
        let before = self.prompts();
        let done = work(&mut anchor, &mut file);
        self.write(
            &self.root().join("keyring.prompts"),
            &"asked\n".repeat(before),
        );
        done
    }

    /// The person approves, on screen, everything the files ask.
    pub fn approve(&self) {
        self.approve_all(&self.connections());
    }

    pub fn approve_all(&self, connections: &[SavedConnection]) {
        let edits = self.edits(connections);
        self.as_desktop(|anchor, file| {
            let loaded = store::load(anchor, file);
            let approved =
                store::approve(anchor, file, &loaded.base, loaded.seen.as_ref(), &edits, 1);
            assert!(approved.lasted, "{:?}", approved.failure);
        });
    }

    /// What the person approves of `connections`: the switch, each at its
    /// own level, and the counter's query.
    pub fn edits(&self, connections: &[SavedConnection]) -> Vec<Edit> {
        let files = Files {
            enabled: true,
            keep_values: false,
            connections,
            managed: &Managed::None,
            home: None,
            descriptions: None,
        };
        let mut edits = vec![Edit::Server(true)];
        for saved in connections {
            if let Some(keys) = &saved.agents.keys {
                edits.push(Edit::GrantKeys {
                    connection: saved.id.0.clone(),
                    grant: Box::new(KeysGrant {
                        target: keys_target(saved).unwrap(),
                        keys: keys.clone(),
                        approved_ms: 1,
                    }),
                });
                continue;
            }
            let now = files.now(saved);
            let guards = Guards::of(&now.sources).unwrap();
            let target = now.target.unwrap();
            let published = saved.agents.access == AgentAccess::Published;
            edits.push(Edit::Grant {
                connection: saved.id.0.clone(),
                granted: Box::new(Granted {
                    level: match published {
                        true => Level::Published,
                        false => Level::Read,
                    },
                    target: target.clone(),
                    guards: guards.clone(),
                    limits: now.limits,
                }),
            });
            if let Some(proposals) = &saved.agents.proposals {
                edits.push(Edit::Propose {
                    connection: saved.id.0.clone(),
                    grant: Box::new(ProposeGrant {
                        target: target.clone(),
                        guards: guards.clone(),
                        environment: saved.environment,
                        writable: true,
                        proposals: proposals.clone(),
                        approved_ms: 1,
                    }),
                });
            }
            if published {
                edits.push(Edit::Publish(Box::new(ToPublish {
                    query: "q1".into(),
                    connection: saved.id.0.clone(),
                    name: "book_by_id".into(),
                    title: "A book".into(),
                    description: String::new(),
                    parameters: vec![Parameter {
                        name: "id".into(),
                        kind: ParamType::Integer,
                        description: String::new(),
                        nullable: false,
                        choices: None,
                    }],
                    slots: vec![0],
                    sql: "SELECT title FROM books WHERE id = ?".into(),
                    dialect: "sqlite".into(),
                    columns: vec![Column {
                        name: "title".into(),
                        kind: "text".into(),
                    }],
                    target,
                    guards,
                    limits: Limits {
                        rows: 10,
                        timeout_ms: 10_000,
                    },
                    attached: Vec::new(),
                })));
            }
        }
        edits
    }

    /// The program, with the folder of this place and no display.
    pub fn command(&self, arguments: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_tabletist-service-fixture"));
        command
            .args(arguments)
            .env("TABLETIST_FIXTURE_ROOT", self.root())
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }

    /// Runs a command to its end, which comes within [`WAIT`].
    #[track_caller]
    pub fn run(&self, arguments: &[&str]) -> Said {
        self.finished(self.command(arguments).spawn().unwrap())
    }

    /// What `child` said, once it ended and its output did.
    #[track_caller]
    pub fn finished(&self, child: Child) -> Said {
        ended(child, WAIT).unwrap_or_else(|why| panic!("{why}"))
    }

    pub fn start(&self) -> Said {
        self.run(&["service", "start", "--format", "json"])
    }

    /// A service that has a display to open windows on, as far as it knows.
    pub fn start_on_a_display(&self) -> Said {
        let mut start = self.command(&["service", "start", "--format", "json"]);
        self.finished(start.env("WAYLAND_DISPLAY", "none").spawn().unwrap())
    }

    pub fn stop(&self) -> Said {
        self.run(&["service", "stop", "--format", "json"])
    }

    pub fn status(&self) -> Json {
        self.run(&["service", "status", "--format", "json"]).json()
    }

    /// A call that is answered and kept with a reference: that.
    pub fn tracked(&self, asked: &[&str]) -> String {
        let said = self.run(&[asked, &["--reference", "--format", "json"]].concat());
        let told = said.json();
        let reference = told["call"]["reference"].as_str();
        reference.unwrap_or_else(|| panic!("{told}")).to_owned()
    }

    pub fn query(&self, connection: &str, sql: &str) -> Said {
        self.run(&["query", connection, sql, "--format", "json"])
    }

    /// Has a program propose that the second book is called `title`, and
    /// what it is told.
    pub fn proposes(&self, title: &str) -> Said {
        self.proposes_all(&serde_json::json!([{
            "op": "update", "table": "books", "key": { "id": 2 },
            "set": { "title": title },
        }]))
    }

    /// Has a program propose `changes` on the first connection.
    pub fn proposes_all(&self, changes: &Json) -> Said {
        self.proposes_into(changes, Stdio::piped())
    }

    /// The same, with the program's answer going to `stdout`.
    pub fn proposes_into(&self, changes: &Json, stdout: Stdio) -> Said {
        use std::io::Write;
        let mut command = self.command(&["propose", SHOP, "--json-stdin", "--format", "json"]);
        command.stdin(Stdio::piped()).stdout(stdout);
        let mut child = command.spawn().unwrap();
        let proposed = serde_json::json!({ "reason": "Its other title", "changes": changes });
        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(proposed.to_string().as_bytes()).unwrap();
        drop(stdin);
        self.finished(child)
    }

    /// The id of a proposal made so, which waits.
    pub fn propose(&self, title: &str) -> String {
        let told = self.proposes(title).json();
        assert_eq!(told["status"], "pending", "{told}");
        told["proposal"].as_str().unwrap().to_owned()
    }

    /// How a proposal stands, as a program is told.
    pub fn proposal(&self, id: &str) -> Json {
        self.run(&["proposal", id, "--format", "json"]).json()
    }

    /// The second book's title, as the file has it.
    pub fn title(&self) -> String {
        let books = rusqlite::Connection::open(self.file()).unwrap();
        let read = "SELECT title FROM books WHERE id = 2";
        books.query_row(read, [], |row| row.get(0)).unwrap()
    }

    /// The guarded restart, of the run `meant` or of the one there.
    pub fn restart(&self, meant: Option<&str>) -> Json {
        let words: Vec<&str> = std::iter::once("restart").chain(meant).collect();
        self.run(&words).json()
    }

    /// `serve` in the foreground, once it says it is ready.
    #[track_caller]
    pub fn serve(&self) -> Child {
        self.serves(&mut self.command(&["serve", "--format", "json"]), "serving")
    }

    /// `serve` as the system starts it at login, once it says `result`.
    #[track_caller]
    pub fn at_login(&self, result: &str) -> Child {
        let words = ["serve", "--at-login", "--format", "json"];
        self.serves(&mut self.command(&words), result)
    }

    #[track_caller]
    fn serves(&self, command: &mut Command, result: &str) -> Child {
        let mut child = command.spawn().unwrap();
        let mut stdout = child.stdout.take().unwrap();
        let (tell, told) = mpsc::channel();
        std::thread::spawn(move || {
            // A byte at a time: what comes after the line is left.
            let (mut line, mut byte) = (Vec::new(), [0]);
            while !line.ends_with(b"\n") && stdout.read(&mut byte).is_ok_and(|read| read == 1) {
                line.push(byte[0]);
            }
            let _ = tell.send((line, stdout));
        });
        let Ok((line, stdout)) = told.recv_timeout(WAIT) else {
            let _ = child.kill();
            panic!("the service said nothing: {:?}", ended(child, WAIT));
        };
        child.stdout = Some(stdout);
        let said = serde_json::from_slice::<Json>(&line).unwrap_or_default();
        if said["result"] != result {
            let _ = child.kill();
            let line = String::from_utf8_lossy(&line).into_owned();
            panic!("{line:?}, then {:?}", ended(child, WAIT));
        }
        child
    }

    /// Waits until `holds` says so of the service's status.
    pub fn until(&self, what: &str, holds: impl Fn(&Json) -> bool) -> Json {
        let deadline = Instant::now() + WAIT;
        loop {
            let status = self.status();
            if holds(&status) {
                return status;
            }
            assert!(Instant::now() < deadline, "never {what}: {status}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// The processes that run the service of this place, found by its
    /// folder among their arguments, which no other place's have.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    pub fn services(&self) -> Vec<u32> {
        let folder = self.endpoint().to_string_lossy().into_owned();
        let mut found = crate::processes::all();
        found.retain(|id| {
            let words = crate::processes::arguments(*id);
            words.contains(&folder) && words.iter().any(|word| word == "serve")
        });
        found
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    pub fn services(&self) -> Vec<u32> {
        Vec::new()
    }
}

/// Nothing the test started is left: the service is asked to stop, and one
/// that does not is ended, found by this place's own folder.
impl Drop for Place {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(self.root().join("keyring.stuck"));
        let stopped = self.command(&["service", "stop"]).spawn();
        let stopped = stopped.map(|stop| ended(stop, WAIT));
        if !std::thread::panicking() && !matches!(&stopped, Ok(Ok(said)) if said.code == 0) {
            eprintln!("the service did not stop: {stopped:?}");
        }
        for id in self.services() {
            let _ = Command::new("kill").args(["-9", &id.to_string()]).status();
        }
    }
}
