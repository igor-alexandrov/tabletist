//! `serve --at-login`: what the system starts when the person logs in, with
//! nobody there to read why it did not.

use tabletist_core::approvals::{Edit, store};

use crate::place::{Place, SHOP};

/// Each way the keyring says nothing at first: it would have to ask, it is
/// not there yet, and it does not answer.
#[test]
fn it_waits_for_the_keyring_with_nothing_served_and_nobody_asked() {
    for state in ["locked", "broken", "stuck"] {
        let place = Place::new();
        place.keyring(state, true);
        // As a person starts it, it says so and ends.
        assert_eq!(place.start().refusal(), "approvals_unverified", "{state}");
        let serving = place.at_login("paused");
        let status = place.status();
        let service = &status["service"];
        assert_eq!(service["state"], "paused", "{state}: {status}");
        assert_eq!(service["why"], "approvals_unverified");
        let instance = service["instance"].clone();
        // Programs find nothing to connect to, and no key.
        let left = std::fs::read_dir(place.endpoint()).unwrap();
        let mut names = left.map(|file| file.unwrap().file_name().into_string().unwrap());
        assert!(
            names.all(|name| !name.starts_with("mcp.") || name == "mcp.lock"),
            "{state}"
        );
        assert_eq!(place.query(SHOP, "SELECT 1").refusal(), "not_running");
        // A start by hand finds it, and starts no other.
        let again = place.start().json();
        assert_eq!(again["result"], "already_running");
        assert_eq!(again["service"]["instance"], instance);
        place.keyring(state, false);
        let served = place.until("served", |status| status["service"]["state"] == "serving");
        assert_eq!(served["service"]["instance"], instance);
        assert_eq!(place.query(SHOP, "SELECT 1").code, 0);
        assert_eq!(place.prompts(), 0);
        assert_eq!(place.stop().json()["result"], "stopped");
        assert_eq!(place.finished(serving).code, 0);
    }
}

#[test]
fn it_serves_at_once_where_the_keyring_answers() {
    let place = Place::new();
    let serving = place.at_login("serving");
    assert_eq!(place.query(SHOP, "SELECT 1").code, 0);
    assert_eq!(place.prompts(), 0);
    place.stop().json();
    assert_eq!(place.finished(serving).code, 0);
}

/// Told to stop while it waits, it ends in order.
#[test]
fn it_stops_while_it_waits() {
    let place = Place::new();
    place.keyring("locked", true);
    let serving = place.at_login("paused");
    assert_eq!(place.stop().json()["result"], "stopped");
    assert_eq!(place.finished(serving).code, 0);
    assert_eq!(place.status()["state"], "stopped");
}

/// What no time ends is no reason to wait: it ends as a start by hand does,
/// also where the keyring is locked as well.
#[test]
fn any_other_refusal_ends_it() {
    type Broken = fn(&Place);
    let cases: [(&str, bool, Broken); 5] = [
        ("access_off", true, |place| place.set_access(false)),
        ("forbidden_by_policy", true, |place| {
            let rule = "version = 1\n\n[agents]\nallowed = false\n";
            place.write(place.dirs.managed.as_ref().unwrap(), rule);
        }),
        ("files_unreadable", true, |place| {
            place.write(
                &place.dirs.connections_file(),
                "version = 3\n[[connections]\n",
            );
        }),
        // The keyring answers, and what it says approves nothing.
        ("approvals_unverified", false, |place| {
            std::fs::remove_file(place.dirs.approvals_file()).unwrap();
        }),
        ("approvals_unverified", false, |place| {
            place.as_desktop(|anchor, file| {
                let loaded = store::load(anchor, file);
                let off = [Edit::Server(false)];
                let seen = loaded.seen.as_ref();
                assert!(store::approve(anchor, file, &loaded.base, seen, &off, 2).lasted);
            });
        }),
    ];
    for (code, locked, broken) in cases {
        let place = Place::new();
        broken(&place);
        if locked {
            place.keyring("locked", true);
        }
        let said = place.run(&["serve", "--at-login", "--format", "json"]);
        assert_eq!((said.code, said.refusal().as_str()), (5, code), "{said:?}");
        assert_eq!(place.status()["state"], "stopped", "{code}");
        assert_eq!(place.prompts(), 0);
    }
}

/// Started twice while the keyring is locked, or beside one started by hand:
/// one holds the folder, and the other says so and ends.
#[test]
fn a_second_one_leaves_the_first_alone() {
    for locked in [true, false] {
        let place = Place::new();
        if locked {
            place.keyring("locked", true);
        }
        let first = place.at_login(if locked { "paused" } else { "serving" });
        let instance = place.status()["service"]["instance"].clone();
        let second = place.run(&["serve", "--at-login", "--format", "json"]);
        assert_eq!(
            (second.code, second.refusal().as_str()),
            (3, "already_running")
        );
        assert_eq!(place.status()["service"]["instance"], instance);
        place.stop().json();
        assert_eq!(place.finished(first).code, 0);
    }
}

#[test]
fn it_is_no_part_of_another_way_to_serve() {
    let place = Place::new();
    for other in ["--detached", "--check"] {
        let said = place.run(&["serve", "--at-login", other]);
        assert_eq!(said.code, 2, "{said:?}");
    }
    assert_eq!(place.status()["state"], "stopped");
}

/// The keyring answers nobody without asking, until the person allows it for
/// good in a window. The service that waited serves then, by itself: it was
/// not started again, and it asked nothing.
#[test]
fn it_serves_once_the_person_allowed_the_keyring_elsewhere() {
    let place = Place::new();
    place.write(&place.root().join("keyring.asks"), "always");
    let serving = place.at_login("paused");
    let instance = place.status()["service"]["instance"].clone();
    assert_eq!(place.prompts(), 0);
    assert_eq!(place.run(&["authorize"]).code, 0);
    let asked = place.prompts();
    assert!(asked > 0, "the person was asked in the window");
    let served = place.until("served", |status| status["service"]["state"] == "serving");
    assert_eq!(served["service"]["instance"], instance);
    assert_eq!(place.query(SHOP, "SELECT 1").code, 0);
    assert_eq!(place.prompts(), asked);
    place.stop().json();
    assert_eq!(place.finished(serving).code, 0);
}
