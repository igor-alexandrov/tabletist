//! Proposals through a service on PostgreSQL, MySQL and MariaDB, where a
//! server is given: submitted with no window, answered in one, and written
//! once by the service's own session.
//!
//! `TABLETIST_TEST_PG_URL` and `TABLETIST_TEST_MYSQL_URL` name the servers.
//! On MySQL and MariaDB a proposal needs an account that sees the table
//! whole; with `TABLETIST_TEST_PROPOSALS_STRICT` one that does not fails.
//! There a database whose name is no plain word (`tabletist-test`) takes no
//! proposals at all: with one, that refusal is what is tested.

use serde_json::{Value as Json, json};
use tabletist_core::connections::{PasswordMode, SavedConnection};
use tabletist_core::proposals::{AllowedTable, Operation, Proposals};
use tabletist_db::{Access, ConnectSpec, Connection, HostKeys, ScriptMode, Secrets, Value};

use crate::desktops::{Desktop, opened};
use crate::place::{Place, Said};
use crate::proposals::ends;

struct Server {
    spec: ConnectSpec,
    secrets: Secrets,
    postgres: bool,
    /// As they are named: quoted only where a statement has them.
    schema: String,
    table: String,
}

impl Server {
    fn of(variable: &str) -> Option<Self> {
        let url = std::env::var(variable).ok()?;
        if url.trim().is_empty() {
            return None;
        }
        let (mut spec, secrets) = ConnectSpec::from_url(&url).unwrap();
        spec.tls = tabletist_db::TlsMode::Disable;
        let postgres = variable.contains("PG");
        let schema = match postgres {
            true => "public".to_owned(),
            false => spec.database.clone(),
        };
        // Its own, of this run: another may use the same server.
        let table = format!("service_p42_{}", std::process::id());
        Some(Self {
            spec,
            secrets,
            postgres,
            schema,
            table,
        })
    }

    fn dialect(&self) -> tabletist_db::Dialect {
        match self.postgres {
            true => tabletist_db::Dialect::Postgres,
            false => tabletist_db::Dialect::MySql,
        }
    }

    /// The table as a statement names it.
    fn quoted(&self) -> String {
        let quote = |name: &str| self.dialect().quote_ident(name);
        format!("{}.{}", quote(&self.schema), quote(&self.table))
    }

    /// Whether Tabletist takes proposals on the table: on MySQL and MariaDB
    /// only where letters, digits and `_` name it (`proposal/mysql.rs`).
    fn takes_proposals(&self) -> bool {
        let plain = |name: &str| {
            let word = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_';
            !name.is_empty() && name.bytes().all(word)
        };
        self.postgres || (plain(&self.schema) && plain(&self.table))
    }

    fn run(&self, script: &str) -> Vec<Vec<Value>> {
        self.tries(script).unwrap_or_else(|why| panic!("{why}"))
    }

    /// The rows of the last statement that has any, or why it did not run.
    fn tries(&self, script: &str) -> Result<Vec<Vec<Value>>, String> {
        let statements = tabletist_db::sql::statements(self.dialect(), script);
        let runtime = tokio::runtime::Runtime::new().map_err(|error| error.to_string())?;
        runtime.block_on(async {
            let keys = HostKeys::default();
            let person =
                Connection::connect_with(&self.spec, &self.secrets, &keys, Access::Writable)
                    .await
                    .map_err(|error| error.to_string())?;
            let stop = tabletist_db::StopFlag::new();
            let outcome = person
                .run_script(&statements, 100, ScriptMode::Write, &stop)
                .await
                .map_err(|error| error.to_string())?;
            let _ = person.close().await;
            let mut rows = Vec::new();
            for result in outcome.results {
                match result.outcome {
                    tabletist_db::StatementOutcome::Rows { rows: read, .. } => rows = read,
                    tabletist_db::StatementOutcome::Error { error, .. } => {
                        return Err(error.to_string());
                    }
                    _ => {}
                }
            }
            Ok(rows)
        })
    }

