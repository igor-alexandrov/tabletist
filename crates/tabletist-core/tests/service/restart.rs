//! The guarded restart: a new service where the old one had nothing under
//! way, and the old one untouched where it had.

use serde_json::{Value as Json, json};

use crate::place::{LONG, Place, SHOP};

fn instance(place: &Place) -> String {
    let status = place.status();
    status["service"]["instance"].as_str().unwrap().to_owned()
}

/// Refused as busy with `busy`, and the run `was` goes on.
fn busy(place: &Place, was: &str, busy: Json) {
    let said = place.restart(None);
    assert_eq!(said["restarted"], "busy", "{said}");
    assert_eq!(said["busy"], busy);
    let status = place.status();
    assert_eq!(status["service"]["instance"], was);
    assert_eq!(status["service"]["state"], "serving");
}

#[test]
fn an_idle_service_is_replaced_by_a_new_one() {
    let place = Place::new();
    assert_eq!(place.restart(None)["restarted"], "not_running");
    assert_eq!(place.status()["state"], "stopped");
    place.start().json();
    let old = instance(&place);
    assert_eq!(place.query(SHOP, "SELECT 1").code, 0);
    let said = place.restart(Some(&old));
    assert_eq!(said["restarted"], "anew", "{said}");
    assert_eq!(
        (&said["sessions"], &said["desktops"]),
        (&json!(0), &json!(0))
    );
    let new = instance(&place);
    assert_eq!(said["service"]["instance"], *new);
    assert_ne!(new, old);
    assert_eq!(place.query(SHOP, "SELECT 1").code, 0);
    // The one that was meant is gone: this one is not restarted for it.
    assert_eq!(place.restart(Some(&old))["restarted"], "replaced");
    assert_eq!(instance(&place), new);
    assert_eq!(place.prompts(), 0);
}

/// Of a service of the foreground, or of the system's own at login, too: its
/// process ends in order, and the new one is a service of its own.
#[test]
fn a_service_started_at_login_is_replaced_as_any() {
    let place = Place::new();
    let serving = place.at_login("serving");
    assert_eq!(place.restart(None)["restarted"], "anew");
    assert_eq!(place.finished(serving).code, 0);
    assert_eq!(place.query(SHOP, "SELECT 1").code, 0);
}

#[test]
fn a_call_that_runs_is_not_cut_off() {
    let place = Place::new();
    place.start().json();
    let was = instance(&place);
    let mut reading = place
        .command(&["query", SHOP, LONG, "--format", "json"])
        .spawn()
        .unwrap();
    place.until("ran the call", |status| status["service"]["calls"] == 1);
    let one = json!({ "calls": 1, "pending": 0, "executing": 0, "withdrawal_unsaved": false });
    busy(&place, &was, one);
    let refused = place.run(&["service", "restart", "--format", "json"]);
    assert_eq!(
        (refused.refusal().as_str(), refused.code),
        ("service_busy", 5)
    );
    assert!(refused.stderr.contains("that run: 1."), "{refused:?}");
    assert!(reading.try_wait().unwrap().is_none());
    reading.kill().unwrap();
    reading.wait().unwrap();
    place.until("let the call go", |status| status["service"]["calls"] == 0);
    assert_eq!(place.restart(None)["restarted"], "anew");
}

/// The old one is stopped by then, and that is what is said: nothing serves,
/// and nobody was asked to unlock anything.
#[test]
fn a_new_one_that_does_not_start_says_why() {
    for (code, state) in [
        ("access_off", None),
        ("approvals_unverified", Some("locked")),
    ] {
        let place = Place::new();
        place.start().json();
        match state {
            Some(state) => place.keyring(state, true),
            None => place.set_access(false),
        }
        let said = place.restart(None);
        assert_eq!(said, json!({ "restarted": "not_started", "code": code }));
        assert_eq!(place.status()["state"], "stopped");
        assert_eq!(place.prompts(), 0);
    }
}

/// Each ends in a word of its own, and one service is there at the end.
#[test]
fn restarts_at_once_leave_one_service() {
    let place = Place::new();
    place.start().json();
    let old = instance(&place);
    let restarts: Vec<_> = (0..8)
        .map(|_| place.command(&["restart", &old]).spawn().unwrap())
        .collect();
    let said: Vec<Json> = restarts
        .into_iter()
        .map(|restart| place.finished(restart).json())
        .collect();
    let of = |word: &str| said.iter().filter(|said| said["restarted"] == word).count();
    // One stopped the run that all of them meant, and started the next.
    assert_eq!(of("anew"), 1, "{said:?}");
    // The rest say how they found it, and that is up to when they looked.
    for said in &said {
        let word = said["restarted"].as_str().unwrap();
        let known = [
            "anew",
            "replaced",
            "ended_elsewhere",
            "not_running",
            "not_answered",
            "conflict",
        ];
        assert!(known.contains(&word), "{said}");
    }
    let new = said
        .iter()
        .find(|said| said["restarted"] == "anew")
        .unwrap();
    assert_eq!(new["service"]["instance"], *instance(&place));
    assert_eq!(place.query(SHOP, "SELECT 1").code, 0);
}

