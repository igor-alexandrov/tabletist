//! Programs and the keys of a Redis connection, from end to end: the app's
//! backend on an endpoint of its own, the built command line beside raw
//! lines of its protocol, and a `redis-server` each test starts, reached
//! as a user with no more rights than programs need. Without the binary
//! each test prints "skipped" and passes.

// `allow-unwrap-in-tests` does not cover helpers in an integration-test crate.
#![allow(clippy::unwrap_used)]
#![cfg(any(unix, windows))]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde_json::{Value as Json, json};
use tabletist::backend::{
    AgentsCommand, AgentsEvent, Backend, Command as Ask, Event, RedisServed, Waker, agent_names,
    agentable,
};
use tabletist::connections::target::keys_target;
use tabletist::connections::{AgentAccess, Agents, ConnectionId, PasswordMode, SavedConnection};
use tabletist::endpoint;
use tabletist::env::Environment;
use tabletist::secrets::Keyring;
use tabletist_db::fixtures::redis_server::{TestServer, encode};
use tabletist_db::redis::restricted::PROGRAM_READS;
use tabletist_db::{ConnectSpec, HostKeys};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const WAIT: Duration = Duration::from_secs(20);
const CACHE: &str = "Bookshop cache · dev";

/// In every key and value outside the grant, and every one no log may hold.
const MARKER: &str = "PRIVATE-7f3a";

/// Everything the app wrote to its general log.
static SAID: Mutex<String> = Mutex::new(String::new());

struct Caught;

impl log::Log for Caught {
    fn enabled(&self, _: &log::Metadata) -> bool {
        true
    }

    fn log(&self, record: &log::Record) {
        SAID.lock()
            .unwrap()
            .push_str(&format!("{}\n", record.args()));
    }

    fn flush(&self) {}
}

fn args(words: &[&[u8]]) -> Vec<Vec<u8>> {
    words.iter().map(|word| word.to_vec()).collect()
}

/// A server whose `reader` may send what programs' reads are made of, on
/// every key: what is not told is held back here, not by Redis.
fn server(commands: &[&[&[u8]]]) -> Option<TestServer> {
    let server = TestServer::start(&[])?;
    let commands: Vec<_> = commands.iter().map(|words| args(words)).collect();
    for reply in server.send_all(None, &commands).unwrap() {
        reply.unwrap();
    }
    let mut rule = vec!["ACL", "SETUSER", "reader", "reset", "on", "nopass", "~*"];
    let rights: Vec<String> = PROGRAM_READS
        .iter()
        .map(|name| format!("+{}", name.to_lowercase()))
        .collect();
    rule.extend(rights.iter().map(String::as_str));
    server.send(&rule).unwrap();
    Some(server)
}

fn saved(name: &str, spec: ConnectSpec) -> SavedConnection {
    SavedConnection {
        id: ConnectionId(name.into()),
        name: name.into(),
        group: None,
        environment: Environment::Dev,
        read_only: None,
        password: PasswordMode::None,
        ssh_secret: PasswordMode::None,
        password_command: Vec::new(),
        onepassword: None,
        spec,
        agents: Agents {
            access: AgentAccess::Read,
            ..Agents::default()
        },
    }
}

/// The command a [`Relay`] holds back, and whom it tells.
type Held = Arc<Mutex<Option<(&'static str, SyncSender<()>)>>>;

/// Stands between the app and a server, and can hold one request back: the
/// test then knows that the call is under way, and that it has no answer.
/// Dropped, it closes what it passes on and has ended every thread it began.
struct Relay {
    port: u16,
    held: Held,
    over: Arc<AtomicBool>,
    accepting: Option<JoinHandle<()>>,
}

impl Relay {
    /// To the server on `port` of this machine.
    fn to(port: u16) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let own = listener.local_addr().unwrap().port();
        let (held, over) = (Held::default(), Arc::new(AtomicBool::new(false)));
        let (hold, ended) = (held.clone(), over.clone());
        let accepting = std::thread::spawn(move || {
            let mut passing = Vec::new();
            for app in listener.incoming() {
                if ended.load(Ordering::SeqCst) {
                    break;
                }
                let begun = app.and_then(|app| Passing::begin(app, port, hold.clone()));
                passing.extend(begun.ok());
            }
            for each in passing {
                each.end();
            }
        });
        Self {
            port: own,
            held,
            over,
            accepting: Some(accepting),
        }
    }

    /// The next `command` never reaches the server, and what this gives is
    /// told when all of it came. Once that is dropped, nothing is held.
    fn hold(&self, command: &'static str) -> Receiver<()> {
        let (tell, told) = sync_channel(1);
        *self.held.lock().unwrap() = Some((command, tell));
        told
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.over.store(true, Ordering::SeqCst);
        // Wakes the listener, which then sees that it is over.
        let _ = TcpStream::connect(("127.0.0.1", self.port));
        let ended = self.accepting.take().map(JoinHandle::join);
        if !std::thread::panicking() {
            ended.unwrap().unwrap();
        }
    }
}

