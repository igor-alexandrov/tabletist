//! What changes while it runs.

use std::process::Child;
use std::time::{Duration, Instant};

use tabletist_core::approvals::store::{self, Failure};
use tabletist_core::connections::AgentAccess;

use crate::place::{LONG, Place, SHOP};

/// A read that goes on until something stops it, once it runs.
fn long_read(place: &Place) -> Child {
    let reading = place
        .command(&["query", SHOP, LONG, "--format", "json"])
        .spawn()
        .unwrap();
    place.until("ran the statement", |status| {
        status["service"]["calls"] == 1
    });
    reading
}

/// The connections with the shop's own switched off.
fn without_shop(place: &Place) {
    let mut connections = place.connections();
    connections[0].agents.access = AgentAccess::Off;
    place.save(&connections);
}

#[test]
fn a_connection_switched_off_outside_ends_its_call_and_stays_off() {
    let place = Place::new();
    place.start().json();
    let reading = long_read(&place);
    without_shop(&place);
    let begun = Instant::now();
    let said = place.finished(reading);
    assert_ne!(said.code, 0);
    assert_eq!(said.stdout, "");
    assert!(begun.elapsed() < Duration::from_secs(5), "{begun:?}");
    assert_ne!(place.query(SHOP, "SELECT 1").code, 0);
    // Put back by the file alone, it is held until a person approves it.
    place.save(&place.connections());
    assert_ne!(place.query(SHOP, "SELECT 1").code, 0);
    place.stop().json();
    place.start().json();
    assert_ne!(place.query(SHOP, "SELECT 1").code, 0);
    assert_eq!(place.prompts(), 0);
}

#[test]
fn access_switched_off_ends_every_call_and_says_why() {
    let place = Place::new();
    place.start().json();
    let reading = long_read(&place);
    place.set_access(false);
    let begun = Instant::now();
    assert_ne!(place.finished(reading).code, 0);
    assert!(begun.elapsed() < Duration::from_secs(5));
    let status = place.until("paused", |status| status["service"]["state"] == "paused");
    assert_eq!(status["service"]["why"], "access_off");
    let read = place.query(SHOP, "SELECT 1");
    assert_eq!((read.code, read.refusal().as_str()), (3, "not_running"));
    assert!(read.stderr.contains("paused"), "{read:?}");
    // A start finds it, and says so too.
    let again = place.start().json();
    assert_eq!(again["result"], "already_running");
    assert_eq!(again["service"]["why"], "access_off");
}

/// The very next read is refused, however soon it comes.
#[test]
fn the_read_after_a_change_is_refused() {
    let place = Place::new();
    place.start().json();
    assert_eq!(place.query(SHOP, "SELECT 1").code, 0);
    without_shop(&place);
    assert_ne!(place.query(SHOP, "SELECT 1").code, 0);
}

#[test]
fn an_administrators_rule_added_later_holds_at_once() {
    let place = Place::new();
    place.start().json();
    let reading = long_read(&place);
    place.write(
        place.dirs.managed.as_ref().unwrap(),
        "version = 1\n\n[agents]\nallowed = false\n",
    );
    assert_ne!(place.finished(reading).code, 0);
    let status = place.until("paused", |status| status["service"]["state"] == "paused");
    assert_eq!(status["service"]["why"], "forbidden_by_policy");
}

/// No file of the person's changes here: only the keyring's own state does.
#[test]
fn a_keyring_that_locks_ends_the_call_and_refuses_the_next() {
    let place = Place::new();
    place.start().json();
    // A session of the database is pooled by now.
    assert_eq!(place.query(SHOP, "SELECT 1").code, 0);
    let reading = long_read(&place);
    place.keyring("locked", true);
    let begun = Instant::now();
    let said = place.finished(reading);
    assert_ne!(said.code, 0);
    assert!(begun.elapsed() < Duration::from_secs(6), "{begun:?}");
    assert_eq!(place.query(SHOP, "SELECT 1").refusal(), "not_running");
    let status = place.status();
    assert_eq!(status["service"]["why"], "approvals_unverified");
    // Unlocked, it serves again with nobody restarting it, and nobody was
    // asked.
    place.keyring("locked", false);
    place.until("served again", |status| {
        status["service"]["state"] == "serving"
    });
    assert_eq!(place.query(SHOP, "SELECT 1").code, 0);
    assert_eq!(place.prompts(), 0);
}

/// With nothing in flight nothing is looked at either: the first read after
/// the keyring locked has to notice by itself, over a pooled session.
#[test]
fn a_pooled_session_is_not_read_from_once_the_keyring_locked() {
    let place = Place::new();
    place.start().json();
    assert_eq!(place.query(SHOP, "SELECT title FROM books").code, 0);
    place.keyring("locked", true);
    let said = place.query(SHOP, "SELECT title FROM books");
    assert_ne!(said.code, 0);
    assert_eq!(said.stdout, "");
}

#[test]
fn a_keyring_that_does_not_answer_is_not_waited_for() {
    let place = Place::new();
    place.start().json();
    assert_eq!(place.query(SHOP, "SELECT 1").code, 0);
    place.keyring("stuck", true);
    let begun = Instant::now();
    let said = place.query(SHOP, "SELECT 1");
    assert_ne!(said.code, 0);
    assert!(begun.elapsed() < Duration::from_secs(8), "{begun:?}");
    // It answers how it is all the same, and stops.
    assert_eq!(place.status()["service"]["state"], "paused");
    assert_eq!(place.stop().json()["result"], "stopped");
}

