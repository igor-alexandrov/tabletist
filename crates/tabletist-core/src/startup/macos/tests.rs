//! The entry in a folder of the test's own, with a macOS that is only a
//! word: no launchd is asked, on a Mac neither.

use std::cell::Cell;
use std::os::unix::fs::{PermissionsExt as _, symlink};

use super::*;
use crate::startup::{Applied, Command, NextLogin, Reason, Refused, apply};

/// Programs that every system has, held by root.
const HERE: &str = "/usr/bin/env";
const ELSEWHERE: &str = "/bin/sh";

const COMMANDS: [Command; 4] = [
    Command::Install,
    Command::Enable,
    Command::Disable,
    Command::Uninstall,
];

struct Place {
    dir: tempfile::TempDir,
    says: Cell<Allowed>,
}

impl Asked for &Place {
    fn allowed(&self, placed: Option<&Path>) -> Allowed {
        // It is asked about a file only where launchd would read one.
        assert!(placed.is_none_or(|placed| placed.is_file()));
        self.says.get()
    }
}

impl Place {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
            says: Cell::new(Allowed::Yes),
        }
    }

    fn mac(&self) -> Mac<&Self> {
        let user = rustix::process::geteuid().as_raw();
        let (home, state) = (self.dir.path().join("home"), self.dir.path().join("state"));
        Mac::new(&home, &state, user, self)
    }

    fn of(&self, program: &str, command: Command) -> Applied {
        let state = self.dir.path().join("state");
        apply(&self.mac(), &state, command, Ok(Path::new(program)), None)
    }

    fn does(&self, command: Command) -> Applied {
        self.of(HERE, command)
    }

    fn state(&self) -> (Definition, Registration) {
        let state = self.mac().inspect(Some(Path::new(HERE)));
        (state.definition, state.registration)
    }

    /// The two files, as they are: what each holds, or leads to.
    fn files(&self) -> [Option<Vec<u8>>; 2] {
        let mac = self.mac();
        [&mac.placed, &mac.staged].map(|path| match std::fs::read_link(path) {
            Ok(to) => Some(to.into_os_string().into_encoded_bytes()),
            Err(_) => std::fs::read(path).ok(),
        })
    }

    /// Lays a file of somebody's in one of the two places.
    fn lay(&self, path: &Path, text: &str) {
        crate::util::create_private_dir(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o644)).unwrap();
    }
}

fn ours(program: &str) -> String {
    plist::text(Path::new(program)).unwrap()
}

#[test]
fn an_agent_is_prepared_turned_on_and_off_and_taken_away() {
    let place = Place::new();
    let text = Some(ours(HERE).into_bytes());
    assert_eq!(place.state(), (Definition::Absent, Registration::Off));
    assert_eq!(place.does(Command::Install).result, Ok(()));
    assert_eq!(place.state(), (Definition::Current, Registration::Off));
    assert_eq!(place.files(), [None, text.clone()]);
    let on = place.does(Command::Enable);
    assert_eq!(
        (on.result, on.after.next_login().0),
        (Ok(()), NextLogin::Starts)
    );
    assert_eq!(place.files(), [text.clone(), None]);
    // launchd passes over a file that others may write.
    let mode = std::fs::metadata(place.mac().placed).unwrap().permissions();
    assert_eq!(mode.mode() & 0o777, 0o644);
    // Prepared again, it stays on.
    assert_eq!(place.does(Command::Install).result, Ok(()));
    assert_eq!(place.state(), (Definition::Current, Registration::On));
    assert_eq!(place.does(Command::Disable).result, Ok(()));
    assert_eq!(place.files(), [None, text]);
    assert_eq!(place.does(Command::Enable).result, Ok(()));
    assert_eq!(place.does(Command::Uninstall).result, Ok(()));
    assert_eq!(place.files(), [None, None]);
}

#[test]
fn an_agent_of_another_copy_is_repaired_and_keeps_being_off() {
    let place = Place::new();
    assert_eq!(place.of(ELSEWHERE, Command::Install).result, Ok(()));
    assert_eq!(place.state(), (Definition::Stale, Registration::Off));
    assert_eq!(place.does(Command::Install).result, Ok(()));
    assert_eq!(place.state(), (Definition::Current, Registration::Off));
    assert_eq!(place.of(ELSEWHERE, Command::Enable).result, Ok(()));
    assert_eq!(place.state(), (Definition::Stale, Registration::On));
    assert_eq!(place.does(Command::Enable).result, Ok(()));
    assert_eq!(place.files(), [Some(ours(HERE).into_bytes()), None]);
}