/// One connection of a [`Relay`]: a thread for each way.
struct Passing {
    ends: [TcpStream; 2],
    threads: [JoinHandle<()>; 2],
}

impl Passing {
    fn begin(app: TcpStream, port: u16, held: Held) -> std::io::Result<Self> {
        let server = TcpStream::connect(("127.0.0.1", port))?;
        let ends = [app.try_clone()?, server.try_clone()?];
        let asked = [app.try_clone()?, server.try_clone()?];
        let answered = [server, app];
        Ok(Self {
            ends,
            threads: [
                std::thread::spawn(move || {
                    let [from, to] = &asked;
                    let _ = pass_requests(&mut BufReader::new(from), &mut &*to, &held);
                    close(&asked);
                }),
                std::thread::spawn(move || {
                    let [from, to] = &answered;
                    let _ = std::io::copy(&mut &*from, &mut &*to);
                    close(&answered);
                }),
            ],
        })
    }

    fn end(self) {
        close(&self.ends);
        for thread in self.threads {
            thread.join().unwrap();
        }
    }
}

/// Closes both ends, whoever else holds or reads them.
fn close(ends: &[TcpStream; 2]) {
    for end in ends {
        let _ = end.shutdown(Shutdown::Both);
    }
}

/// Passes on whole requests until `from` ends, without the one that is held.
fn pass_requests(from: &mut impl BufRead, to: &mut impl Write, held: &Held) -> std::io::Result<()> {
    loop {
        let words = request(from)?;
        let tell = held
            .lock()
            .unwrap()
            .take_if(|(command, _)| words[0] == command.as_bytes());
        if tell.is_some_and(|(_, tell)| tell.send(()).is_ok()) {
            continue;
        }
        let words: Vec<&[u8]> = words.iter().map(Vec::as_slice).collect();
        to.write_all(&encode(&words))?;
    }
}

/// The next request, however it comes in parts: an array of bulk strings,
/// as [`encode`] writes one. Anything else is an error, and so is the end.
fn request(from: &mut impl BufRead) -> std::io::Result<Vec<Vec<u8>>> {
    let words = header(from, '*')?;
    (0..words.max(1))
        .map(|_| {
            let mut word = vec![0; header(from, '$')?];
            from.read_exact(&mut word)?;
            from.read_exact(&mut [0; 2])?;
            Ok(word)
        })
        .collect()
}

/// The number on a line that begins with `kind`.
fn header(from: &mut impl BufRead, kind: char) -> std::io::Result<usize> {
    let mut line = String::new();
    from.read_line(&mut line)?;
    line.strip_prefix(kind)
        .and_then(|line| line.strip_suffix("\r\n"))
        .and_then(|number| number.parse().ok())
        .ok_or_else(|| std::io::ErrorKind::InvalidData.into())
}

/// The app, and where it listens.
struct App {
    backend: Backend,
    dir: tempfile::TempDir,
    cache: SavedConnection,
}

impl App {
    /// Serves the Bookshop's file for SQL, and `database` of `server` with
    /// what `allowed` says.
    fn start(server: &TestServer, database: u32, allowed: Json) -> Self {
        Self::start_on(server.port, database, allowed)
    }

    /// [`start`](Self::start), with the server reached on `port`.
    fn start_on(port: u16, database: u32, allowed: Json) -> Self {
        // Set once for the whole program.
        if log::set_logger(&Caught).is_ok() {
            log::set_max_level(log::LevelFilter::Trace);
        }
        let mut spec = ConnectSpec::redis("127.0.0.1", port);
        spec.user = "reader".into();
        spec.redis.get_or_insert_default().database = database;
        let mut app = Self {
            backend: Backend::start_with(Waker::default(), Keyring::memory()),
            dir: tempfile::tempdir().unwrap(),
            cache: saved("Bookshop cache", spec),
        };
        tabletist_db::fixtures::write_sqlite_bookshop(&app.dir.path().join("shop.db")).unwrap();
        app.grant(Some(allowed));
        app.backend.send(Ask::Agents(AgentsCommand::Start {
            log: app.dir.path().join("agents.sqlite3"),
            log_days: 30,
            endpoint: Some(app.endpoint()),
        }));
        app.wait(|event| matches!(event, AgentsEvent::Started { .. }));
        app
    }