/// From the moment a program is told that its proposal waits, no restart ends
/// the service that holds it, however many come, and whoever reads meanwhile
/// is answered. (What a call meets that comes with the question itself is
/// tried in the service's own turn, `service::run`.)
#[test]
fn what_a_program_was_told_stands_against_restarts_at_once() {
    let place = Place::proposing();
    place.start().json();
    assert_eq!(place.restart(None)["restarted"], "anew");
    let was = instance(&place);
    // Told so before any of the restarts is asked for.
    let id = place.propose("Emma, 1815");
    let start = |words: &[&str]| place.command(words).spawn().unwrap();
    let restarts: Vec<_> = (0..4).map(|_| start(&["restart"])).collect();
    let count = "SELECT count(*) AS books FROM books";
    let reads: Vec<_> = (0..4)
        .map(|_| start(&["query", SHOP, count, "--format", "json"]))
        .collect();
    for restart in restarts {
        let said = place.finished(restart).json();
        assert_eq!(said["restarted"], "busy", "{said}");
        assert_eq!(said["busy"]["pending"], 1, "{said}");
    }
    for read in reads {
        let said = place.finished(read);
        assert!(said.json().to_string().contains('3'), "{said:?}");
    }
    assert_eq!(place.proposal(&id)["status"], "pending");
    assert_eq!(instance(&place), was);
    assert_eq!(place.title(), "Emma");
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod with_windows {
    use super::*;
    use crate::desktops::opened;
    use crate::proposals::{Held, ends, executing};

    /// Pending, then being written, then written: only the last lets it be
    /// restarted, and the write is made once.
    #[test]
    fn a_proposal_is_not_lost_nor_its_write_cut_off() {
        let place = Place::proposing();
        place.start_on_a_display().json();
        let was = instance(&place);
        let id = place.propose("Emma, 1815");
        let counts = |pending: u32, executing: u32| json!({ "calls": 0, "pending": pending, "executing": executing, "withdrawal_unsaved": false });
        busy(&place, &was, counts(1, 0));
        assert_eq!(place.proposal(&id)["status"], "pending");
        let window = opened(&place);
        let digest = window.reviews(&id);
        let held = Held::of(&place);
        window.answers("approve", &id, &digest);
        executing(&place, &id);
        busy(&place, &was, counts(0, 1));
        held.goes();
        assert_eq!(ends(&place, &id)["status"], "committed");
        assert_eq!(place.restart(None)["restarted"], "anew");
        assert_eq!(place.title(), "Emma, 1815");
    }

    /// A replay is no session's call, and counts as one.
    #[test]
    fn a_replay_that_runs_is_not_cut_off() {
        let place = Place::new();
        place.start_on_a_display().json();
        let was = instance(&place);
        let window = opened(&place);
        let reference = place.tracked(&["query", SHOP, crate::replays::COUNTS]);
        crate::replays::longer(&place);
        window.has(json!({ "do": "replay", "reference": reference }));
        place.until("ran the replay", |status| status["service"]["calls"] == 1);
        let one = json!({ "calls": 1, "pending": 0, "executing": 0, "withdrawal_unsaved": false });
        busy(&place, &was, one);
        window.has(json!({ "do": "cancel" }));
        place.until("let it go", |status| status["service"]["calls"] == 0);
        assert_eq!(place.restart(None)["desktops"], 1);
    }

    /// Windows do not hold it up and do not end with it. The new service
    /// has no link to them, and nothing they did is done again.
    #[test]
    fn windows_stay_open_beside_the_new_service() {
        let place = Place::new();
        place.start_on_a_display().json();
        let window = opened(&place);
        let said = place.restart(None);
        assert_eq!(said["restarted"], "anew", "{said}");
        assert_eq!(said["desktops"], 1);
        window.until("told that it is gone", |line| line["service"] == "gone");
        assert!(crate::processes::runs(window.id));
        let status = place.status();
        assert_eq!(status["service"]["desktops"], 0);
        assert_eq!(status["service"]["calls"], 0);
    }
}
