//! Start at login as the commands, `service status` and the doctor have it,
//! over a system that is a file (`system.rs`): the computer's own is never
//! asked.

use std::time::{Duration, Instant};

use serde_json::{Value as Json, json};
use tabletist_core::ownership::Owner;

use crate::place::{Place, SHOP, Said};

/// Each way that looking at the entry fails.
const BROKEN: [(&str, &str); 3] = [
    ("fails", "unreadable"),
    ("panics", "unreadable"),
    ("hangs", "timed_out"),
];

fn way(place: &Place, way: &str) {
    std::fs::write(place.root().join("system.way"), way).unwrap();
}

/// The entry's program and whether it is on, as the system has them.
fn entry(place: &Place) -> (Option<String>, bool) {
    let of = |name: &str| place.root().join(name);
    (
        std::fs::read_to_string(of("system.entry")).ok(),
        of("system.on").exists(),
    )
}

fn service(place: &Place, word: &str) -> Said {
    place.run(&["service", word, "--format", "json"])
}

fn doctor(place: &Place) -> (i32, Json) {
    let said = place.run(&["doctor", "--format", "json"]);
    (said.code, serde_json::from_str(&said.stdout).unwrap())
}

fn without(json: &Json, names: &[&str]) -> Json {
    let mut json = json.clone();
    for name in names {
        json.as_object_mut().unwrap().remove(*name).unwrap();
    }
    json
}

/// The error of a refusal in JSON, whole.
fn refused(said: &Said) -> Json {
    assert_eq!(said.stdout, "", "{said:?}");
    serde_json::from_str(said.stderr.lines().last().unwrap()).unwrap()
}