    fn wait(&mut self, done: impl Fn(&AgentsEvent) -> bool) {
        let deadline = Instant::now() + WAIT;
        loop {
            for event in self.backend.poll() {
                if let Event::Agents(event) = event
                    && done(&event)
                {
                    return;
                }
            }
            assert!(Instant::now() < deadline, "the app did not say it");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// What programs may read from now on.
    fn grant(&mut self, allowed: Option<Json>) {
        let shop = saved(
            "Bookshop",
            ConnectSpec::sqlite(self.dir.path().join("shop.db")),
        );
        let redis = allowed.map(|allowed| RedisServed {
            id: self.cache.id.clone(),
            name: agent_names(std::slice::from_ref(&self.cache)).remove(0),
            environment: Some("dev".into()),
            spec: self.cache.spec.clone(),
            password: PasswordMode::None,
            ssh_secret: PasswordMode::None,
            password_command: Vec::new(),
            target: keys_target(&self.cache).unwrap(),
            allowed: serde_json::from_value(allowed).unwrap(),
        });
        self.backend.send(Ask::Agents(AgentsCommand::Policy {
            connections: agentable(&[shop, self.cache.clone()]),
            offered: Vec::new(),
            host_keys: HostKeys::default(),
            notes: Default::default(),
            redis: redis.into_iter().collect(),
        }));
    }

    fn endpoint(&self) -> PathBuf {
        self.dir.path().join("run")
    }

    fn command(&self, words: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_tabletist"));
        command
            .args(&words[..1])
            .arg("--endpoint")
            .arg(self.endpoint())
            .args(&words[1..])
            .stdin(Stdio::null());
        command
    }

    fn run(&self, words: &[&str]) -> Output {
        self.command(words).output().unwrap()
    }

    /// A command's JSON.
    fn json(&self, words: &[&str]) -> Json {
        let mut words = words.to_vec();
        words.splice(1..1, ["--format", "json"]);
        let output = self.run(&words);
        assert!(output.status.success(), "{words:?}: {output:?}");
        assert!(output.stderr.is_empty(), "{words:?}: {output:?}");
        serde_json::from_slice(&output.stdout).unwrap()
    }

    /// A refused command's exit code and code; it says nothing on stdout.
    fn refused(&self, words: &[&str]) -> (i32, String) {
        let mut words = words.to_vec();
        words.splice(1..1, ["--format", "json"]);
        let output = self.run(&words);
        assert!(output.stdout.is_empty(), "{words:?}: {output:?}");
        let said = String::from_utf8(output.stderr).unwrap();
        assert!(!said.contains(MARKER), "{said}");
        let said: Json = serde_json::from_str(&said).unwrap();
        (
            output.status.code().unwrap(),
            said["error"]["code"].as_str().unwrap().to_owned(),
        )
    }

    /// What a session of `revision` is answered to `line`: its raw bytes.
    fn wire(&self, revision: u32, line: &Json) -> String {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let (mut stream, _) = endpoint::reach::greet_telling(
                &self.endpoint(),
                Some(endpoint::Client::Cli),
                Some(revision),
                WAIT,
            )
            .await
            .unwrap();
            stream
                .write_all(format!("{line}\n").as_bytes())
                .await
                .unwrap();
            let mut answer = String::new();
            stream.read_to_string(&mut answer).await.unwrap();
            answer
        })
    }

    fn wire_json(&self, line: &Json) -> Json {
        serde_json::from_str(&self.wire(5, line)).unwrap()
    }

    /// The log of calls, the oldest first.
    fn logged(&self) -> Vec<tabletist_access::Entry> {
        tokio::runtime::Runtime::new().unwrap().block_on(async {
            let path = self.dir.path().join("agents.sqlite3");
            let log = tabletist_access::Log::open_to_read(&path).unwrap().unwrap();
            let mut calls = log.latest(1000).await.unwrap();
            calls.reverse();
            calls
        })
    }

    /// Nothing outside the grant, and no key, is in either log.
    fn assert_logs_keep_nothing(&self) {
        for entry in std::fs::read_dir(self.dir.path()).unwrap() {
            let path = entry.unwrap().path();
            if path.to_string_lossy().contains("agents.sqlite3") {
                let bytes = std::fs::read(&path).unwrap();
                let found = bytes
                    .windows(MARKER.len())
                    .any(|bytes| bytes == MARKER.as_bytes());
                assert!(!found, "{}", path.display());
            }
        }
        let said = SAID.lock().unwrap();
        assert!(said.contains("list_keys"), "nothing was caught");
        assert!(!said.contains(MARKER), "{said}");
    }
}

fn grant(access: &str, prefixes: Json) -> Json {
    json!({ "access": access, "prefixes": prefixes, "limits": {
        "keys": 100, "elements": 50, "bytes": 16384, "steps": 100, "timeout_secs": 10,
    } })
}

fn key(op: &str, key: &str) -> Json {
    json!({ "op": op, "connection": CACHE, "key": { "text": key } })
}