/// The keyring reads and takes nothing: what was taken away is kept beside
/// the record, and files put back do not bring it back, a restart later.
#[test]
fn what_the_keyring_would_not_record_is_denied_all_the_same() {
    let place = Place::new();
    place.start().json();
    place.keyring("unwritable", true);
    without_shop(&place);
    let deadline = Instant::now() + Duration::from_secs(10);
    while !place.dirs.approvals_denied_file().exists() {
        assert!(Instant::now() < deadline, "nothing was kept");
        std::thread::sleep(Duration::from_millis(50));
    }
    place.stop().json();
    place.save(&place.connections());
    place.start().json();
    assert_ne!(place.query(SHOP, "SELECT 1").code, 0);
    place.stop().json();
    // Nor does the keyring's recovery.
    place.keyring("unwritable", false);
    place.start().json();
    assert_ne!(place.query(SHOP, "SELECT 1").code, 0);
    assert_eq!(place.prompts(), 0);
}

/// A lowering made by a refused start is kept: access switched off, one
/// start, access on again.
#[test]
fn a_start_that_is_refused_records_what_was_taken_away() {
    let place = Place::new();
    place.set_access(false);
    assert_eq!(place.start().refusal(), "access_off");
    place.set_access(true);
    assert_eq!(place.start().refusal(), "approvals_unverified");
}

/// A window read the record, the service lowered it since, and the person
/// then approves on what the window shows: nothing old comes back.
#[test]
fn a_window_that_read_before_a_lowering_cannot_write_over_it() {
    let place = Place::new();
    let edits = place.edits(&place.connections());
    let loaded = place.as_desktop(|anchor, file| store::load(anchor, file));
    place.start().json();
    let before = std::fs::read(place.dirs.approvals_file()).unwrap();
    without_shop(&place);
    assert_ne!(place.query(SHOP, "SELECT 1").code, 0);
    // Written by the time the read is refused.
    let after = std::fs::read(place.dirs.approvals_file()).unwrap();
    assert_ne!(after, before);
    let approved = place.as_desktop(|anchor, file| {
        store::approve(anchor, file, &loaded.base, loaded.seen.as_ref(), &edits, 2)
    });
    assert!(!approved.lasted);
    assert!(matches!(approved.failure, Some(Failure::Moved)));
}

/// What a person approves in a window reaches the service by itself.
#[test]
fn an_approval_is_served_without_a_restart() {
    let place = Place::new();
    place.start().json();
    without_shop(&place);
    assert_ne!(place.query(SHOP, "SELECT 1").code, 0);
    place.save(&place.connections());
    assert_ne!(place.query(SHOP, "SELECT 1").code, 0);
    place.approve();
    assert_eq!(place.query(SHOP, "SELECT 1").code, 0);
}

/// Off, one refused read, and the file put back at once: nothing waits for
/// the change to last, and a restart does not lose it.
#[test]
fn one_refused_read_is_enough_for_a_lowering_to_stay() {
    for whole in [false, true] {
        let place = Place::new();
        place.start().json();
        assert_eq!(place.query(SHOP, "SELECT 1").code, 0);
        match whole {
            true => place.set_access(false),
            false => without_shop(&place),
        }
        assert_ne!(place.query(SHOP, "SELECT 1").code, 0);
        place.set_access(true);
        place.save(&place.connections());
        assert_ne!(place.query(SHOP, "SELECT 1").code, 0);
        place.stop().json();
        let again = place.start();
        match whole {
            true => assert_eq!(again.refusal(), "approvals_unverified"),
            false => assert_eq!(again.json()["result"], "started"),
        }
        assert_ne!(place.query(SHOP, "SELECT 1").code, 0);
        assert_eq!(place.prompts(), 0);
    }
}

/// The same with the keyring locked, or not answering, when it is seen.
#[test]
fn a_lowering_seen_without_the_keyring_stays() {
    for state in ["locked", "stuck"] {
        let place = Place::new();
        place.start().json();
        assert_eq!(place.query(SHOP, "SELECT 1").code, 0);
        place.keyring(state, true);
        without_shop(&place);
        assert_ne!(place.query(SHOP, "SELECT 1").code, 0);
        place.save(&place.connections());
        place.stop().json();
        place.keyring(state, false);
        assert_eq!(place.start().json()["result"], "started");
        assert_ne!(place.query(SHOP, "SELECT 1").code, 0, "{state}");
        assert_eq!(place.prompts(), 0);
    }
}

/// Neither command writes, opens or resumes anything, whatever there is to
/// find: access is on again in the files, and the record has it off.
#[test]
fn status_and_doctor_only_look_on() {
    let place = Place::new();
    place.start().json();
    place.set_access(false);
    place.until("paused", |status| status["service"]["state"] == "paused");
    // What it wrote as it paused is over.
    std::thread::sleep(Duration::from_millis(1_500));
    let kept = || {
        [
            "approvals.json",
            "approvals_denied.json",
            "keyring.json",
            "mcp.key",
        ]
        .map(|name| {
            let found = std::fs::read(place.endpoint().join(name));
            found
                .or_else(|_| std::fs::read(place.root().join(name)))
                .ok()
        })
    };
    let before = kept();
    for _ in 0..5 {
        assert_eq!(place.status()["service"]["why"], "access_off");
        let doctor = place.run(&["doctor", "--format", "json"]);
        assert!(doctor.stdout.contains("access_off"), "{doctor:?}");
    }
    assert_eq!(kept(), before);
    assert_eq!(place.prompts(), 0);
}