    fn title(&self, id: i64) -> String {
        let read = format!("SELECT title FROM {} WHERE id = {id}", self.quoted());
        match self.run(&read).remove(0).remove(0) {
            Value::Text(title) => title.into_string(),
            other => panic!("{other:?}"),
        }
    }

    /// Every row's title, in order.
    fn titles(&self) -> Vec<String> {
        let read = format!("SELECT title FROM {} ORDER BY id", self.quoted());
        let rows = self.run(&read);
        rows.into_iter()
            .map(|mut row| match row.remove(0) {
                Value::Text(title) => title.into_string(),
                other => panic!("{other:?}"),
            })
            .collect()
    }

    /// The Bookshop's place, its first connection this server's.
    fn place(&self) -> Place {
        let place = Place::unapproved();
        let mut connections = place.connections();
        connections[0] = SavedConnection {
            password: PasswordMode::Command,
            password_command: vec![
                "printf".into(),
                "%s".into(),
                self.secrets.password.clone().unwrap_or_default(),
            ],
            spec: self.spec.clone(),
            ..connections[0].clone()
        };
        connections[0].agents.tables = tabletist_db::agent::Tables::All;
        connections[0].agents.masked = Vec::new();
        connections[0].agents.proposals = Some(Proposals {
            tables: vec![AllowedTable {
                table: tabletist_db::agent::TableName {
                    schema: Some(self.schema.clone()),
                    name: self.table.clone(),
                },
                operations: vec![Operation::Update],
            }],
            limits: Default::default(),
        });
        place.save(&connections);
        place.approve_all(&connections);
        place
    }

    fn proposes(&self, place: &Place, title: &str) -> Said {
        place.proposes_all(&json!([{
            "op": "update", "schema": self.schema, "table": self.table,
            "key": { "id": 2 }, "set": { "title": title },
        }]))
    }
}

/// The table goes with the test, whatever becomes of it. Said where it does
/// not, and no more: a test that failed is dropping this, and a panic in
/// that ends every other test with it.
impl Drop for Server {
    fn drop(&mut self) {
        let table = self.quoted();
        if let Err(why) = self.tries(&format!("DROP TABLE IF EXISTS {table}")) {
            eprintln!("{table} is left on the server: {why}");
        }
    }
}

/// A table on a server that is not there.
fn nowhere(postgres: bool, schema: &str, table: &str) -> Server {
    // Bound and let go: nobody listens there.
    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = free.local_addr().unwrap().port();
    drop(free);
    let (mut spec, secrets) =
        ConnectSpec::from_url(&format!("postgres://nobody@127.0.0.1:{port}/none")).unwrap();
    spec.tls = tabletist_db::TlsMode::Disable;
    Server {
        spec,
        secrets,
        postgres,
        schema: schema.into(),
        table: table.into(),
    }
}

/// A database may be called anything: `tabletist-test`, for one.
#[test]
fn a_name_that_is_no_plain_word_is_quoted_in_each_of_its_parts() {
    for (postgres, quoted) in [
        (true, "\"tabletist-test\".\"a\"\"b.c\""),
        (false, "`tabletist-test`.`a\"b.c`"),
    ] {
        let server = nowhere(postgres, "tabletist-test", "a\"b.c");
        assert_eq!(server.quoted(), quoted);
        // Its parts go into a proposal as they are.
        assert_eq!(
            (&*server.schema, &*server.table),
            ("tabletist-test", "a\"b.c")
        );
    }
}

/// Only such a name on MySQL and MariaDB is let off the whole test, for the
/// one of its refusal.
#[test]
fn only_a_mysql_name_that_is_no_plain_word_takes_no_proposals() {
    for (postgres, schema, takes) in [
        (false, "tabletist-test", false),
        (false, "tabletist test", false),
        (false, "b\u{fc}cher", false),
        (false, "tabletist_test", true),
        (false, "Tabletist2", true),
        (true, "tabletist-test", true),
    ] {
        let server = nowhere(postgres, schema, "service_p42_1");
        assert_eq!(server.takes_proposals(), takes, "{postgres} {schema}");
    }
}