/// Every command `server` is sent from now on, by whom.
fn monitor(server: &TestServer) -> impl Iterator<Item = String> + use<> {
    let mut stream = TcpStream::connect(("127.0.0.1", server.port)).unwrap();
    stream.set_read_timeout(Some(WAIT)).unwrap();
    stream.write_all(&encode(&[b"MONITOR"])).unwrap();
    let mut lines = BufReader::new(stream).lines().map(Result::unwrap);
    assert_eq!(lines.next().unwrap(), "+OK");
    lines
}

#[test]
fn a_restricted_user_s_keys_are_read_by_commands_and_by_lines_alike() {
    let big = vec![b'x'; 300_000];
    let Some(server) = server(&[
        &[b"SET", b"session:PRIVATE-7f3a-zero", b"another database"],
        &[b"SELECT", b"2"],
        &[b"SET", b"session:1", b"ada", b"PX", b"600000"],
        &[b"SET", "session:книга".as_bytes(), b"grace"],
        &[b"SET", b"session:[a]*?", b"brackets"],
        &[b"SET", b"session:a", b"plain"],
        &[b"SET", b"cart\\*:1", b"literal"],
        &[b"SET", b"cartX:PRIVATE-7f3a", b"no"],
        &[b"SET", b"\xff\x00:1", b"\x00\xfe"],
        &[b"HSET", b"session:hash", b"sku", b"b-17", b"qty", b"2"],
        &[b"SET", b"session:big", &big],
        &[b"SET", b"secret:PRIVATE-7f3a", b"PRIVATE-7f3a"],
    ]) else {
        return;
    };
    // The ninth key makes Redis grow the database's table, and it moves the
    // keys over a bucket at a time, on lookups and on a timer. Were that to
    // end between two listings, they would give the same keys in another
    // order. Each lookup moves a bucket that holds a key while any is left,
    // and the ten keys fill ten at most, so ten lookups end it.
    let seeded = 10;
    let mut lookups = args(&[b"MGET"]);
    lookups.extend(vec![b"session:a".to_vec(); seeded]);
    let replies: Vec<String> = server
        .send_all(None, &[args(&[b"SELECT", b"2"]), lookups])
        .unwrap()
        .into_iter()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(replies, ["OK".to_owned(), vec!["plain"; seeded].join(" ")]);
    let app = App::start(
        &server,
        2,
        // One prefix with a glob's characters in it, one that is no text.
        grant(
            "values",
            json!(["session:", "cart\\*:", { "base64": "/wA=" }]),
        ),
    );
    let sent = monitor(&server);

    // Discovery.
    let connections = app.json(&["connections"]);
    let listed: Vec<&str> = connections["connections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["name"].as_str().unwrap())
        .collect();
    assert_eq!(listed, ["Bookshop · dev", CACHE]);
    let offered = app.json(&["capabilities", CACHE]);
    assert_eq!(
        (&offered["access"], &offered["database"]),
        (&json!("values"), &json!(2))
    );
    assert!(!offered.to_string().contains("127.0.0.1"));
    assert!(!offered.to_string().contains("reader"));

    // The same page by a command and by a line.
    let page = app.json(&["keys", CACHE]);
    let mut wire = app.wire_json(&json!({ "op": "keys", "connection": CACHE }));
    assert_eq!(wire["page"].take(), page);
    let mut names: Vec<(&str, &str)> = page["keys"]
        .as_array()
        .unwrap()
        .iter()
        .map(|key| {
            (
                key["key"].as_str().unwrap(),
                key["encoding"].as_str().unwrap(),
            )
        })
        .collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            ("/wA6MQ==", "base64"),
            ("cart\\*:1", "utf8"),
            ("session:1", "utf8"),
            ("session:[a]*?", "utf8"),
            ("session:a", "utf8"),
            ("session:big", "utf8"),
            ("session:hash", "utf8"),
            ("session:книга", "utf8"),
        ]
    );
    assert_eq!(
        (&page["complete"], &page["continuation"]),
        (&json!(true), &Json::Null)
    );

    // A glob narrows; escaped, it is one name.
    for (pattern, found) in [
        ("session:[a]*", vec!["session:a"]),
        (r"session:\[a\]\*\?", vec!["session:[a]*?"]),
        ("secret:*", vec![]),
        ("*PRIVATE*", vec![]),
    ] {
        let page = app.json(&["keys", CACHE, "--pattern", pattern]);
        let names: Vec<&str> = page["keys"]
            .as_array()
            .unwrap()
            .iter()
            .map(|key| key["key"].as_str().unwrap())
            .collect();
        assert_eq!(names, found, "{pattern}");
    }

    // Expiry.
    let ttl = app.json(&["ttl", CACHE, "session:1"]);
    assert_eq!(ttl["state"], "expiring");
    assert!((1..=600_000).contains(&ttl["ttl_ms"].as_u64().unwrap()));
    let still = json!({ "key": "session:книга", "encoding": "utf8", "state": "persistent",
                        "ttl_ms": null });
    assert_eq!(app.json(&["ttl", CACHE, "session:книга"]), still);
    assert_eq!(
        app.wire_json(&key("key_ttl", "session:книга"))["key"],
        still
    );
    server
        .send_all(
            None,
            &[args(&[b"SELECT", b"2"]), args(&[b"DEL", b"session:1"])],
        )
        .unwrap();
    // Gone between two calls: an answer, and a success.
    assert_eq!(app.json(&["ttl", CACHE, "session:1"])["state"], "missing");
    assert_eq!(
        app.json(&["inspect", CACHE, "session:1"])["state"],
        "missing"
    );

    // Values.
    let hash = app.json(&["inspect", CACHE, "session:hash"]);
    assert_eq!(
        (&hash["type"], &hash["length"]),
        (&json!("hash"), &json!(2))
    );
    assert_eq!(hash["preview"]["fields"][0]["value"]["value"], "b-17");
    assert_eq!(
        app.wire_json(&key("inspect_key", "session:hash"))["key"],
        hash
    );
    let binary = app.json(&["inspect", CACHE, "/wA6MQ==", "--base64"]);
    assert_eq!(
        binary["preview"]["string"],
        json!({ "value": "AP4=", "encoding": "base64" })
    );
    let large = app.json(&["inspect", CACHE, "session:big"]);
    let shown = &large["preview"]["string"];
    assert_eq!(shown["value"].as_str().unwrap().len(), 16_384);
    assert_eq!(shown["cut_of"], 300_000);
    assert_eq!(large["preview_complete"], false);

    // Compact, the same on a line of its own.
    let compact = app.run(&["inspect", CACHE, "session:hash", "--compact"]);
    let compact = String::from_utf8(compact.stdout).unwrap();
    assert_eq!(compact.lines().count(), 1, "{compact}");
    let mut compact: Json = serde_json::from_str(&compact).unwrap();
    assert_eq!(
        compact.as_object_mut().unwrap().remove("compact"),
        Some(json!(1))
    );
    assert_eq!(compact, hash);
    // SQL beside it is kept under a reference by the same app.
    let tables = app.json(&["tables", "Bookshop · dev", "--reference"]);
    assert_eq!(tables["call"]["recorded"], true, "{tables}");

    // Outside: the same words, there or not, and by whatever road.
    for command in ["ttl", "inspect"] {
        for outside in [
            "secret:PRIVATE-7f3a",
            "cartX:PRIVATE-7f3a",
            "secret:none",
            "session",
        ] {
            assert_eq!(
                app.refused(&[command, CACHE, outside]),
                (5, "key_not_allowed".to_owned())
            );
        }
    }
    let there = app.wire(5, &key("inspect_key", "secret:PRIVATE-7f3a"));
    assert_eq!(there, app.wire(5, &key("inspect_key", "secret:none")));
    assert!(!there.contains(MARKER));

    // SQL on Redis, keys of SQL.
    assert_eq!(
        app.refused(&["query", CACHE, "SELECT 1"]),
        (5, "keys_only".to_owned())
    );
    assert_eq!(app.refused(&["tables", CACHE]), (5, "keys_only".to_owned()));
    assert_eq!(
        app.refused(&["keys", "Bookshop · dev"]),
        (2, "not_supported".to_owned())
    );
    assert_eq!(
        app.refused(&["keys", CACHE, "--continue", "scan_PRIVATE-7f3a"]),
        (4, "unknown_continuation".to_owned())
    );
    // A mistake in what is typed is never said back.
    for words in [
        &["keys", CACHE, "--patern", "PRIVATE-7f3a"][..],
        &[
            "keys",
            CACHE,
            "--pattern",
            "a",
            "--continue",
            "PRIVATE-7f3a",
        ],
        &["ttl", CACHE, "session:1", "PRIVATE-7f3a"],
        &["inspect", CACHE, "PRIVATE-7f3a", "--base64"],
        // No call for a key is kept to be run again.
        &["keys", CACHE, "--reference"],
        &["ttl", CACHE, "session:1", "--investigation", "PRIVATE-7f3a"],
        &["inspect", CACHE, "session:1", "--reference"],
    ] {
        let output = app.run(words);
        assert_eq!(output.status.code(), Some(2), "{words:?}");
        let said = String::from_utf8(output.stderr).unwrap();
        assert!(!said.contains(MARKER), "{said}");
    }

    // An older command line is told of none of it.
    for revision in 1..=4 {
        let told = app.wire(revision, &json!({ "op": "connections" }));
        assert!(!told.contains("Redis") && !told.contains(CACHE), "{told}");
        for line in [
            json!({ "op": "keys", "connection": CACHE }),
            key("key_ttl", "session:a"),
        ] {
            let told: Json = serde_json::from_str(&app.wire(revision, &line)).unwrap();
            assert_eq!(told["code"], "invalid_arguments", "{revision}");
        }
        let told = app.wire(revision, &json!({ "op": "schemas", "connection": CACHE }));
        assert!(told.contains("unknown_connection"), "{told}");
    }

    // What Redis was sent, all of it: reads of the named kinds, and no key
    // outside in one.
    server.send(&["ECHO", "done"]).unwrap();
    let mut seen = 0;
    for line in sent {
        let command = line.split('"').nth(1).unwrap_or_default().to_uppercase();
        match command.as_str() {
            "ECHO" => break,
            // The test's own.
            "DEL" => continue,
            _ => {}
        }
        assert!(PROGRAM_READS.contains(&command.as_str()), "{line}");
        assert!(
            !line.contains(MARKER) && !line.contains("secret:"),
            "{line}"
        );
        seen += 1;
    }
    assert!(seen > 20, "{seen}");

    let calls = app.logged();
    assert!(calls.iter().any(|call| call.tool == "inspect_key"));
    for call in &calls {
        assert!(!format!("{call:?}").contains(MARKER), "{call:?}");
        let sql = call.connection.as_deref() == Some("Bookshop · dev");
        assert!(sql || call.tracking.is_empty(), "{call:?}");
    }
    app.assert_logs_keep_nothing();
}

