//! A call the background service answered, run again from a window of its
//! own: over their link, by the service, which finds for itself what the
//! call was and whether programs may read it now.

use serde_json::{Value as Json, json};

use crate::desktops::{Desktop, opened};
use crate::place::{Place, SHOP};

const READ: &str = "SELECT title FROM books WHERE id = 2";

/// A read as long as the largest book's number says.
const COUNTS: &str = "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n \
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
fn longer(place: &Place) {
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
