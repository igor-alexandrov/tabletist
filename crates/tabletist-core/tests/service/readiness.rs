//! Whether a service could verify what was approved, asked with none
//! started: by `serve --check`, which is what a program's own file is run
//! with, and as a window asks it. Neither writes, locks or makes anything.

use std::path::{Path, PathBuf};

use serde_json::{Value as Json, json};
use tabletist_core::approvals::store::{self, AnchorStore, RecordFile};

use crate::place::{Place, SHOP};

/// Every file and folder of a test, and what each file holds.
fn tree(root: &Path) -> Vec<(PathBuf, Option<Vec<u8>>)> {
    let mut found = Vec::new();
    let mut dirs = vec![root.to_owned()];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path.clone());
                found.push((path, None));
            } else {
                // A socket or a pipe has no contents to read.
                let bytes = path.is_file().then(|| std::fs::read(&path).unwrap());
                found.push((path, bytes));
            }
        }
    }
    found.sort();
    found
}

/// What both ways to ask say, which is the same, with nothing asked of the
/// person and nothing changed.
#[track_caller]
fn checked(place: &Place) -> Json {
    let (before, prompts) = (tree(place.root()), place.prompts());
    let line = place.run(&["serve", "--check"]).json();
    let mut asked = place.run(&["check"]).json();
    assert_eq!(asked["checked_by"], "this_process");
    asked.as_object_mut().unwrap().remove("checked_by");
    assert_eq!(asked, line);
    assert_eq!(place.prompts(), prompts);
    assert_eq!(tree(place.root()), before);
    line
}

fn unverified(detail: &str) -> Json {
    json!({ "verdict": "refused", "why": "approvals_unverified", "detail": detail })
}

const NOT_ALLOWED: &str = "keyring_interaction_not_allowed";

fn answers(place: &Place, answer: &str) {
    std::fs::write(place.root().join("keyring.asks"), answer).unwrap();
}

#[test]
fn each_verdict_is_what_a_start_comes_to() {
    let place = Place::new();
    assert_eq!(checked(&place), json!({ "verdict": "verified" }));
    place.keyring("locked", true);
    assert_eq!(checked(&place), unverified(NOT_ALLOWED));
    assert_eq!(place.start().refusal(), "approvals_unverified");
    place.keyring("locked", false);
    place.set_access(false);
    let off = json!({ "verdict": "refused", "why": "access_off", "detail": null });
    assert_eq!(checked(&place), off);
    place.set_access(true);

    let record = place.dirs.approvals_file();
    let text = std::fs::read_to_string(&record).unwrap();
    place.write(&record, &text.replace("500", "900"));
    assert_eq!(checked(&place), unverified("approval_invalid"));
    std::fs::remove_file(&record).unwrap();
    assert_eq!(checked(&place), unverified("approval_missing"));
    std::fs::write(place.root().join("keyring.json"), "no json").unwrap();
    assert_eq!(checked(&place), unverified("keyring_unavailable"));

    let forbidden = Place::new();
    let policy = "version = 1\n\n[agents]\nallowed = false\n";
    forbidden.write(forbidden.dirs.managed.as_ref().unwrap(), policy);
    assert_eq!(checked(&forbidden)["why"], "forbidden_by_policy");
}

/// Not a folder is made for it, nor a lock.
#[test]
fn a_first_start_is_left_with_nothing() {
    let place = Place::new();
    let empty = tempfile::tempdir().unwrap();
    for words in [&["serve", "--check"][..], &["check"]] {
        let mut command = place.command(words);
        let child = command.env("TABLETIST_FIXTURE_ROOT", empty.path()).spawn();
        assert_eq!(place.finished(child.unwrap()).json()["why"], "access_off");
        assert_eq!(tree(empty.path()), []);
    }
}