/// One investigation of a database and its cache: its label has the SQL
/// alone, and the reads of keys between are in the log with neither a
/// label, a reference nor a key.
#[test]
fn an_investigation_holds_its_sql_and_none_of_the_keys_read_between() {
    let Some(server) = server(&[&[b"SET", b"session:PRIVATE-7f3a", b"PRIVATE-7f3a"]]) else {
        return;
    };
    let app = App::start(&server, 0, grant("values", json!(["session:"])));
    let tracked = |words: &[&str]| {
        let told = app.json(&[words, &["--investigation", "cache-check", "--reference"]].concat());
        assert_eq!(told["call"]["investigation"], "cache-check", "{told}");
        told["call"]["reference"].as_str().unwrap().to_owned()
    };

    let first = tracked(&["tables", "Bookshop · dev"]);
    let page = app.json(&["keys", CACHE]);
    assert_eq!(page["keys"][0]["key"], "session:PRIVATE-7f3a");
    let read = app.json(&["inspect", CACHE, "session:PRIVATE-7f3a"]);
    assert_eq!(read["preview"]["string"]["value"], MARKER);
    assert!(page.get("call").is_none() && read.get("call").is_none());
    let last = tracked(&["query", "Bookshop · dev", "SELECT count(*) FROM books"]);
    assert_ne!(first, last);

    let calls = app.logged();
    let kept: Vec<_> = calls
        .iter()
        .map(|call| {
            (
                call.tool.as_str(),
                call.connection.as_deref(),
                call.tracking.investigation.as_deref(),
                call.tracking.reference.as_deref(),
            )
        })
        .collect();
    let (shop, label) = (Some("Bookshop · dev"), Some("cache-check"));
    assert_eq!(
        kept,
        [
            ("list_tables", shop, label, Some(first.as_str())),
            ("list_keys", Some(CACHE), None, None),
            ("inspect_key", Some(CACHE), None, None),
            ("run_query", shop, label, Some(last.as_str())),
        ]
    );
    app.assert_logs_keep_nothing();
}

