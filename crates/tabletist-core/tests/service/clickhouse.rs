//! A connection programs read, retyped to ClickHouse in the file: the
//! record still approves what it was, and nothing of it is served, asked or
//! brought back.

use std::net::TcpListener;

use tabletist_core::connections::SavedConnection;
use tabletist_db::{ConnectSpec, Driver, TlsMode};

use crate::place::{COUNTER, Place, SHOP};

/// The connections with the shop's own, its id, name and approvals as they
/// were, now a ClickHouse server at `port`.
fn retyped(place: &Place, port: u16) -> Vec<SavedConnection> {
    let mut connections = place.with_proposals();
    connections[0].spec = ConnectSpec {
        driver: Driver::ClickHouse,
        host: "127.0.0.1".into(),
        port,
        tls: TlsMode::Disable,
        ..ConnectSpec::default()
    };
    connections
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

    // A grant written beside it by hand: the file does not read, and what
    // was served before it is not served from memory.
    place.save(&retyped(&place, port)[..1]);
    let file = place.dirs.connections_file();
    let text = std::fs::read_to_string(&file).unwrap();
    for access in ["read", "published"] {
        let granted = format!("{text}\n[connections.agents]\naccess = \"{access}\"\n");
        place.write(&file, &granted);
        for connection in [SHOP, "shop", COUNTER] {
            assert_ne!(place.query(connection, "SELECT 1").code, 0, "{access}");
        }
        assert_ne!(place.run(&run).code, 0, "{access}");
    }

    // The SQLite file put back by the file alone is held, as any other
    // change of target is.
    place.save(&place.with_proposals());
    assert_ne!(place.query(SHOP, "SELECT 1").code, 0);
    assert_eq!(place.title(), "Emma");
    assert_eq!(place.prompts(), 0);
    assert!(listener.accept().is_err(), "its server was asked");
}