/// What an installer that is out looks for, in its own words: taken from
/// its script, so that a change there is a change here.
fn installer_goes_on(said: &Said) -> bool {
    let script = include_str!("../../../../packaging/windows/tabletist.iss");
    let looked: Vec<&str> = script
        .lines()
        .filter(|line| line.contains("Pos('\"state\":"))
        .flat_map(|line| line.split("Pos('").skip(1))
        .map(|rest| rest.split_once("', Said) = 0").unwrap().0)
        .collect();
    assert_eq!(looked, [r#""state":"stopped""#, r#""state":"embedded""#]);
    said.code == 0 && looked.iter().any(|text| said.stdout.contains(text))
}

/// Installed is off, enabled is on, and neither starts a service. Each says
/// what it did and how it is now, and says so again where nothing is left.
#[test]
fn login_start_is_prepared_turned_on_turned_off_and_removed() {
    let place = Place::new();
    let here = Some("/usr/bin/tabletist".to_owned());
    let steps = [
        ("install", "installed", "prepared", (here.clone(), false)),
        ("install", "unchanged", "unchanged", (here.clone(), false)),
        ("enable", "enabled", "unchanged", (here.clone(), true)),
        ("install", "unchanged", "unchanged", (here.clone(), true)),
        ("disable", "disabled", "unchanged", (here.clone(), false)),
        ("disable", "unchanged", "unchanged", (here.clone(), false)),
        ("uninstall", "uninstalled", "removed", (None, false)),
        ("uninstall", "unchanged", "unchanged", (None, false)),
        ("enable", "enabled", "prepared", (here, true)),
    ];
    for (word, result, became, now) in steps {
        let said = service(&place, word).json();
        assert_eq!(said["schema_version"], 1);
        assert_eq!(
            (&said["result"], &said["entry"]),
            (&json!(result), &json!(became))
        );
        assert_eq!(entry(&place), now, "{word}");
        let next = match (&now.0, now.1) {
            (Some(_), true) => ("starts", json!([])),
            (Some(_), false) => ("does_not", json!(["turned_off"])),
            (None, _) => ("does_not", json!(["not_installed"])),
        };
        let startup = &said["startup"];
        assert_eq!(
            (&startup["next_login"], &startup["reasons"]),
            (&json!(next.0), &next.1)
        );
        assert_eq!(startup["path"], json!(now.0));
        assert_eq!(place.status()["startup"], *startup);
        assert_eq!(doctor(&place).1["startup"], *startup);
        assert_eq!(place.status()["state"], "stopped", "{word} starts nothing");
        assert_eq!(said.get("readiness").is_some(), word == "enable");
    }
    let provider = &place.status()["startup"]["provider"];
    let expected = match std::env::consts::OS {
        "macos" => "launch_agent",
        "windows" => "task_scheduler",
        _ => "systemd_user",
    };
    assert_eq!(provider, expected);
    assert_eq!(place.prompts(), 0);
}

/// An entry of an older copy is put right by turning it on, in one go.
#[test]
fn an_entry_of_another_copy_is_repaired_by_enable() {
    let place = Place::new();
    service(&place, "enable").json();
    std::fs::write(place.root().join("system.entry"), "/old/tabletist").unwrap();
    assert_eq!(place.status()["startup"]["definition"], "stale");
    let said = service(&place, "enable").json();
    assert_eq!(
        (&said["result"], &said["entry"]),
        (&json!("enabled"), &json!("repaired"))
    );
    assert_eq!(said["startup"]["definition"], "current");
}

/// Each refusal has its code and its exit code, changes nothing, and says
/// how the entry is now beside the error.
#[test]
fn what_cannot_be_done_is_refused_with_nothing_changed() {
    for (is, word, code, exit) in [
        ("foreign", "enable", "startup_foreign", 5),
        ("foreign", "uninstall", "startup_foreign", 5),
        ("blocked", "enable", "startup_blocked", 5),
        ("fails", "enable", "startup_unavailable", 3),
        ("fails", "disable", "startup_unavailable", 3),
        ("differs", "install", "environment_differs", 5),
        ("unsuitable", "install", "program_unsuitable", 5),
    ] {
        let place = Place::new();
        way(&place, is);
        let said = service(&place, word);
        let error = refused(&said);
        assert_eq!(
            (&error["error"]["code"], said.code),
            (&json!(code), exit),
            "{is} {word}"
        );
        assert_eq!(entry(&place), (None, false));
        assert_eq!(error["startup"], place.status()["startup"]);
    }
    // Part of the way: prepared, and not turned on.
    let place = Place::new();
    way(&place, "stuck");
    let said = service(&place, "enable");
    let error = refused(&said);
    assert_eq!(
        (&error["error"]["code"], said.code),
        (&json!("startup_incomplete"), 1)
    );
    assert_eq!(error["startup"]["registration"], "off");
    assert_eq!(error["startup"]["definition"], "current");
}

/// What the Windows uninstaller runs, in its script's own words.
fn uninstaller(place: &Place) -> Said {
    let script = include_str!("../../../../packaging/windows/tabletist.iss");
    let words = "service uninstall --of-this-copy --format json";
    assert_eq!(script.matches(&format!("'{words}'")).count(), 1);
    place.run(&words.split(' ').collect::<Vec<_>>())
}

/// A copy that is uninstalled takes the entry that starts it, on or off,
/// and leaves every other as it was. A service that runs goes on.
#[test]
fn an_uninstalled_copy_takes_its_own_entry_and_no_other() {
    let place = Place::new();
    place.start().json();
    for word in ["install", "enable"] {
        service(&place, word).json();
        let said = uninstaller(&place).json();
        assert_eq!(
            (&said["result"], &said["entry"]),
            (&json!("uninstalled"), &json!("removed"))
        );
        assert_eq!(entry(&place), (None, false));
        // Nothing is left to do, which is no failure.
        assert_eq!(uninstaller(&place).json()["result"], "unchanged");
    }
    assert_eq!(place.status()["state"], "background");
    service(&place, "enable").json();
    let other = "/old/tabletist";
    std::fs::write(place.root().join("system.entry"), other).unwrap();
    let theirs = (Some(other.to_owned()), true);
    let said = uninstaller(&place).json();
    assert_eq!(
        (&said["result"], &said["startup"]["path"]),
        (&json!("unchanged"), &json!(other))
    );
    assert_eq!(entry(&place), theirs);
    for (is, code) in [
        ("foreign", "startup_foreign"),
        ("fails", "startup_unavailable"),
        ("differs", "environment_differs"),
    ] {
        way(&place, is);
        assert_eq!(refused(&uninstaller(&place))["error"]["code"], code);
        assert_eq!(entry(&place), theirs, "{is}");
    }
    assert_eq!(place.prompts(), 0);
}

/// A command that is ended between two steps leaves an entry that is off,
/// and nothing in the way of the next one. Until then another waits, and
/// changes nothing.
#[test]
fn a_command_ended_halfway_is_put_right_by_the_next() {
    let here = Some("/usr/bin/tabletist".to_owned());
    for (next, now) in [
        ("enable", (here.clone(), true)),
        ("uninstall", (None, false)),
    ] {
        let place = Place::new();
        way(&place, "stalls");
        let mut halfway = place.command(&["service", "enable"]).spawn().unwrap();
        let deadline = Instant::now() + crate::place::WAIT;
        while entry(&place).0 != here {
            assert!(Instant::now() < deadline, "nothing was written");
            std::thread::sleep(Duration::from_millis(10));
        }
        let meanwhile = refused(&service(&place, next));
        assert_eq!(meanwhile["error"]["code"], "startup_unavailable");
        assert_eq!(entry(&place), (here.clone(), false));
        halfway.kill().unwrap();
        halfway.wait().unwrap();
        way(&place, "");
        service(&place, next).json();
        assert_eq!(entry(&place), now, "{next}");
    }
}

/// Commands at once are done one after another: each says how the entry was
/// right after its own change, and none is left half done.
#[test]
fn changes_at_once_are_done_one_by_one() {
    let place = Place::new();
    let words = ["enable", "disable", "uninstall"];
    let asked: Vec<_> = (0..9)
        .map(|at| {
            let word = words[at % words.len()];
            let command = &["service", word, "--format", "json"];
            (word, place.command(command).spawn().unwrap())
        })
        .collect();
    for (word, child) in asked {
        let said = place.finished(child);
        if said.code != 0 {
            // It waited for as long as a command does.
            assert_eq!(refused(&said)["error"]["code"], "startup_unavailable");
            continue;
        }
        let startup = &said.json()["startup"];
        let is = (&startup["definition"], &startup["registration"]);
        match word {
            "enable" => assert_eq!(is, (&json!("current"), &json!("on"))),
            "disable" => assert_eq!(is.1, "off"),
            _ => assert_eq!(is, (&json!("absent"), &json!("off"))),
        }
    }
    let (named, on) = entry(&place);
    assert!(named.is_some() || !on, "on with nothing there");
    service(&place, "uninstall").json();
    assert_eq!(entry(&place), (None, false));
    assert_eq!(place.status()["state"], "stopped");
}

/// Whatever becomes of looking at the entry, the answer there was before is
/// there: the same keys, the same exit code, in time.
#[track_caller]
pub fn unmoved_by_the_entry(place: &Place, state: &str) {
    let installer = matches!(state, "stopped" | "embedded");
    let whole = service(place, "status");
    let before = whole.json();
    assert_eq!(before["state"], state);
    assert_eq!(installer_goes_on(&whole), installer, "{state}");
    let (code, report) = doctor(place);
    for (broken, problem) in BROKEN {
        way(place, broken);
        let begun = Instant::now();
        let said = service(place, "status");
        assert!(begun.elapsed() < Duration::from_secs(15), "{broken}");
        assert_eq!(installer_goes_on(&said), installer, "{state} {broken}");
        let now = said.json();
        assert_eq!(now["startup"]["problem"], problem);
        assert_eq!(now["startup"]["next_login"], "unknown");
        let steady = |json: &Json| {
            let mut json = without(json, &["startup"]);
            if let Some(service) = json["service"].as_object_mut() {
                service.retain(|key, _| key == "instance" || key == "state");
            }
            json
        };
        assert_eq!(steady(&now), steady(&before), "{state} {broken}");
        let (now_code, now_report) = doctor(place);
        assert_eq!(now_code, code, "{state} {broken}");
        assert_eq!(steady(&now_report), steady(&report));
    }
    std::fs::remove_file(place.root().join("system.way")).unwrap();
}

#[test]
fn a_stopped_service_is_told_whatever_the_entry_says() {
    unmoved_by_the_entry(&Place::new(), "stopped");
}

#[test]
fn a_running_service_is_told_whatever_the_entry_says() {
    let place = Place::new();
    place.start().json();
    unmoved_by_the_entry(&place, "background");
    assert_eq!(place.query(SHOP, "SELECT 1").code, 0);
}

#[test]
fn an_owner_that_says_nothing_is_told_whatever_the_entry_says() {
    let place = Place::new();
    let owner = Owner::take(&place.endpoint()).unwrap();
    unmoved_by_the_entry(&place, "inaccessible");
    drop(owner);
}

/// With a folder of a test's own the system is not looked at.
#[test]
fn a_given_folder_leaves_the_system_out() {
    let place = Place::new();
    way(&place, "hangs");
    let endpoint = place.endpoint();
    let words = ["service", "status", "--format", "json", "--endpoint"];
    let said = place.run(&[&words[..], &[endpoint.to_str().unwrap()]].concat());
    assert_eq!(said.json()["startup"]["problem"], "not_asked");
}

#[test]
fn a_service_that_runs_from_boot_says_so() {
    let place = Place::new();
    service(&place, "enable").json();
    way(&place, "lingers");
    let startup = &place.status()["startup"];
    assert_eq!(startup["next_login"], "starts");
    assert_eq!(startup["reasons"], json!(["lingers"]));
    let text = place.run(&["service", "status", "--format", "table"]);
    assert!(text.stdout.contains("at boot"), "{text:?}");
}

/// It is turned on whatever the check finds, which is said beside it. A
/// refused start says the same detail beside its code.
#[test]
fn a_refusal_of_the_keyring_is_told_and_turns_nothing_off() {
    let place = Place::new();
    let found = |detail: &str| json!({ "verdict": "refused", "why": "approvals_unverified", "detail": detail });
    for (state, detail) in [
        ("locked", "keyring_interaction_not_allowed"),
        ("broken", "keyring_unavailable"),
    ] {
        place.keyring(state, true);
        let said = service(&place, "enable").json();
        assert!(entry(&place).1);
        assert_eq!(without(&said["readiness"], &["checked_by"]), found(detail));
        for words in [&["service", "start"][..], &["serve"]] {
            let start = place.run(&[words, &["--format", "json"]].concat());
            let error = refused(&start);
            assert_eq!(
                (&error["error"]["code"], start.code),
                (&json!("approvals_unverified"), 5)
            );
            assert_eq!(error["readiness"], found(detail), "{words:?}");
        }
        let (code, report) = doctor(&place);
        assert_eq!(code, 3);
        assert_eq!(report["readiness"]["detail"], detail);
        let actions = report["actions"].as_array().unwrap();
        let said = |action: &&Json| action.as_str().unwrap().contains("system keyring");
        assert_eq!(actions.iter().filter(said).count(), 1, "{actions:?}");
        assert_eq!(place.status().get("readiness"), None);
        place.keyring(state, false);
    }
    assert_eq!(place.prompts(), 0);
}

/// The doctor looks at the approvals only where access is on and nobody
/// serves, and leaves no trace of having looked.
#[test]
fn the_doctor_checks_what_nobody_serves_and_writes_nothing() {
    let place = Place::new();
    let files = |place: &Place| {
        let mut all = Vec::new();
        let mut dirs = vec![place.root().to_owned()];
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(dir).unwrap() {
                let entry = entry.unwrap();
                let changed = entry.metadata().unwrap().modified().unwrap();
                if entry.path().is_dir() {
                    dirs.push(entry.path());
                }
                all.push((entry.path(), changed));
            }
        }
        all.sort();
        all
    };
    let before = files(&place);
    assert_eq!(doctor(&place).1["readiness"]["verdict"], "verified");
    place.status();
    assert_eq!(files(&place), before);

    place.start().json();
    assert_eq!(doctor(&place).1["readiness"], json!(null));
    place.stop().json();
    place.set_access(false);
    assert_eq!(doctor(&place).1["readiness"], json!(null));
}

/// A paused one is told to look further, and the doctor does.
#[test]
fn a_paused_service_is_explained_by_the_doctor() {
    let place = Place::new();
    place.keyring("locked", true);
    let serving = place.at_login("paused");
    let text = place.run(&["service", "status", "--format", "table"]);
    assert!(text.stdout.contains("tabletist doctor"), "{text:?}");
    assert_eq!(
        doctor(&place).1["readiness"]["detail"],
        "keyring_interaction_not_allowed"
    );
    place.stop().json();
    assert_eq!(place.finished(serving).code, 0);
}

/// The public command over the guarded restart: its words and codes.
#[test]
fn a_restart_is_told_and_refused_as_a_command() {
    let place = Place::new();
    let restart = || service(&place, "restart");
    let none = restart();
    assert_eq!((none.refusal().as_str(), none.code), ("not_running", 3));
    let first = place.start().json();
    let again = restart().json();
    assert_eq!(
        (&again["schema_version"], &again["result"]),
        (&json!(1), &json!("restarted"))
    );
    assert_ne!(again["service"]["instance"], first["service"]["instance"]);
    // One that cannot start again leaves none, and says so.
    place.keyring("locked", true);
    let failed = restart();
    let error = refused(&failed);
    assert_eq!(
        (&error["error"]["code"], failed.code),
        (&json!("approvals_unverified"), 5)
    );
    let words = error["error"]["message"].as_str().unwrap();
    assert!(words.contains("none runs now"), "{words}");
    assert_eq!(
        error["readiness"]["detail"],
        "keyring_interaction_not_allowed"
    );
    assert_eq!(place.status()["state"], "stopped");
}
