//! Where it does not start: each with its code, nothing served, nothing
//! left and nothing asked of the person.

use tabletist_core::approvals::{Edit, store};

use crate::place::{Place, SHOP, Said};

/// The words of the refusal on stderr.
fn words(said: &Said) -> String {
    let line = said.stderr.lines().last().unwrap_or_default();
    let refusal: serde_json::Value = serde_json::from_str(line).unwrap();
    refusal["error"]["message"].as_str().unwrap().to_owned()
}

/// Neither command serves, and both say `code`, in the same words: those.
fn refused(place: &Place, code: &str) -> String {
    let foreground = place.run(&["serve", "--format", "json"]);
    let background = place.start();
    for said in [&foreground, &background] {
        assert_eq!((said.code, said.refusal().as_str()), (5, code), "{said:?}");
    }
    assert_eq!(words(&foreground), words(&background));
    assert_eq!(place.status()["state"], "stopped");
    assert_eq!(place.services(), [] as [u32; 0]);
    let read = place.query(SHOP, "SELECT 1");
    assert_eq!((read.code, read.refusal().as_str()), (3, "not_running"));
    assert_eq!(place.prompts(), 0);
    words(&foreground)
}

/// Refused for what was approved, whose words say `part` of it, and not
/// what they say of another cause.
fn unapproved(place: &Place, part: &str) {
    let said = refused(place, "approvals_unverified");
    for each in [LOCKED, MISSING, INVALID, SWITCH, UNKNOWN] {
        assert_eq!(said.contains(each), each == part, "{said}");
    }
}

const LOCKED: &str = "The system keyring is locked, or could not be read without asking you";
const MISSING: &str = "There is no saved approval of programmatic access";
const INVALID: &str = "does not match the system keyring, or could not be read";
const SWITCH: &str = "its switch was not approved";
const UNKNOWN: &str = "could not be verified against the system keyring, or was never approved";

#[test]
fn access_is_off() {
    let place = Place::new();
    place.set_access(false);
    refused(&place, "access_off");
}

#[test]
fn the_administrator_forbids_it() {
    let place = Place::new();
    place.write(
        place.dirs.managed.as_ref().unwrap(),
        "version = 1\n\n[agents]\nallowed = false\n",
    );
    refused(&place, "forbidden_by_policy");
}

#[test]
fn nobody_approved_anything() {
    unapproved(&Place::unapproved(), MISSING);
}

/// All but the switch: the record verifies, and says so little.
#[test]
fn the_switch_was_not_approved() {
    let place = Place::unapproved();
    let mut edits = place.edits(&place.connections());
    edits.retain(|edit| *edit != Edit::Server(true));
    place.as_desktop(|anchor, file| {
        let loaded = store::load(anchor, file);
        let seen = loaded.seen.as_ref();
        let approved = store::approve(anchor, file, &loaded.base, seen, &edits, 1);
        assert!(approved.lasted, "{:?}", approved.failure);
    });
    unapproved(&place, SWITCH);
}

#[test]
fn the_keyring_was_emptied() {
    let place = Place::new();
    std::fs::remove_file(place.root().join("keyring.json")).unwrap();
    unapproved(&place, MISSING);
}

#[test]
fn the_record_was_changed_outside() {
    let place = Place::new();
    let file = place.dirs.approvals_file();
    let text = std::fs::read_to_string(&file).unwrap();
    let raised = text.replace("500", "900");
    assert_ne!(raised, text);
    place.write(&file, &raised);
    unapproved(&place, INVALID);
}

#[test]
fn the_record_is_gone() {
    let place = Place::new();
    std::fs::remove_file(place.dirs.approvals_file()).unwrap();
    unapproved(&place, MISSING);
}

#[test]
fn the_keyring_is_locked() {
    let place = Place::new();
    place.keyring("locked", true);
    unapproved(&place, LOCKED);
    // Unlocked, the same approvals serve.
    place.keyring("locked", false);
    assert_eq!(place.start().json()["result"], "started");
    assert_eq!(place.prompts(), 0);
}

/// A look that takes too long does not say on what.
#[test]
fn the_keyring_does_not_answer() {
    let place = Place::new();
    place.keyring("stuck", true);
    unapproved(&place, UNKNOWN);
}

#[test]
fn the_files_do_not_read() {
    for text in ["version = 3\n[[connections]\n", ""] {
        let place = Place::new();
        place.write(&place.dirs.connections_file(), text);
        refused(&place, "files_unreadable");
    }
}