/// What a process ended in the middle of a step leaves: both files. The one
/// that launchd reads is what counts.
#[test]
fn what_was_left_halfway_is_put_right() {
    for (command, after) in [
        (Command::Enable, (Definition::Current, Registration::On)),
        (Command::Disable, (Definition::Current, Registration::Off)),
        (Command::Uninstall, (Definition::Absent, Registration::Off)),
    ] {
        let place = Place::new();
        place.does(Command::Enable);
        place.lay(&place.mac().staged, &ours(ELSEWHERE));
        assert_eq!(place.state(), (Definition::Current, Registration::On));
        assert_eq!(place.does(command).result, Ok(()));
        assert_eq!(place.state(), after);
    }
}

#[test]
fn nothing_of_somebody_elses_is_changed_or_followed() {
    let edited = ours(HERE).replace("Aqua", "Background");
    for placed in [true, false] {
        for what in [
            "edited",
            "a link",
            "a dead link",
            "a folder",
            "others write",
        ] {
            for command in COMMANDS {
                let place = Place::new();
                let mac = place.mac();
                let path = if placed { &mac.placed } else { &mac.staged };
                match what {
                    "edited" => place.lay(path, &edited),
                    "others write" => {
                        place.lay(path, &ours(HERE));
                        let mode = std::fs::Permissions::from_mode(0o664);
                        std::fs::set_permissions(path, mode).unwrap();
                    }
                    "a folder" => crate::util::create_private_dir(path).unwrap(),
                    link => {
                        let own = place.dir.path().join("own.plist");
                        if link == "a link" {
                            place.lay(&own, &ours(HERE));
                        }
                        crate::util::create_private_dir(path.parent().unwrap()).unwrap();
                        symlink(own, path).unwrap();
                    }
                }
                let before = place.files();
                let refused = place.does(command).result;
                assert_eq!(refused, Err(Refused::Foreign), "{what} {command:?}");
                assert_eq!(place.files(), before);
                for step in [
                    Step::Write(Path::new(HERE)),
                    Step::TurnOn,
                    Step::TurnOff,
                    Step::Remove,
                ] {
                    // Turning off touches no staged file where none is on.
                    let nothing = !placed && step == Step::TurnOff;
                    assert_eq!(mac.step(step).is_ok(), nothing, "{what} {step:?}");
                    assert_eq!(place.files(), before);
                }
            }
        }
    }
}

/// Whoever may write a folder that an agent is in can put another there.
#[test]
fn in_a_folder_that_others_may_write_nothing_is_said_or_done() {
    for placed in [true, false] {
        for command in COMMANDS {
            let place = Place::new();
            let on = if placed {
                Command::Enable
            } else {
                Command::Install
            };
            assert_eq!(place.does(on).result, Ok(()));
            let mac = place.mac();
            let path = if placed { &mac.placed } else { &mac.staged };
            let folder = path.parent().unwrap();
            let mode = |mode| {
                std::fs::set_permissions(folder, std::fs::Permissions::from_mode(mode)).unwrap();
            };
            mode(0o777);
            let before = place.files();
            let done = place.does(command);
            assert_eq!(done.result, Err(Refused::Unavailable), "{command:?}");
            assert_eq!(done.after, State::unknown(Problem::Unreadable));
            for step in [
                Step::Write(Path::new(HERE)),
                Step::TurnOn,
                Step::TurnOff,
                Step::Remove,
            ] {
                assert!(mac.step(step).is_err(), "{step:?}");
            }
            assert_eq!(place.files(), before);
            mode(0o755);
            assert_eq!(place.does(Command::Uninstall).result, Ok(()));
        }
    }
}

/// Not the folder either, where launchd's or Tabletist's own is missing.
#[test]
fn no_folder_is_made_in_one_that_others_may_write() {
    for placed in [true, false] {
        let place = Place::new();
        let mac = place.mac();
        let path = if placed { &mac.placed } else { &mac.staged };
        let folder = path.parent().unwrap();
        let above = folder.parent().unwrap();
        crate::util::create_private_dir(above).unwrap();
        std::fs::set_permissions(above, std::fs::Permissions::from_mode(0o777)).unwrap();
        for command in COMMANDS {
            assert_eq!(place.does(command).result, Err(Refused::Unavailable));
        }
        for step in [
            Step::Write(Path::new(HERE)),
            Step::TurnOn,
            Step::TurnOff,
            Step::Remove,
        ] {
            assert!(mac.step(step).is_err(), "{step:?}");
        }
        assert!(!folder.exists(), "{folder:?}");
        assert_eq!(place.files(), [None, None]);
    }
}

