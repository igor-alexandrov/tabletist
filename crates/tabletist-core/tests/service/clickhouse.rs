//! A connection programs read, retyped to ClickHouse in the file: the
//! record still approves what it was, and nothing of it is served, asked or
//! brought back. And one approved as ClickHouse's, which the command line
//! reads and nothing else does.

use std::net::TcpListener;

use tabletist_core::connections::{AgentAccess, Agents, SavedConnection};
use tabletist_db::{ConnectSpec, Driver, TlsMode};

use crate::place::{COUNTER, Place, SHOP};

/// The connections with the shop's own, its id, name and approvals as they
/// were, now a ClickHouse server at `port`.
fn retyped(place: &Place, port: u16) -> Vec<SavedConnection> {
    let mut connections = place.with_proposals();
    // Asked to be read, as the file may: it is the approval that is not
    // this server's.
    connections[0].agents = Agents {
        access: AgentAccess::Read,
        ..Agents::default()
    };
    connections[0].spec = ConnectSpec {
        driver: Driver::ClickHouse,
        host: "127.0.0.1".into(),
        port,
        tls: TlsMode::Disable,
        ..ConnectSpec::default()
    };
    connections
}

/// Until the service serves from files that read, by the other connection's
/// query. A service paused on files that do not read refuses every command
/// unseen, and reads them again only in its own time: until then a refusal
/// says nothing of what the files hold now.
fn until_the_files_are_served(place: &Place) {
    let deadline = std::time::Instant::now() + crate::place::WAIT;
    loop {
        let said = place.run(&["run", COUNTER, "book_by_id", "--param", "id=1"]);
        if said.code == 0 {
            return;
        }
        assert!(std::time::Instant::now() < deadline, "{said:?}");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

#[test]
fn a_connection_retyped_to_clickhouse_is_no_programs() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let place = Place::proposing();
    place.start().json();
    assert_eq!(place.query(SHOP, "SELECT 1").code, 0);
    let waiting = place.propose("Emma, 1815");

    place.save(&retyped(&place, port));
    let listed = place.run(&["connections", "--format", "json"]).json();
    let listed = listed.to_string();
    assert!(
        !listed.contains(SHOP) && listed.contains(COUNTER),
        "{listed}"
    );
    // By the name programs knew, and by its id.
    for connection in [SHOP, "shop"] {
        for words in [
            &["capabilities", connection][..],
            &["schemas", connection],
            &["tables", connection],
            &["describe", connection, "books"],
            &["search", connection, "title"],
            &["query", connection, "SELECT 1"],
            &["queries", connection],
            &["run", connection, "book_by_id", "--param", "id=1"],
            &["keys", connection],
        ] {
            let said = place.run(&[words, &["--format", "json"]].concat());
            assert_ne!(said.code, 0, "{words:?}: {said:?}");
            assert_eq!(said.refusal(), "unknown_connection", "{words:?}");
        }
    }
    assert_ne!(place.proposes("Emma, 1816").code, 0);
    let told = place.run(&["proposal", &waiting, "--format", "json"]);
    assert!(!told.stdout.contains("\"pending\""), "{told:?}");
    // The other connection goes on.
    let run = ["run", COUNTER, "book_by_id", "--param", "id=1"];
    assert_eq!(place.run(&run).code, 0);

    // A grant written by hand as the version before this one had none, or
    // at a level it has not: the file does not read, and what was served
    // before it is not served from memory.
    let asks = retyped(&place, port);
    place.save(&asks);
    let file = place.dirs.connections_file();
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("\nversion = 17\n"), "{text}");
    for (access, granted) in [
        ("old", text.replacen("version = 17", "version = 16", 1)),
        ("published", text.replacen("\"read\"", "\"published\"", 1)),
    ] {
        // Each against a service that served the moment before.
        place.save(&asks);
        until_the_files_are_served(&place);
        assert_ne!(granted, text, "{access}");
        place.write(&file, &granted);
        for connection in [SHOP, "shop", COUNTER] {
            assert_ne!(place.query(connection, "SELECT 1").code, 0, "{access}");
        }
        assert_ne!(place.run(&run).code, 0, "{access}");
    }

    // Retyped as the app does it, its access is off, and that is taken
    // into the record: the SQLite file put back by the file alone is held.
    let mut off = retyped(&place, port);
    off[0].agents = Agents::default();
    place.save(&off);
    until_the_files_are_served(&place);
    let said = place.query(SHOP, "SELECT 1");
    assert_ne!(said.code, 0);
    assert_eq!(said.refusal(), "unknown_connection");
    place.save(&place.with_proposals());
    let said = place.query(SHOP, "SELECT 1");
    assert_ne!(said.code, 0);
    assert_eq!(said.refusal(), "unknown_connection");
    assert_eq!(place.title(), "Emma");
    assert_eq!(place.prompts(), 0);
    assert!(listener.accept().is_err(), "its server was asked");
}