/// `store::load` would finish it. Whether a service can is not known.
#[test]
fn a_write_left_under_way_is_not_finished() {
    let place = Place::new();
    let anchored = || place.as_desktop(|anchor, _| anchor.read().unwrap().unwrap());
    let mut anchor: Json = serde_json::from_str(&anchored()).unwrap();
    let digest = anchor["current"].take();
    let generation = anchor["generation"].as_u64().unwrap();
    anchor["generation"] = json!(generation - 1);
    anchor["pending"] = json!({ "generation": generation, "digest": digest });
    let left = anchor.to_string();
    place.as_desktop(|anchor, _| anchor.write(&left).unwrap());
    assert_eq!(checked(&place), json!({ "verdict": "unknown" }));
    assert_eq!(anchored(), left);
    // Whose record did not land is one that does not match.
    let record = place.dirs.approvals_file();
    let text = std::fs::read_to_string(&record).unwrap();
    place.write(&record, &text.replace("500", "900"));
    assert_eq!(checked(&place), unverified("approval_invalid"));
}

/// What the files take away counts, and is not written.
#[test]
fn what_the_files_take_away_stays_on_the_record() {
    let place = Place::new();
    place.save(&place.connections()[1..]);
    assert_eq!(checked(&place)["verdict"], "verified");
    let record = |place: &Place| place.as_desktop(|_, file| file.read().unwrap());
    let before = record(&place);
    let loaded = place.as_desktop(|anchor, file| store::load(anchor, file));
    assert!(loaded.record.is_some());
    assert_eq!(record(&place), before);
}

#[test]
fn it_is_asked_beside_a_service_that_runs_and_changes_nothing_of_it() {
    let place = Place::new();
    let started = place.start().json();
    let line = place.run(&["serve", "--check"]).json();
    assert_eq!(line["verdict"], "verified");
    let now = place.status();
    assert_eq!(now["service"]["instance"], started["service"]["instance"]);
    assert_eq!(now["service"]["state"], "serving");
    assert_eq!(place.query(SHOP, "SELECT 1").code, 0);
    place.stop();
}

/// The person is asked once for a press, and only what is found quietly
/// afterwards says that a service can read it.
#[test]
fn a_person_who_is_asked_answers_for_once_for_good_or_not_at_all() {
    for (answer, given, after) in [
        ("once", true, unverified(NOT_ALLOWED)),
        ("deny", false, unverified(NOT_ALLOWED)),
        ("always", true, json!({ "verdict": "verified" })),
    ] {
        let place = Place::new();
        let record = std::fs::read(place.dirs.approvals_file()).unwrap();
        let keyring = std::fs::read(place.root().join("keyring.json")).unwrap();
        answers(&place, answer);
        assert_eq!(checked(&place), unverified(NOT_ALLOWED));
        for press in 1..=2 {
            let said = place.run(&["authorize"]).json();
            assert_eq!(said["given"], given, "{answer} {press}");
            assert_eq!(said["verdict"], after["verdict"], "{answer} {press}");
            assert_eq!(said["detail"], after["detail"], "{answer} {press}");
            assert_eq!(place.prompts(), press);
        }
        assert_eq!(checked(&place), after);
        // It approved, wrote and started nothing.
        assert_eq!(std::fs::read(place.dirs.approvals_file()).unwrap(), record);
        assert_eq!(
            std::fs::read(place.root().join("keyring.json")).unwrap(),
            keyring
        );
        assert_eq!(place.services(), [] as [u32; 0]);
    }
}

/// It is for a program to ask: no help names it, and it writes one line.
#[test]
fn the_check_is_in_no_help_and_doctor_writes_nothing() {
    let place = Place::new();
    let help = place.run(&["serve", "--help"]);
    assert!(help.stdout.contains("--format") && !help.stdout.contains("--check"));
    let line = place.run(&["serve", "--check"]);
    assert_eq!((line.stdout.lines().count(), line.stderr.as_str()), (1, ""));
    let before = tree(place.root());
    let told = place.run(&["doctor", "--format", "json"]);
    assert!(
        told.stdout.contains("\"status\":\"not_running\""),
        "{told:?}"
    );
    assert_eq!(tree(place.root()), before);
    assert_eq!(place.prompts(), 0);
}

/// The keyring has nothing to give, and that is no approval.
#[test]
fn an_anchor_that_is_not_there_is_not_given() {
    let place = Place::unapproved();
    let said = place.run(&["authorize"]).json();
    assert_eq!((&said["given"], place.prompts()), (&json!(false), 1));
    assert_eq!(said["detail"], "approval_missing");
}