#[test]
fn every_key_comes_through_pages_some_of_them_empty() {
    let mut commands: Vec<Vec<Vec<u8>>> = Vec::new();
    let mut values = vec![b"MSET".to_vec()];
    for at in 0..6000 {
        values.extend([format!("other:{at}").into_bytes(), b"x".to_vec()]);
    }
    commands.push(values);
    let mut values = vec![b"MSET".to_vec()];
    for at in 0..40 {
        values.extend([format!("session:{at}").into_bytes(), b"x".to_vec()]);
    }
    commands.push(values);
    // Longer than a reply may be: one that is counted, and one of another's.
    for start in ["session:", "other:PRIVATE-7f3a"] {
        let name = [start.as_bytes(), &[b'k'; 2 * 1024 * 1024]].concat();
        commands.push(args(&[b"SET", &name, b"x"]));
    }
    let Some(server) = server(&[]) else {
        return;
    };
    for reply in server.send_all(None, &commands).unwrap() {
        reply.unwrap();
    }
    let mut allowed = grant("names", json!(["session:"]));
    allowed["limits"]["steps"] = json!(1);
    let mut app = App::start(&server, 0, allowed);
    let mut names = Vec::new();
    let mut empty = 0;
    let mut too_long = 0;
    let mut token: Option<String> = None;
    let mut turns = 0;
    loop {
        // By turns, a command and a line continue the same listing.
        let page = match (&token, turns % 2) {
            (None, _) => app.json(&["keys", CACHE, "--limit", "3"]),
            (Some(token), 0) => app.json(&["keys", CACHE, "--limit", "3", "--continue", token]),
            (Some(token), _) => {
                let line = json!({
                    "op": "keys", "connection": CACHE, "limit": 3, "continuation": token,
                });
                app.wire_json(&line)["page"].take()
            }
        };
        let keys = page["keys"].as_array().unwrap();
        assert!(keys.len() <= 3);
        if keys.is_empty() && page["complete"] == false {
            assert_eq!(page["stopped"], "work");
            empty += 1;
        }
        too_long += page["long_names"].as_u64().unwrap();
        names.extend(
            keys.iter()
                .map(|key| key["key"].as_str().unwrap().to_owned()),
        );
        if page["complete"] == true {
            break;
        }
        let next = page["continuation"].as_str().unwrap().to_owned();
        if let Some(used) = &token {
            assert_eq!(
                app.refused(&["keys", CACHE, "--continue", used]).1,
                "unknown_continuation"
            );
        }
        token = Some(next);
        turns += 1;
        assert!(turns < 200);
    }
    names.sort();
    let before = names.len();
    names.dedup();
    assert_eq!((before, names.len(), too_long), (40, 40, 1));
    assert!(empty > 0, "no page was empty in {turns}");

    // The other formats give the keys, and how to go on beside them.
    for (format, header) in [("csv", "key,encoding"), ("jsonl", ""), ("table", "")] {
        let output = app.run(&["keys", CACHE, "--limit", "1", "--format", format]);
        assert!(output.status.success());
        let said = String::from_utf8(output.stdout).unwrap();
        assert!(
            said.starts_with(header) && !said.contains("scan_"),
            "{said}"
        );
        let notes = String::from_utf8(output.stderr).unwrap();
        assert!(notes.contains("--continue scan_"), "{notes}");
    }

    // A grant that changed ends the listing, though it changed back.
    let first = loop {
        let page = app.json(&["keys", CACHE, "--limit", "1"]);
        if let Some(token) = page["continuation"].as_str() {
            break token.to_owned();
        }
    };
    app.grant(None);
    app.grant(Some(grant("names", json!(["session:"]))));
    let deadline = Instant::now() + WAIT;
    while app.json(&["capabilities", CACHE])["limits"]["steps"] != 100 {
        assert!(Instant::now() < deadline);
    }
    assert_eq!(
        app.refused(&["keys", CACHE, "--continue", &first]),
        (4, "unknown_continuation".to_owned())
    );
    // And taken away, the connection is not there.
    app.grant(None);
    let deadline = Instant::now() + WAIT;
    while app.refused(&["keys", CACHE, "--continue", "x"]).1 != "unknown_connection" {
        assert!(Instant::now() < deadline);
    }
    assert_eq!(
        app.refused(&["ttl", CACHE, "session:1"]),
        (4, "unknown_connection".to_owned())
    );
}

