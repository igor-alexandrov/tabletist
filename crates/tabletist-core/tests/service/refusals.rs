//! Where it does not start: each with its code, nothing served, nothing
//! left and nothing asked of the person.

use crate::place::{Place, SHOP};

/// Neither command serves, and both say `code`.
fn refused(place: &Place, code: &str) {
    let foreground = place.run(&["serve", "--format", "json"]);
    let background = place.start();
    for said in [foreground, background] {
        assert_eq!((said.code, said.refusal().as_str()), (5, code), "{said:?}");
    }
    assert_eq!(place.status()["state"], "stopped");
    assert_eq!(place.services(), [] as [u32; 0]);
    let read = place.query(SHOP, "SELECT 1");
    assert_eq!((read.code, read.refusal().as_str()), (3, "not_running"));
    assert_eq!(place.prompts(), 0);
}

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
    refused(&Place::unapproved(), "approvals_unverified");
}

#[test]
fn the_record_was_changed_outside() {
    let place = Place::new();
    let file = place.dirs.approvals_file();
    let text = std::fs::read_to_string(&file).unwrap();
    let raised = text.replace("500", "900");
    assert_ne!(raised, text);
    place.write(&file, &raised);
    refused(&place, "approvals_unverified");
}

#[test]
fn the_record_is_gone() {
    let place = Place::new();
    std::fs::remove_file(place.dirs.approvals_file()).unwrap();
    refused(&place, "approvals_unverified");
}

#[test]
fn the_keyring_is_locked() {
    let place = Place::new();
    place.keyring("locked", true);
    refused(&place, "approvals_unverified");
    // Unlocked, the same approvals serve.
    place.keyring("locked", false);
    assert_eq!(place.start().json()["result"], "started");
    assert_eq!(place.prompts(), 0);
}

#[test]
fn the_keyring_does_not_answer() {
    let place = Place::new();
    place.keyring("stuck", true);
    refused(&place, "approvals_unverified");
}

#[test]
fn the_files_do_not_read() {
    for text in ["version = 3\n[[connections]\n", ""] {
        let place = Place::new();
        place.write(&place.dirs.connections_file(), text);
        refused(&place, "files_unreadable");
    }
}
