//! A call the background service answered, run again from a window of its
//! own: over their link, by the service, which finds for itself what the
//! call was and whether programs may read it now.

use serde_json::{Value as Json, json};

use crate::desktops::{Desktop, opened};
use crate::place::{COUNTER, Place, SHOP};
use crate::proposals::ends;

const READ: &str = "SELECT title FROM books WHERE id = 2";

/// A read as long as the largest book's number says.
pub const COUNTS: &str = "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n \
                      WHERE i < (SELECT max(id) FROM books)) SELECT count(*) FROM n";

fn asks(window: &Desktop<'_>, what: &str, reference: &str) {
    window.has(json!({ "do": what, "reference": reference }));
}

/// The answers to what [`asks`] asked, `count` of them.
fn answers(window: &Desktop<'_>, kind: &str, count: usize) -> Vec<Json> {
    let found = || {
        let mut said = window.said();
        said.retain(|line| line.get(kind).is_some());
        said
    };
    window.until(kind, |_| found().len() >= count);
    found()
}

/// Has the statement of [`COUNTS`] go on for minutes from here.
pub fn longer(place: &Place) {
    let books = rusqlite::Connection::open(place.file()).unwrap();
    let many = "INSERT INTO books VALUES (4000000000, 'Last')";
    books.execute(many, []).unwrap();
}

fn runs(place: &Place, calls: u64) {
    place.until("counted its calls", |status| {
        status["service"]["calls"] == calls
    });
}

#[test]
fn a_call_is_run_again_from_a_window_with_what_programs_may_read_now() {
    let place = Place::new();
    place.start_on_a_display().json();
    let window = opened(&place);
    let reference = place.tracked(&["query", SHOP, READ]);
    asks(&window, "check", &reference);
    let checked = &answers(&window, "checked", 1)[0];
    assert_eq!(checked["checked"], true, "{checked}");
    assert_eq!(checked["unavailable"], "None", "{checked}");
    asks(&window, "replay", &reference);
    let ran = &answers(&window, "replayed", 1)[0];
    assert!(ran["replayed"].to_string().contains("Emma"), "{ran}");
    assert_eq!(ran["logged"], true);

    // Hidden since, in the file alone: the next one is refused.
    let mut connections = place.connections();
    let hidden = ["staff", "books"].map(|table| table.parse().unwrap());
    connections[0].agents.tables = tabletist_db::agent::Tables::AllExcept(hidden.to_vec());
    place.save(&connections);
    asks(&window, "replay", &reference);
    let refused = &answers(&window, "replayed", 2)[1];
    assert!(!refused.to_string().contains("Emma"), "{refused}");
    // And a reference nobody was given is no call.
    asks(&window, "check", &format!("call_{}", "0b".repeat(16)));
    let unknown = &answers(&window, "checked", 2)[1];
    assert_eq!(unknown["unavailable"], "Some(NotInLog)", "{unknown}");
    assert_eq!(place.prompts(), 0);
}

#[test]
fn a_replay_is_cancelled_by_its_window_and_ends_with_it() {
    let place = Place::new();
    place.start_on_a_display().json();
    let window = opened(&place);
    let reference = place.tracked(&["query", SHOP, COUNTS]);
    longer(&place);
    asks(&window, "replay", &reference);
    runs(&place, 1);
    window.has(json!({ "do": "cancel" }));
    let ran = &answers(&window, "replayed", 1)[0];
    assert_eq!(ran["replayed"], "Cancelled", "{ran}");
    runs(&place, 0);
    asks(&window, "replay", &reference);
    runs(&place, 1);
    window.quits();
    runs(&place, 0);
}

/// The service cannot make the key of its seal without asking: the call is
/// answered all the same, asks nobody, and says why it cannot be replayed.
#[test]
fn a_service_that_cannot_keep_a_key_answers_and_asks_nobody() {
    let place = Place::new();
    place.start_on_a_display().json();
    place.keyring("unwritable", true);
    let window = opened(&place);
    let reference = place.tracked(&["query", SHOP, READ]);
    asks(&window, "check", &reference);
    let checked = &answers(&window, "checked", 1)[0];
    assert_eq!(checked["unavailable"], "Some(NoKey)", "{checked}");
    assert_eq!(place.prompts(), 0);
}