/// The relay the next test stands on, wherever a request is cut in two.
#[test]
fn a_relay_holds_a_whole_request_back_and_leaves_no_thread() {
    /// Gives a byte a read.
    struct Dribble<'a>(&'a [u8]);

    impl Read for Dribble<'_> {
        fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
            let most = into.len().min(1);
            Read::read(&mut self.0, &mut into[..most])
        }
    }

    let ping = encode(&[b"PING"]);
    let held_back = encode(&[b"TYPE", b"session:1"]);
    // The name of the command as a value, in the very bytes of a request.
    let value = encode(&[b"ECHO", b"\r\nTYPE\r\n"]);

    // Every read a byte.
    let all = [&value[..], &held_back, &ping, &held_back].concat();
    let (tell, told) = sync_channel(1);
    let held: Held = Arc::new(Mutex::new(Some(("TYPE", tell))));
    let mut passed = Vec::new();
    let ended = pass_requests(&mut BufReader::new(Dribble(&all)), &mut passed, &held);
    assert!(ended.is_err(), "it ends with what it reads");
    told.try_recv().unwrap();
    // One is held, and the next one is not.
    assert_eq!(passed, [&value[..], &ping, &held_back].concat());

    // Over sockets, cut at every byte. The first part comes in one write
    // with a request that goes through, so the relay has begun to read it.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let relay = Relay::to(listener.local_addr().unwrap().port());
    let mut app = TcpStream::connect(("127.0.0.1", relay.port)).unwrap();
    let (server, _) = listener.accept().unwrap();
    for end in [&app, &server] {
        end.set_read_timeout(Some(WAIT)).unwrap();
    }
    let mut server = BufReader::new(server);
    for at in 1..held_back.len() {
        let told = relay.hold("TYPE");
        app.write_all(&[&ping, &held_back[..at]].concat()).unwrap();
        assert_eq!(request(&mut server).unwrap(), [b"PING"], "{at}");
        assert!(told.try_recv().is_err(), "not all of it came: {at}");
        app.write_all(&held_back[at..]).unwrap();
        told.recv_timeout(WAIT).unwrap();
    }
    // Nobody waits for it any more: it goes through, and so do answers.
    drop(relay.hold("TYPE"));
    app.write_all(&held_back).unwrap();
    assert_eq!(request(&mut server).unwrap()[0], b"TYPE");
    server.get_mut().write_all(b"+none\r\n").unwrap();
    let mut answer = [0; 7];
    app.read_exact(&mut answer).unwrap();
    assert_eq!(&answer, b"+none\r\n");

    // Dropped with a connection still open: that is closed, and every
    // thread that held on to this is gone.
    let held = relay.held.clone();
    drop(relay);
    assert_eq!(app.read(&mut answer).unwrap(), 0);
    assert_eq!(Arc::strong_count(&held), 1);
}

