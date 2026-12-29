//! What is said of the entry, over states made here: no system is asked.

use std::path::{Path, PathBuf};

use serde_json::Value as Json;

use super::*;
use crate::startup::Step;

/// An entry that says `now`, and takes no step.
struct Told(State);

impl Provider for Told {
    fn inspect(&self, _: Option<&Path>) -> State {
        self.0.clone()
    }

    fn place(&self) -> String {
        "/its/place".into()
    }

    fn step(&self, _: Step<'_>) -> Result<(), String> {
        Err("no room".into())
    }
}

fn state(definition: Definition, registration: Registration, program: Program) -> State {
    State {
        definition,
        registration,
        program,
        path: Some(PathBuf::from("/usr/bin/tabletist")),
        problem: None,
    }
}

fn login(dir: &Path, state: State) -> Login {
    let program = Ok(PathBuf::from("/usr/bin/tabletist"));
    Login::new(Some(Box::new(Told(state))), program, dir.to_owned())
}

fn has_a_key(json: &Json, name: &str) -> bool {
    match json {
        Json::Object(map) => map
            .iter()
            .any(|(key, value)| key == name || has_a_key(value, name)),
        Json::Array(all) => all.iter().any(|value| has_a_key(value, name)),
        _ => false,
    }
}

/// Every state there can be reads back, has words, and no key of the name
/// that installers look for.
#[test]
fn every_state_is_told_and_none_has_a_key_named_state() {
    use Definition::{Absent, Current, Foreign, Stale};
    let programs = [
        Program::Ok,
        Program::Missing,
        Program::Unknown,
        Program::Unsuitable(Unsuitable::Temporary),
    ];
    let problems = [
        None,
        Some(Problem::Unreadable),
        Some(Problem::TimedOut),
        Some(Problem::NotSupported),
        Some(Problem::EnvironmentDiffers),
        Some(Problem::Elevated),
        Some(Problem::ApprovalUnknown),
        Some(Problem::NotAsked),
    ];
    for definition in [Absent, Current, Stale, Foreign, Definition::Unknown] {
        for registration in [
            Registration::Off,
            Registration::On,
            Registration::Blocked,
            Registration::Unknown,
        ] {
            for program in programs {
                for problem in problems {
                    let state = State {
                        problem,
                        ..state(definition, registration, program)
                    };
                    let startup = Seen::new(state, true).startup;
                    let json = serde_json::to_value(&startup).unwrap();
                    assert!(!has_a_key(&json, "state"), "{json}");
                    let back: Startup = serde_json::from_value(json).unwrap();
                    assert_eq!(back, startup);
                    let lines = startup.lines();
                    assert!(
                        lines
                            .iter()
                            .all(|line| !line.trim_end().ends_with(':') && !line.contains("  .")),
                        "{lines:?}"
                    );
                    // What is not known is never said to be off, nor on.
                    let next = startup.next_login;
                    assert_eq!(
                        startup.reasons.is_empty() || startup.reasons == [Reason::Lingers],
                        next == NextLogin::Starts
                    );
                }
            }
        }
    }
}

/// A window gives back what it showed: anything else that is found is not
/// what the person decided on, and what is there now comes with the refusal.
#[test]
fn a_command_is_done_on_what_was_shown_or_not_at_all() {
    let dir = tempfile::tempdir().unwrap();
    let shown = login(
        dir.path(),
        state(Definition::Current, Registration::Off, Program::Ok),
    )
    .inspect();
    let now = state(Definition::Stale, Registration::On, Program::Ok);
    let undone = login(dir.path(), now.clone())
        .does(Command::Uninstall, Some(&shown))
        .unwrap_err();
    assert_eq!(undone.code, "startup_changed");
    assert_eq!(*undone.now, Seen::made(now.clone()));
    // Shown that, it is tried: here it fails, and says how it was left.
    let undone = login(dir.path(), now.clone())
        .does(Command::Uninstall, Some(&*undone.now))
        .unwrap_err();
    assert_eq!(undone.code, "startup_incomplete");
    assert!(undone.message.contains("no room"), "{}", undone.message);
    assert_eq!(*undone.now, Seen::made(now));
}

#[test]
fn a_system_with_nothing_for_it_says_so() {
    let login = Login::new(None, Err(Unsuitable::Gone), PathBuf::from("/nowhere"));
    assert_eq!(login.inspect().startup.problem, Some(Problem::NotSupported));
    let undone = login.does(Command::Enable, None).unwrap_err();
    assert_eq!(undone.code, "startup_unavailable");
}

/// The path of the file that is not ours is named, and nothing it holds.
#[test]
fn an_entry_of_something_else_is_named_by_its_place() {
    let dir = tempfile::tempdir().unwrap();
    let foreign = State {
        path: None,
        ..state(Definition::Foreign, Registration::Unknown, Program::Unknown)
    };
    let undone = login(dir.path(), foreign)
        .does(Command::Disable, None)
        .unwrap_err();
    assert_eq!(undone.code, "startup_foreign");
    assert!(undone.message.contains("/its/place"));
}

/// An uninstaller takes away what starts its own copy, on that very state,
/// and of anything else it does not even take the lock.
#[test]
fn a_copy_removes_no_entry_but_its_own() {
    let dir = tempfile::tempdir().unwrap();
    let kept = dir.path().join("state");
    for (definition, code) in [
        (Definition::Absent, None),
        (Definition::Stale, None),
        (Definition::Foreign, Some("startup_foreign")),
        (Definition::Unknown, Some("startup_unavailable")),
    ] {
        let state = state(definition, Registration::On, Program::Ok);
        match (login(&kept, state.clone()).removes_own(), code) {
            (Ok(done), None) => assert_eq!(
                (done.result, done.entry, done.now),
                ("unchanged", "unchanged", Seen::made(state))
            ),
            (Err(undone), Some(code)) => assert_eq!(undone.code, code),
            (other, _) => panic!("{definition:?}: {other:?}"),
        }
        assert!(!kept.exists(), "{definition:?}");
    }
    // Its own is tried, and here it fails.
    let own = state(Definition::Current, Registration::On, Program::Ok);
    let undone = login(&kept, own).removes_own().unwrap_err();
    assert_eq!(undone.code, "startup_incomplete");
}
