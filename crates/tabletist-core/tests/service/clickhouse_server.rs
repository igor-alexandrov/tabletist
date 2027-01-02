//! The command line on a ClickHouse server, where one is given: the
//! program's own commands, answered by a background service and by a window
//! that serves them itself.
//!
//! `TABLETIST_TEST_CLICKHOUSE_URL` and `TABLETIST_TEST_CLICKHOUSE_HTTPS_URL`
//! name the compose file's server, and no other is ever written to. With
//! `TABLETIST_TEST_CLICKHOUSE_STRICT=1`, as in CI, a test that is not given
//! it fails.

use std::process::Child;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use serde_json::{Value as Json, json};
use tabletist_core::approvals::store;
use tabletist_core::backend::{AgentsCommand, AgentsEvent, Backend, Command, Event, Waker};
use tabletist_core::connections::{AgentAccess, Agents, PasswordMode, SavedConnection};
use tabletist_core::managed::Managed;
use tabletist_core::programs::{Approvals, Files, Inputs};
use tabletist_core::secrets::Keyring;
use tabletist_db::clickhouse::{Endpoint, Login, Session};
use tabletist_db::{
    Access, ConnectSpec, Connection, Dialect, Driver, HostKeys, ScriptMode, Secrets,
    StatementOutcome, TlsMode, Value,
};

use crate::place::{Place, SHOP, Said, WAIT};
use fixture::{Fixture, fixture_port};

/// The compose server's own.
const DATABASE: &str = "tabletist";

/// The same proof the database crate's tests ask for before they change a
/// server: this machine's, the compose file's own by its certificate, its
/// `serverUUID()` and its settings, and with no database of anyone's.
#[path = "../../../tabletist-db/tests/clickhouse/fixture.rs"]
mod fixture;

/// The authority that signed the compose server's certificate, which the
/// proof checks it by.
fn ca_file() -> std::path::PathBuf {
    let file = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../compose/clickhouse/ca.pem"
    );
    file.into()
}

/// A table and a view of the test's own on the compose server, which go
/// with it. There is none without the proof, which it holds: nothing here
/// writes to a server that did not give it.
struct Server {
    fixture: Fixture,
    runtime: tokio::runtime::Runtime,
    port: u16,
    table: String,
}

impl Server {
    fn given() -> Option<Self> {
        static MADE: AtomicU32 = AtomicU32::new(0);
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let Some(fixture) = runtime.block_on(Fixture::proven()) else {
            eprintln!("skipped: making a table needs the compose file's own server");
            return None;
        };
        let made = MADE.fetch_add(1, Ordering::Relaxed);
        let server = Self {
            fixture,
            runtime,
            port: fixture_port().unwrap(),
            table: format!("service_p525_{}_{made}", std::process::id()),
        };
        let table = &server.table;
        for sql in [
            format!(
                "CREATE TABLE {DATABASE}.{table} (id UInt32, title String, note Nullable(String)) \
                 ENGINE = MergeTree ORDER BY id"
            ),
            format!(
                "INSERT INTO {DATABASE}.{table} SELECT number + 1, \
                 ['Dune', 'Emma', 'Momo'][number % 3 + 1], \
                 if(number % 2 = 0, 'lent', NULL) FROM numbers(300)"
            ),
            format!("CREATE VIEW {DATABASE}.{table}_view AS SELECT title FROM {DATABASE}.{table}"),
        ] {
            let done = server.runtime.block_on(server.fixture.administer(&sql));
            assert_eq!(done, Ok(()), "{sql}");
        }
        Some(server)
    }

    /// The one value `sql` reads, over a session of its own, which only
    /// reads.
    fn reads(&self, sql: &str) -> String {
        let (spec, secrets) = self.opens();
        self.runtime.block_on(async {
            let keys = HostKeys::default();
            let session = Connection::connect_with(&spec, &secrets, &keys, Access::ReadOnly)
                .await
                .unwrap();
            let statements = tabletist_db::sql::statements(Dialect::ClickHouse, sql);
            let stop = tabletist_db::StopFlag::new();
            let ran = session.run_script(&statements, 1, ScriptMode::ReadOnly, &stop);
            let result = ran.await.unwrap().results.remove(0);
            let _ = session.close().await;
            match result.outcome {
                StatementOutcome::Rows { rows, .. } => match &rows[0][0] {
                    Value::Int(count) => count.to_string(),
                    Value::Text(count) => count.to_string(),
                    other => panic!("{other:?}"),
                },
                other => panic!("{other:?}"),
            }
        })
    }