#[test]
fn a_call_under_way_ends_with_its_grant_its_time_or_its_caller() {
    let Some(server) = server(&[&[b"SET", b"session:1", b"PRIVATE-7f3a"]]) else {
        return;
    };
    let allowed = grant("values", json!(["session:"]));
    let relay = Relay::to(server.port);
    let mut app = App::start_on(relay.port, 0, allowed);
    let inspect = ["inspect", CACHE, "session:1", "--format", "json"];
    assert!(app.run(&inspect).status.success());

    // The grant narrowed while the call waits for an answer, which never
    // comes: only the grant ends it so.
    let under_way = relay.hold("TYPE");
    let call = app
        .command(&inspect)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    under_way.recv_timeout(WAIT).unwrap();
    app.grant(Some(grant("names", json!(["session:"]))));
    let output = call.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(9), "{output:?}");
    assert!(output.stdout.is_empty());
    assert!(!String::from_utf8_lossy(&output.stderr).contains(MARKER));

    // Its own time.
    let unanswered = relay.hold("PTTL");
    assert_eq!(
        app.refused(&["ttl", CACHE, "session:1", "--timeout", "0.2"]),
        (7, "timeout".to_owned())
    );
    drop(unanswered);
    // The next call is answered, by names alone now.
    let shown = app.json(&["inspect", CACHE, "session:1"]);
    assert_eq!(shown["preview_omitted"], "not_allowed");

    // Its caller is gone: the call is recorded as cancelled.
    #[cfg(unix)]
    {
        let under_way = relay.hold("TYPE");
        let mut call = app
            .command(&inspect)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        under_way.recv_timeout(WAIT).unwrap();
        call.kill().unwrap();
        call.wait().unwrap();
        let deadline = Instant::now() + WAIT;
        while !app.logged().iter().any(|call| call.result == "cancelled") {
            assert!(Instant::now() < deadline, "{:?}", app.logged());
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(
            app.json(&["inspect", CACHE, "session:1"])["state"],
            "persistent"
        );
    }
    app.backend.send(Ask::Agents(AgentsCommand::Stop));
    app.wait(|event| matches!(event, AgentsEvent::Stopped));
    assert_eq!(app.refused(&["keys", CACHE]), (3, "not_running".to_owned()));
}

/// Redis itself holds the user to less than the grant: said as that, in
/// fixed words.
#[test]
fn what_redis_denies_is_said_without_its_words() {
    let Some(server) = server(&[&[b"SET", b"session:PRIVATE-7f3a", b"x"]]) else {
        return;
    };
    server
        .send(&["ACL", "SETUSER", "reader", "resetkeys", "~cart:*"])
        .unwrap();
    let app = App::start(&server, 0, grant("values", json!(["session:"])));
    for command in ["ttl", "inspect"] {
        assert_eq!(
            app.refused(&[command, CACHE, "session:PRIVATE-7f3a"]),
            (6, "denied_by_server".to_owned())
        );
    }
    let told = app.wire(5, &key("key_ttl", "session:PRIVATE-7f3a"));
    assert!(told.contains("denied_by_server") && !told.contains("NOPERM"));
    assert!(!told.contains(MARKER), "{told}");
    app.json(&["keys", CACHE, "--pattern", "session:no*"]);
    app.assert_logs_keep_nothing();
}