/// Files under other names in the folder are not looked at.
#[test]
fn only_the_agents_own_files_are_taken_away() {
    let place = Place::new();
    let other = place.mac().placed.with_file_name("com.example.plist");
    place.lay(&other, "mine");
    place.does(Command::Enable);
    place.does(Command::Uninstall);
    assert_eq!(std::fs::read(&other).unwrap(), b"mine");
    let left = std::fs::read_dir(other.parent().unwrap()).unwrap().count();
    assert_eq!(left, 1);
}

#[test]
fn what_the_person_does_not_allow_is_told_and_left() {
    let place = Place::new();
    place.does(Command::Enable);
    place.says.set(Allowed::No);
    assert_eq!(place.state(), (Definition::Current, Registration::Blocked));
    let before = place.files();
    assert_eq!(place.does(Command::Enable).result, Err(Refused::Blocked));
    assert_eq!(place.files(), before);
    assert_eq!(place.does(Command::Disable).result, Ok(()));
    assert_eq!(place.does(Command::Uninstall).result, Ok(()));
    assert_eq!(place.files(), [None, None]);
}

/// It is set up, and that is all that is said of it.
#[test]
fn an_agent_that_the_system_has_not_seen_is_on_and_not_said_to_start() {
    let place = Place::new();
    place.says.set(Allowed::Unknown);
    assert_eq!(place.does(Command::Install).after.problem, None);
    let on = place.does(Command::Enable);
    assert_eq!(on.result, Ok(()));
    assert_eq!(on.after.registration, Registration::On);
    assert_eq!(on.after.problem, Some(Problem::ApprovalUnknown));
    let unknown = (NextLogin::Unknown, Some(Reason::ApprovalUnknown));
    assert_eq!(on.after.next_login(), unknown);
}

#[test]
fn with_another_home_than_launchds_nothing_is_said_or_done() {
    let place = Place::new();
    let elsewhere = || Mac {
        problem: Some(Problem::EnvironmentDiffers),
        ..place.mac()
    };
    let state = place.dir.path().join("state");
    for command in COMMANDS {
        let done = apply(&elsewhere(), &state, command, Ok(Path::new(HERE)), None);
        assert_eq!(done.result, Err(Refused::Unavailable));
        assert_eq!(done.after, State::unknown(Problem::EnvironmentDiffers));
        assert_eq!(place.files(), [None, None]);
    }
}

#[test]
fn an_agent_whose_program_went_is_told() {
    let place = Place::new();
    let gone = place.of("/usr/bin/no-such-tabletist", Command::Enable);
    assert_eq!(gone.result, Err(Refused::Incomplete(None)));
    assert_eq!(gone.after.program, Program::Missing);
    assert_eq!(gone.after.next_login().0, NextLogin::DoesNot);
}

#[test]
fn launchctls_list_is_read_as_it_is_known_and_no_further() {
    let of = |entries: &str| disabled(&format!("\n\tdisabled services = {{\n{entries}\t}}\n"));
    let ours = |word: &str| format!("\t\t\"a.b\" => enabled\n\t\t\"{LABEL}\" => {word}\n");
    for (word, found) in [
        ("disabled", Some(true)),
        ("true", Some(true)),
        ("enabled", Some(false)),
        ("false", Some(false)),
        ("perhaps", None),
    ] {
        assert_eq!(of(&ours(word)), found, "{word}");
    }
    assert_eq!(of(""), Some(false));
    // A longer label is another agent.
    assert_eq!(of(&format!("\"{LABEL}.x\" => disabled\n")), Some(false));
    // What comes after the list is not of it.
    let after = format!(
        "disabled services = {{\n}}\nlogin item associations = {{\n\"{LABEL}\" => true\n}}"
    );
    assert_eq!(disabled(&after), Some(false));
    for unknown in [
        "",
        "Could not find domain",
        "disabled services = {\n",
        "disabled services = {\nnew words\n}\n",
    ] {
        assert_eq!(disabled(unknown), None, "{unknown}");
    }
}