    /// How the compose server is opened, by its public login.
    fn opens(&self) -> (ConnectSpec, Secrets) {
        let spec = ConnectSpec {
            driver: Driver::ClickHouse,
            host: "127.0.0.1".into(),
            port: self.port,
            user: "tabletist".into(),
            database: DATABASE.into(),
            tls: TlsMode::Disable,
            ..ConnectSpec::default()
        };
        let secrets = Secrets {
            password: Some("tabletist".into()),
            ..Secrets::default()
        };
        (spec, secrets)
    }

    /// How many statements that hold `mark` run on the server.
    fn running(&self, mark: &str) -> String {
        self.reads(&format!(
            "SELECT count() FROM system.processes WHERE query LIKE '%{mark}%' \
             AND query NOT LIKE '%system.processes%'"
        ))
    }

    fn until_running(&self, mark: &str, count: &str) {
        let deadline = Instant::now() + WAIT;
        while self.running(mark) != count {
            assert!(Instant::now() < deadline, "never {count} of {mark}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// The Bookshop's place, its first connection this server's.
    fn connections(&self, place: &Place) -> Vec<SavedConnection> {
        let mut connections = place.connections();
        let (spec, secrets) = self.opens();
        connections[0] = SavedConnection {
            password: PasswordMode::Command,
            password_command: vec![
                "printf".into(),
                "%s".into(),
                secrets.password.unwrap_or_default(),
            ],
            spec,
            agents: Agents {
                access: AgentAccess::Read,
                timeout_secs: tabletist_core::connections::MAX_AGENT_TIMEOUT_SECS,
                ..Agents::default()
            },
            ..connections[0].clone()
        };
        connections
    }

    fn place(&self) -> Place {
        let place = Place::unapproved();
        let connections = self.connections(&place);
        place.save(&connections);
        place.approve_all(&connections);
        place
    }

    /// A statement that goes on until it is stopped, told from any other
    /// by `mark`.
    fn long(mark: &str) -> String {
        format!("SELECT sum(cityHash64(number, '{mark}')) FROM numbers(1000000000000)")
    }
}

/// Said where it does not go, and no more: a test that failed is dropping
/// this, and a panic in that ends every other test with it.
impl Drop for Server {
    fn drop(&mut self) {
        for (kind, name) in [
            ("VIEW", format!("{}_view", self.table)),
            ("TABLE", self.table.clone()),
        ] {
            let sql = format!("DROP {kind} IF EXISTS {DATABASE}.{name} SYNC");
            if let Err(why) = self.runtime.block_on(self.fixture.administer(&sql)) {
                eprintln!("{name} is left on the server: {why}");
            }
        }
    }
}

fn given(place: &Place, sql: &str, params: &str) -> Said {
    place.run(&["query", SHOP, sql, "--params", params, "--format", "json"])
}

fn rows(said: &Said) -> Json {
    said.json()["rows"].clone()
}

#[track_caller]
fn refused(said: &Said, code: i32, refusal: &str) {
    assert_eq!((said.code, &*said.refusal()), (code, refusal), "{said:?}");
}

/// What the command line does on `server`, whoever serves it at `place`.
fn is_read(server: &Server, place: &Place) {
    let table = &server.table;
    let database = DATABASE;

    // What is there.
    let listed = place.run(&["connections", "--format", "json"]).json();
    let row = listed["connections"].as_array().unwrap();
    let row = row.iter().find(|row| row["name"] == SHOP).unwrap();
    assert_eq!(row["engine"], "ClickHouse");
    let told = place
        .run(&["capabilities", SHOP, "--format", "json"])
        .json();
    assert!(told.to_string().contains("{p1:"), "{told}");
    let schemas = place.run(&["schemas", SHOP, "--format", "json"]).json();
    let schemas = schemas["schemas"].as_array().unwrap();
    assert!(schemas.contains(&json!(database)), "{schemas:?}");
    let words = ["tables", SHOP, "--schema", database, "--format", "json"];
    let tables = place.run(&words).json();
    let tables = tables["tables"].as_array().unwrap();
    for (name, kind) in [(table.clone(), "table"), (format!("{table}_view"), "view")] {
        let found = tables.iter().find(|found| found["name"] == *name);
        assert_eq!(found.unwrap()["kind"], kind, "{name}");
    }
    let described = place
        .run(&["describe", SHOP, table, "--format", "json"])
        .json();
    let columns = described["columns"].as_array().unwrap();
    let names: Vec<_> = columns.iter().map(|column| &column["name"]).collect();
    assert_eq!(names, ["id", "title", "note"]);
    let found = place.run(&["search", SHOP, table, "--format", "json"]);
    assert!(found.json().to_string().contains(table.as_str()));

    // A value is bound as its type, as often as it is written, and is
    // never text of the statement.
    let sql = format!(
        "SELECT id, title, {{p1:UInt32}} AS again, {{p3:Nullable(String)}} AS nothing \
         FROM {table} WHERE id = {{p1:UInt32}} AND title = {{p2:String}}"
    );
    let said = given(place, &sql, "[2, \"Emma\", null]");
    assert_eq!(rows(&said), json!([[2, "Emma", 2, null]]));
    let said = given(place, &sql, "[2, \"x' OR 1 = 1 --\", null]");
    assert_eq!(rows(&said), json!([]));
    for (sql, params) in [
        (&*sql, "[2, \"Emma\"]"),
        (&*sql, "[2, \"Emma\", null, 4]"),
        ("SELECT {p2:UInt8}", "[1]"),
        ("SELECT {p1:UInt8}, {p1:String}", "[1]"),
        ("SELECT {p1:UInt8}", "[256]"),
        ("SELECT {p1:UInt8}", "[null]"),
        ("SELECT {p1:UInt8}", "[\"Emma\"]"),
        ("SELECT {p1:UInt8}", "[\"1\"]"),
        ("SELECT {p1:UInt64}", "[18446744073709551615]"),
        ("SELECT {p1:UInt64}", "[\"18446744073709551616\"]"),
        ("SELECT {p1:UInt128}", "[99999999999999999999]"),
        ("SELECT {p1:Decimal(4, 2)}", "[12.34]"),
        ("SELECT {p1:Decimal(4, 2)}", "[\"12.345\"]"),
        ("SELECT {p1:Date}", "[\"2026-02-29\"]"),
        ("SELECT {p1:DateTime}", "[\"2026-01-31 10:00:00Z\"]"),
        ("SELECT ?", "[1]"),
        ("SELECT $1", "[1]"),
    ] {
        let said = given(place, sql, params);
        assert_eq!(said.code, 2, "{sql} {params}: {said:?}");
        assert!(!said.stderr.contains("Emma"), "{said:?}");
    }

    // What JSON has no exact form of is its digits in a string.
    let sql = "SELECT toString({p1:UInt64}), toString({p2:Decimal(4, 2)}), \
               toString({p3:Date}), toString({p4:DateTime('UTC')}), \
               toString({p5:DateTime64(9, 'UTC')}), {p6:Nullable (Int128)}";
    let written = json!([
        "18446744073709551615",
        "12.34",
        "2026-01-31",
        "2026-01-31 10:00:00",
        "2026-01-31 10:00:00.123456789",
        null
    ]);
    let said = given(place, sql, &written.to_string());
    assert_eq!(rows(&said), json!([written]), "{said:?}");
    let sql =
        format!("SELECT id FROM {table} WHERE id IN ({{p1:UInt32}}, {{p2:UInt32}}) ORDER BY id");
    assert_eq!(rows(&given(place, &sql, "[2, 4]")), json!([[2], [4]]));

    // The server silently moves a time in the spring gap back an hour.
    let clock = "SELECT toString({p1:DateTime('Europe/London')}), {p2:Float64}";
    let gap = given(place, clock, r#"["2023-03-26 01:30:00",0.5]"#);
    refused(&gap, 2, "invalid_params");
    assert!(!gap.stderr.contains("2023-03-26"));
    let day_before = given(place, clock, r#"["2023-03-25 01:30:00",0.5]"#);
    assert_eq!(rows(&day_before), json!([["2023-03-25 01:30:00", 0.5]]));

    // One analytical read, and its plan.
    let sql = format!(
        "WITH few AS (SELECT title, count() AS c FROM {table} WHERE id <= {{p1:UInt32}} \
         GROUP BY title) SELECT t.title, t.c FROM few AS t \
         INNER JOIN (SELECT DISTINCT title FROM {table}) AS u ON t.title = u.title \
         ORDER BY t.title"
    );
    assert_eq!(
        rows(&given(place, &sql, "[7]")),
        json!([["Dune", 3], ["Emma", 2], ["Momo", 2]])
    );
    let plan = given(place, &format!("EXPLAIN {sql}"), "[7]");
    assert!(!rows(&plan).as_array().unwrap().is_empty());

    // No digit is lost, and two columns of one name are both told.
    let said = place.query(
        SHOP,
        "SELECT toUInt64(18446744073709551615) AS a, toDecimal64(1.50, 2) AS b",
    );
    assert!(said.stdout.contains("18446744073709551615"), "{said:?}");
    assert!(said.stdout.contains("1.50"), "{said:?}");
    let twice = place.query(SHOP, &format!("SELECT id, id FROM {table} LIMIT 1"));
    assert_eq!(twice.json()["columns"].as_array().unwrap().len(), 2);

    // Rows and bytes past the limits are cut, and it is said.
    let all = format!("SELECT id FROM {table} ORDER BY id");
    let words = ["query", SHOP, &all, "--limit", "2", "--format", "json"];
    let cut = place.run(&words).json();
    assert_eq!(cut["truncated"], true);
    assert_eq!(cut["rows"], json!([[1], [2]]));
    let wide = "SELECT repeat('x', 1500) AS x FROM numbers(400)";
    let cut = place.query(SHOP, wide).json();
    assert_eq!(cut["truncated"], true);
    let held = cut["rows"].as_array().unwrap().len();
    assert!((100..200).contains(&held), "{held}");

    // What does not only read a table is refused, and did nothing.
    for sql in [
        format!("DROP TABLE {table}"),
        format!("INSERT INTO {table} VALUES (900, 'x', NULL)"),
        format!("SELECT 1; SELECT * FROM {table}"),
        format!("SELECT * FROM {table} SETTINGS readonly = 0"),
        "SELECT * FROM (SELECT 1 SETTINGS max_threads = 1)".into(),
        format!("SELECT * FROM {table} FORMAT CSV"),
        format!("SELECT * FROM {table}_view"),
        "SELECT * FROM system.users".into(),
        "SELECT * FROM url('http://127.0.0.1:1/', CSV, 'a String')".into(),
        "SELECT * FROM remote('127.0.0.1', system.one)".into(),
        "SET max_threads = 1".into(),
    ] {
        let said = place.query(SHOP, &sql);
        assert!(matches!(said.code, 2 | 5), "{sql}: {said:?}");
        assert_eq!(said.stdout, "", "{sql}");
    }
    assert_eq!(server.reads(&format!("SELECT count() FROM {table}")), "300");
    assert_ne!(place.proposes("Emma, 1816").code, 0);

    // A table that is not there is told as one. The server's own error is
    // no more than a code, and the next read goes on.
    let said = place.query(SHOP, "SELECT nothing FROM nowhere_at_all");
    refused(&said, 6, "query_failed");
    assert!(said.stderr.contains("has no table"), "{said:?}");
    let said = place.query(
        SHOP,
        &format!("SELECT throwIf(id = 1, 'PRIVATE') FROM {table}"),
    );
    assert_ne!(said.code, 0);
    assert!(!said.stderr.contains("PRIVATE"), "{said:?}");

    // Past its time, and stopped by the person: its statement ends on the
    // server, once, and the next read goes on.
    let mark = format!("{table}_late");
    let long = Server::long(&mark);
    let words = ["query", SHOP, &long, "--timeout", "1", "--format", "json"];
    let late = place.run(&words);
    assert_eq!(late.stdout, "");
    assert_eq!(late.refusal(), "timeout", "{late:?}");
    server.until_running(&mark, "0");
    let mark = format!("{table}_stopped");
    let reading = begun(server, place, &mark);
    let id = reading.id().to_string();
    std::process::Command::new("kill")
        .args(["-INT", &id])
        .status()
        .unwrap();
    assert_eq!(place.finished(reading).code, 130);
    server.until_running(&mark, "0");
    assert_eq!(place.query(SHOP, "SELECT 1").code, 0);
    assert_eq!(server.running(&mark), "0");
}

/// A long read that has reached the server.
fn begun(server: &Server, place: &Place, mark: &str) -> Child {
    let reading = place
        .command(&["query", SHOP, &Server::long(mark), "--format", "json"])
        .spawn()
        .unwrap();
    server.until_running(mark, "1");
    reading
}

#[test]
fn the_command_line_reads_clickhouse_through_the_service() {
    let Some(server) = Server::given() else {
        return;
    };
    let place = server.place();
    place.start().json();
    is_read(&server, &place);

    // Taken away while it runs, the read ends here and on the server, and
    // the file alone does not bring it back.
    let mark = format!("{}_revoked", server.table);
    let reading = begun(&server, &place, &mark);
    let mut off = server.connections(&place);
    off[0].agents.access = AgentAccess::Off;
    place.save(&off);
    let said = place.finished(reading);
    assert_ne!(said.code, 0);
    assert_eq!(said.stdout, "");
    server.until_running(&mark, "0");
    refused(&place.query(SHOP, "SELECT 1"), 4, "unknown_connection");
    place.save(&server.connections(&place));
    refused(&place.query(SHOP, "SELECT 1"), 4, "unknown_connection");
    assert_eq!(place.prompts(), 0);
}

/// Nobody approved it: it is listed nowhere, and the server is not asked.
#[test]
fn a_clickhouse_connection_nobody_approved_is_not_read_through_the_service() {
    let Some(server) = Server::given() else {
        return;
    };
    let place = Place::unapproved();
    let connections = server.connections(&place);
    place.save(&connections);
    place.approve_all(&connections[1..]);
    place.start().json();
    refused(&place.query(SHOP, "SELECT 1"), 4, "unknown_connection");
    place.approve_all(&connections);
    assert_eq!(place.query(SHOP, "SELECT 1").code, 0);
}

/// The administrator's rules take away from what the person approved, at
/// once, and never add to it.
#[test]
fn the_administrators_rules_hold_on_clickhouse_through_the_service() {
    let Some(server) = Server::given() else {
        return;
    };
    let place = server.place();
    place.start().json();
    let table = &server.table;
    let all = format!("SELECT id FROM {table} ORDER BY id");
    let count = |said: &Said| rows(said).as_array().unwrap().len();
    assert_eq!(count(&place.query(SHOP, &all)), 300);
    let rule = |holds: &str| {
        place.write(
            place.dirs.managed.as_ref().unwrap(),
            &format!(
                "version = 1\n\n[[rules]]\nname = \"Events\"\n\
                 match = {{ driver = \"clickhouse\" }}\n{holds}\n"
            ),
        );
    };
    rule("rows_max = 2\ntimeout_max_secs = 1");
    let cut = place.query(SHOP, &all);
    assert_eq!((count(&cut), &cut.json()["truncated"]), (2, &json!(true)));
    // What is asked for is never more than that.
    let words = ["query", SHOP, &all, "--limit", "50", "--format", "json"];
    assert_eq!(count(&place.run(&words)), 2);
    let mark = format!("{table}_ceiling");
    let begun = Instant::now();
    let late = place.query(SHOP, &Server::long(&mark));
    assert_eq!(late.refusal(), "timeout", "{late:?}");
    assert!(begun.elapsed() < Duration::from_secs(10));
    server.until_running(&mark, "0");
    // More than the person allowed raises nothing.
    rule("rows_max = 1000");
    assert_eq!(count(&place.query(SHOP, &all)), 300);
}

/// What a window tells its backend of `connections`, as `App::programs`
/// does: the files against the record.
fn policy(place: &Place, connections: &[SavedConnection]) -> Command {
    let loaded = place.as_desktop(|anchor, file| store::load(anchor, file));
    let files = Files {
        enabled: true,
        keep_values: false,
        connections,
        managed: &Managed::None,
        home: None,
        descriptions: None,
    };
    let standing = files.standing(loaded.record.as_ref());
    let programs = Inputs::new(files, Approvals::verified(&loaded), &standing).programs();
    Command::Agents(AgentsCommand::Policy {
        connections: programs.readable,
        offered: programs.offered,
        host_keys: tabletist_db::HostKeys::default(),
        notes: programs.notes,
        redis: programs.redis,
    })
}

#[test]
fn the_command_line_reads_clickhouse_through_a_window() {
    let Some(server) = Server::given() else {
        return;
    };
    let place = server.place();
    let mut window = Backend::start_with(
        Waker::default(),
        Keyring::start(crate::store::FileStore::new(place.root())),
    );
    window.send(policy(&place, &server.connections(&place)));
    window.send(Command::Agents(AgentsCommand::Start {
        log: place.dirs.agents_log_file(),
        log_days: 30,
        endpoint: Some(place.endpoint()),
    }));
    let deadline = Instant::now() + WAIT;
    'serving: loop {
        for event in window.poll() {
            match event {
                Event::Agents(AgentsEvent::Started { .. }) => break 'serving,
                Event::Agents(AgentsEvent::Failed(why)) => panic!("{why}"),
                _ => {}
            }
        }
        assert!(Instant::now() < deadline, "the window did not serve");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(place.status()["state"], "embedded");
    is_read(&server, &place);

    // Taken away in the window while it runs.
    let mark = format!("{}_revoked", server.table);
    let reading = begun(&server, &place, &mark);
    let mut off = server.connections(&place);
    off[0].agents.access = AgentAccess::Off;
    window.send(policy(&place, &off));
    let said = place.finished(reading);
    assert_ne!(said.code, 0);
    assert_eq!(said.stdout, "");
    server.until_running(&mark, "0");
    refused(&place.query(SHOP, "SELECT 1"), 4, "unknown_connection");
}