/// Approved for its server, it is listed, and its statement is checked
/// before the server is asked; then the server is, once.
#[test]
fn an_approved_clickhouse_connection_is_read_by_the_command_line() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let place = Place::unapproved();
    let connections = retyped(&place, port);
    place.save(&connections);
    place.approve_all(&connections[1..]);
    place.start().json();
    // Asked for by the file alone.
    assert_eq!(
        place.query(SHOP, "SELECT 1").refusal(),
        "unknown_connection"
    );

    place.approve_all(&connections);
    let listed = place.run(&["connections", "--format", "json"]).json();
    let row = listed["connections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["name"] == SHOP)
        .unwrap();
    assert_eq!(row["engine"], "ClickHouse");
    assert_eq!(row["execution"], "read_only_query");
    assert_eq!(row["capabilities"]["query"], true);
    assert_eq!(row["capabilities"]["write"], false);
    for sql in ["DROP TABLE books", "SELECT 1 SETTINGS readonly = 0"] {
        assert_ne!(place.query(SHOP, sql).code, 0, "{sql}");
    }
    let queries = place.run(&["queries", SHOP, "--format", "json"]).json();
    assert_eq!(queries["queries"], serde_json::json!([]));
    assert_ne!(place.proposes("Emma, 1816").code, 0);
    assert!(listener.accept().is_err(), "its server was asked");

    // It says nothing and is closed: the connection is unavailable.
    let server = std::thread::spawn(move || {
        let deadline = std::time::Instant::now() + crate::place::WAIT;
        while std::time::Instant::now() < deadline {
            if listener.accept().is_ok() {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        false
    });
    let said = place.query(SHOP, "SELECT 1");
    assert_eq!(said.refusal(), "connection_unavailable");
    assert!(server.join().unwrap(), "its server was not asked");

    // Turned off in the file, it is gone at once.
    let mut off = connections;
    off[0].agents = Agents::default();
    place.save(&off);
    assert_eq!(
        place.query(SHOP, "SELECT 1").refusal(),
        "unknown_connection"
    );
}

/// An administrator's rule that hides or masks anything of it closes it:
/// what a ClickHouse table holds is not followed through its engine. No
/// name of the rule's is told, and its server is not asked.
#[test]
fn a_rule_that_hides_or_masks_closes_a_clickhouse_connection() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let place = Place::unapproved();
    let connections = retyped(&place, port);
    place.save(&connections);
    place.approve_all(&connections);
    place.start().json();
    for (holds, by) in [
        ("hidden = [\"payroll\"]", "connection_unavailable"),
        ("visible_only = [\"payroll\"]", "connection_unavailable"),
        ("masked = [\"payroll.salary\"]", "connection_unavailable"),
        ("access_max = \"published\"", "unknown_connection"),
        ("access_max = \"off\"", "unknown_connection"),
    ] {
        place.write(
            place.dirs.managed.as_ref().unwrap(),
            &format!(
                "version = 1\n\n[[rules]]\nname = \"Events\"\n\
                 match = {{ driver = \"clickhouse\" }}\n{holds}\n"
            ),
        );
        let listed = place.run(&["connections", "--format", "json"]);
        assert!(!listed.stdout.contains("payroll"), "{holds}: {listed:?}");
        for words in [
            &["query", SHOP, "SELECT 1"][..],
            &["schemas", SHOP],
            &["tables", SHOP],
            &["describe", SHOP, "payroll"],
            &["search", SHOP, "salary"],
        ] {
            let said = place.run(&[words, &["--format", "json"]].concat());
            assert_eq!(said.refusal(), by, "{holds} {words:?}: {said:?}");
            assert!(!said.stderr.contains("payroll"), "{said:?}");
        }
    }
    // A policy that does not read closes everything.
    place.write(place.dirs.managed.as_ref().unwrap(), "version = ");
    assert_ne!(place.query(SHOP, "SELECT 1").code, 0);
    assert!(listener.accept().is_err(), "its server was asked");
}