/// A server that is not there fails its own test, and the cleaning up after
/// it is no second panic.
#[test]
fn a_server_that_is_gone_fails_one_test_and_not_the_rest() {
    let server = nowhere(true, "public", "none");
    let failed = std::thread::spawn(move || writes_once(&server)).join();
    assert!(failed.is_err());
}

fn answered(window: &Desktop, place: &Place, id: &str, what: &str) -> Json {
    let digest = window.reviews(id);
    window.answers(what, id, &digest);
    window.answered(id);
    ends(place, id)
}

/// The proposal was refused for the name and for nothing else, strict or
/// not: nothing waits, nothing is written, and the table goes.
fn refuses_the_name(server: &Server, place: &Place, said: &Said) {
    assert_eq!(
        (said.code, &*said.refusal()),
        (2, "not_supported"),
        "{said:?}"
    );
    let why = "a name of other characters than letters, digits and _";
    assert!(said.stderr.contains(why), "{said:?}");
    assert_eq!(place.status()["service"]["proposals_pending"], 0);
    assert_eq!(server.titles(), ["Dune", "Emma", "Momo"]);
    server.run(&format!("DROP TABLE {}", server.quoted()));
}

fn writes_once(server: &Server) {
    let varies = match server.postgres {
        true => "",
        false => " ENGINE = InnoDB",
    };
    server.run(&format!(
        "CREATE TABLE {table} (id INT PRIMARY KEY, title VARCHAR(40)){varies};
         INSERT INTO {table} VALUES (1, 'Dune'), (2, 'Emma'), (3, 'Momo');",
        table = server.quoted()
    ));
    let place = server.place();
    place.start_on_a_display().json();
    let said = server.proposes(&place, "Emma, 1815");
    if !server.takes_proposals() {
        refuses_the_name(server, &place, &said);
        return;
    }
    if said.code != 0 && !server.postgres {
        assert_eq!(said.refusal(), "metadata_not_visible", "{said:?}");
        assert!(
            std::env::var_os("TABLETIST_TEST_PROPOSALS_STRICT").is_none(),
            "this account sees no table whole: {said:?}"
        );
        assert_eq!(server.title(2), "Emma");
        eprintln!("skipped: the tests' account sees no table whole");
        return;
    }
    let id = said.json()["proposal"].as_str().unwrap().to_owned();
    assert_eq!(server.title(2), "Emma");
    let window = opened(&place);
    let told = answered(&window, &place, &id, "approve");
    assert_eq!(told["status"], "committed", "{told}");
    assert_eq!(told["outcome"]["rows_written"], 1);
    assert_eq!(server.title(2), "Emma, 1815");
    assert_eq!(server.title(1), "Dune");
    // Rejected, then one whose row changed behind it: neither is written.
    let next = |title: &str| -> String {
        let told = server.proposes(&place, title).json();
        told["proposal"].as_str().unwrap().to_owned()
    };
    let id = next("Rejected");
    assert_eq!(
        answered(&window, &place, &id, "reject")["status"],
        "rejected"
    );
    let id = next("Stale");
    let digest = window.reviews(&id);
    server.run(&format!(
        "UPDATE {} SET title = 'By hand' WHERE id = 2",
        server.quoted()
    ));
    window.answers("approve", &id, &digest);
    assert_eq!(ends(&place, &id)["status"], "stale");
    assert_eq!(server.title(2), "By hand");
}

#[test]
fn a_server_is_written_once_by_what_was_approved() {
    let mut any = false;
    for variable in ["TABLETIST_TEST_PG_URL", "TABLETIST_TEST_MYSQL_URL"] {
        if let Some(server) = Server::of(variable) {
            any = true;
            writes_once(&server);
        }
    }
    if !any {
        eprintln!("skipped: no server URL is set");
    }
}