/// The window is told that its replay is over with the service.
#[test]
fn a_replay_whose_service_stops_is_answered() {
    let place = Place::new();
    place.start_on_a_display().json();
    let window = opened(&place);
    let reference = place.tracked(&["query", SHOP, COUNTS]);
    longer(&place);
    asks(&window, "replay", &reference);
    runs(&place, 1);
    assert_eq!(place.stop().code, 0);
    let ran = &answers(&window, "replayed", 1)[0];
    assert!(ran["replayed"].to_string().contains("NotServed"), "{ran}");
}

/// Replays that go on hold a place each on the link: there is room for the
/// rest of what a window asks, whatever number the person starts.
#[test]
fn many_replays_at_once_leave_the_window_its_link() {
    let place = Place::new();
    place.start_on_a_display().json();
    let window = opened(&place);
    let quick = place.tracked(&["query", SHOP, READ]);
    let long = place.tracked(&["query", SHOP, COUNTS]);
    longer(&place);
    for asked in 100..120 {
        window.has(json!({ "do": "replay", "reference": long, "asked": asked }));
    }
    // Eight run, and each of the rest is answered at once.
    let refused = answers(&window, "replayed", 12);
    let told = |line: &Json| line["replayed"].to_string().contains("Refused");
    assert!(refused.iter().all(told), "{refused:?}");
    assert_eq!(refused.len(), 12);
    runs(&place, 8);
    asks(&window, "check", &quick);
    let checked = &answers(&window, "checked", 1)[0];
    assert_eq!(checked["unavailable"], "None", "{checked}");
    window.quits();
    runs(&place, 0);
}

/// One agent's work and its person's, end to end over one service: what
/// each step is told is what the next one asks with, and what was done
/// before there was a window is there for the one opened after.
#[test]
fn an_agents_work_goes_on_from_its_first_read_to_an_approved_write() {
    let place = Place::proposing();
    let started = place.start_on_a_display().json();
    let served_by = started["service"]["instance"].as_str().unwrap();
    let told = |words: &[&str]| place.run(&[words, &["--format", "json"]].concat()).json();

    let doctor = told(&["doctor"]);
    assert_eq!(doctor["status"], "ready", "{doctor}");
    let listed = told(&["connections"]);
    let of = |access: &str| {
        let mut all = listed["connections"].as_array().unwrap().iter();
        let found = all.find(|entry| entry["access"] == access);
        found.unwrap_or_else(|| panic!("{listed}"))["name"]
            .as_str()
            .unwrap()
    };
    let (shop, counter) = (of("read"), of("published"));
    assert_eq!((shop, counter), (SHOP, COUNTER));
    let books = told(&["describe", shop, "books"]);
    assert_eq!(books["columns"][1]["name"], "title", "{books}");
    let queries = told(&["queries", counter]);
    let query = &queries["queries"][0];
    let name = query["name"].as_str().unwrap();
    let publication = query["publication"].as_str().unwrap();
    let pinned = ["--param", "id=2", "--publication", publication];
    let ran = told(&[&["run", counter, name][..], &pinned].concat());
    assert_eq!(ran["rows"], json!([["Emma"]]), "{ran}");
    assert_eq!(place.query(counter, READ).refusal(), "operations_only");
    let reference = place.tracked(&["query", shop, READ]);
    assert_eq!(place.status()["service"]["desktops"], 0);

    let window = opened(&place);
    asks(&window, "replay", &reference);
    let before = &answers(&window, "replayed", 1)[0];
    assert!(before["replayed"].to_string().contains("Emma"), "{before}");
    let id = place.propose("Emma, 1815");
    let digest = window.reviews(&id);
    let waits = place.proposal(&id);
    assert_eq!(waits["status"], "pending", "{waits}");
    assert_eq!(waits["connection"], shop);
    assert_eq!(place.title(), "Emma");
    window.answers("approve", &id, &digest);
    assert_eq!(window.answered(&id), "Approved");
    let ended = ends(&place, &id);
    assert_eq!(ended["status"], "committed", "{ended}");
    assert_eq!(ended["proposal"], *id);
    assert_eq!(ended["created_at"], waits["created_at"]);
    assert_eq!(place.title(), "Emma, 1815");

    // The call made before the window was there reads the row as it is now,
    // from the service that answered it first.
    asks(&window, "replay", &reference);
    let after = &answers(&window, "replayed", 2)[1];
    assert!(
        after["replayed"].to_string().contains("Emma, 1815"),
        "{after}"
    );
    assert_eq!(place.status()["service"]["instance"], served_by);
}
