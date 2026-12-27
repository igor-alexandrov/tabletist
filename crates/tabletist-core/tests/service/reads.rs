//! What programs read from it, and what they do not.

use std::time::Duration;

use crate::place::{COUNTER, LONG, MARKER, Place, SHOP};

/// The database's file is replaced between two commands: the second still
/// reads the file the first one's session had opened, which only that same
/// session can.
#[cfg(unix)]
#[test]
fn two_commands_share_one_session_of_the_database() {
    let place = Place::new();
    place.start().json();
    let count = "SELECT count(*) AS n FROM books";
    let first = place.query(SHOP, count).json();
    std::fs::remove_file(place.file()).unwrap();
    let other = rusqlite::Connection::open(place.file()).unwrap();
    other
        .execute_batch("CREATE TABLE books (id INTEGER PRIMARY KEY, title TEXT);")
        .unwrap();
    let second = place.query(SHOP, count).json();
    assert_eq!(first["rows"], second["rows"]);
    assert!(first["rows"].to_string().contains('3'), "{first}");
}

#[test]
fn what_is_hidden_masked_or_a_write_is_refused() {
    let place = Place::new();
    place.start().json();
    let books = place
        .query(SHOP, "SELECT title FROM books ORDER BY id")
        .json();
    assert!(books["rows"].to_string().contains("Dune"), "{books}");

    let hidden = place.query(SHOP, "SELECT name FROM staff");
    assert_ne!(hidden.code, 0);
    assert!(!hidden.stderr.contains("Mei"), "{hidden:?}");
    let tables = place.run(&["tables", SHOP, "--format", "json"]);
    assert!(!tables.stdout.contains("staff"), "{tables:?}");

    let masked = place
        .query(SHOP, "SELECT name, email FROM customers")
        .json();
    assert!(masked["rows"].to_string().contains("•••"), "{masked}");
    assert!(!masked.to_string().contains("ada@example.com"));

    for write in [
        "DELETE FROM books",
        "INSERT INTO books VALUES (4, 'Ulysses')",
        "DROP TABLE books",
    ] {
        let said = place.query(SHOP, write);
        assert_ne!(said.code, 0, "{write}");
        assert_eq!(said.stdout, "");
    }
    let left = place.query(SHOP, "SELECT count(*) AS n FROM books").json();
    assert!(left["rows"].to_string().contains('3'), "{left}");
}

#[test]
fn a_published_connection_runs_its_query_and_nothing_else() {
    let place = Place::new();
    place.start().json();
    let statement = place.query(COUNTER, "SELECT title FROM books");
    assert_ne!(statement.code, 0);
    assert_eq!(statement.stdout, "");
    let listed = place.run(&["queries", COUNTER, "--format", "json"]);
    let token = listed.json()["queries"][0]["publication"]
        .as_str()
        .unwrap_or_else(|| panic!("{listed:?}"))
        .to_owned();
    let run = |more: &[&str]| {
        let mut words = vec!["run", COUNTER, "book_by_id", "--param", "id=2"];
        words.extend(more);
        words.extend(["--format", "json"]);
        place.run(&words)
    };
    assert!(run(&[]).json()["rows"].to_string().contains("Emma"));
    let pinned = run(&["--publication", &token]).json();
    assert!(pinned["rows"].to_string().contains("Emma"));
    // Another publication's token runs nothing.
    let other = run(&["--publication", "pub_another"]);
    assert_ne!(other.code, 0);
    assert_eq!(other.stdout, "");
}

#[test]
fn the_administrators_ceilings_hold() {
    let place = Place::new();
    place.write(
        place.dirs.managed.as_ref().unwrap(),
        "version = 1\n\n[[rules]]\nname = \"Shops\"\nmatch = { driver = \"sqlite\" }\n\
         rows_max = 2\nhidden = [\"customers\"]\n",
    );
    place.start().json();
    let books = place.query(SHOP, "SELECT id FROM books ORDER BY id").json();
    assert_eq!(books["rows"].as_array().unwrap().len(), 2, "{books}");
    assert_ne!(place.query(SHOP, "SELECT name FROM customers").code, 0);
}

/// A command that is stopped stops its statement in the service, whose
/// processor time then stands still.
#[cfg(target_os = "linux")]
#[test]
fn a_command_that_is_stopped_stops_its_statement() {
    let place = Place::new();
    place.start().json();
    let reading = place
        .command(&["query", SHOP, LONG, "--format", "json"])
        .spawn()
        .unwrap();
    place.until("ran the statement", |status| {
        status["service"]["calls"] == 1
    });
    let id = place.services()[0];
    std::process::Command::new("kill")
        .args(["-INT", &reading.id().to_string()])
        .status()
        .unwrap();
    assert_eq!(place.finished(reading).code, 130);
    place.until("let the call go", |status| status["service"]["calls"] == 0);
    // Ticks of a hundredth of a second, the service's own.
    let spent = || {
        let stat = std::fs::read_to_string(format!("/proc/{id}/stat")).unwrap();
        let rest: Vec<String> = stat
            .rsplit_once(") ")
            .unwrap()
            .1
            .split(' ')
            .map(str::to_owned)
            .collect();
        rest[11].parse::<u64>().unwrap() + rest[12].parse::<u64>().unwrap()
    };
    let before = spent();
    std::thread::sleep(Duration::from_secs(1));
    assert!(spent() - before < 50, "the statement goes on");
    assert_eq!(place.query(SHOP, "SELECT 1").code, 0);
}

#[test]
fn a_stop_ends_a_call_and_is_soon_over() {
    let place = Place::new();
    place.start().json();
    let reading = place
        .command(&["query", SHOP, LONG, "--format", "json"])
        .spawn()
        .unwrap();
    place.until("ran the statement", |status| {
        status["service"]["calls"] == 1
    });
    let begun = std::time::Instant::now();
    assert_eq!(place.stop().json()["result"], "stopped");
    assert!(begun.elapsed() < Duration::from_secs(12));
    let said = place.finished(reading);
    assert_ne!(said.code, 0);
    assert_eq!(said.stdout, "");
}

/// Nothing a command is told, nor the service's own state, names the file.
#[test]
fn no_answer_names_the_file() {
    let place = Place::new();
    place.start().json();
    std::fs::remove_file(place.file()).unwrap();
    let said = [
        place.run(&["connections", "--format", "json"]),
        place.query(SHOP, "SELECT 1"),
        place.query(SHOP, "SELECT nothing FROM nowhere"),
        place.run(&["service", "status", "--format", "json"]),
        place.run(&["service", "status", "--format", "table"]),
        place.run(&["doctor", "--format", "json"]),
        place.stop(),
    ];
    for said in said {
        let all = format!("{}{}", said.stdout, said.stderr);
        assert!(!all.contains(MARKER), "{all}");
    }
}
