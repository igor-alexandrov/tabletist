//! The entry in a folder of the test's own, with a manager that only reads
//! it: this user's systemd is never asked.

use std::cell::{Cell, RefCell};
use std::os::unix::fs::symlink;

use super::*;
use crate::startup::unix::LONGEST;
use crate::startup::{Applied, Command as Asked, Refused, apply};

/// Programs that every Linux has, held by root.
const HERE: &str = "/usr/bin/env";
const ELSEWHERE: &str = "/bin/sh";

/// What something is, and how it is brought about.
type Case<T> = (&'static str, fn(&T));

/// A manager over the same folder.
struct Fake {
    root: PathBuf,
    environment: String,
    /// What it says of the folders it looks in.
    paths: RefCell<String>,
    masked: Cell<bool>,
    drops: Cell<bool>,
    from: RefCell<Option<PathBuf>>,
    /// Answers of its own to a question, by its first word.
    says: RefCell<Option<(&'static str, bool, &'static str)>>,
    problem: Cell<Option<Problem>>,
    reloads: Cell<usize>,
}

impl Manager for &Fake {
    fn run(&self, words: &[&str]) -> Result<Ran, Problem> {
        if let Some(problem) = self.problem.get() {
            return Err(problem);
        }
        if words == ["show", "--property=UnitPath"] {
            let said = self.paths.borrow().clone();
            return Ok(Ran { ok: true, said });
        }
        if let Some((word, ok, said)) = *self.says.borrow()
            && word == words[0]
        {
            let said = said.to_owned();
            return Ok(Ran { ok, said });
        }
        let units = self.root.join("config/systemd/user");
        let there = std::fs::symlink_metadata(units.join(UNIT)).is_ok();
        let on = units.join("default.target.wants").join(UNIT);
        let on = there && std::fs::symlink_metadata(on).is_ok();
        let (ok, said) = match words {
            ["show-environment"] => (true, self.environment.clone()),
            ["show", _, "--", UNIT] => {
                let from = self.from.borrow().clone();
                let from = from.or(there.then(|| units.join(UNIT)));
                let load = match (self.masked.get(), &from) {
                    (true, _) => "masked",
                    (false, Some(_)) => "loaded",
                    (false, None) => "not-found",
                };
                let from = from.unwrap_or_default();
                let drops = if self.drops.get() { "/etc/x.conf" } else { "" };
                let from = from.display();
                (
                    true,
                    format!("LoadState={load}\nFragmentPath={from}\nDropInPaths={drops}\n"),
                )
            }
            ["is-enabled", "--", UNIT] => match (there, on) {
                (_, true) => (true, "enabled\n".into()),
                (true, false) => (false, "disabled\n".into()),
                (false, false) => (false, "not-found\n".into()),
            },
            ["daemon-reload"] => {
                self.reloads.set(self.reloads.get() + 1);
                (true, String::new())
            }
            other => panic!("the manager was asked {other:?}"),
        };
        Ok(Ran { ok, said })
    }
}

struct Place {
    dir: tempfile::TempDir,
    fake: Fake,
}

impl Place {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_owned();
        let environment = format!(
            "HOME=/home/ann\nSECRET=hunter2\nXDG_CONFIG_HOME={0}/config\nXDG_STATE_HOME={0}/state\n",
            root.display()
        );
        let paths = format!(
            "UnitPath={0}/config/systemd/user {0}/none {0}/data/systemd/user\n",
            root.display()
        );
        let fake = Fake {
            root,
            environment,
            paths: paths.into(),
            masked: Cell::default(),
            drops: Cell::default(),
            from: RefCell::default(),
            says: RefCell::default(),
            problem: Cell::default(),
            reloads: Cell::default(),
        };
        Self { dir, fake }
    }

    fn linux(&self) -> Linux<&Fake> {
        let folders = Folders {
            config: self.dir.path().join("config"),
            state: self.dir.path().join("state"),
        };
        let user = rustix::process::geteuid().as_raw();
        Linux::new(folders, user, Some(&self.fake))
    }

    fn unit(&self) -> PathBuf {
        self.linux().unit
    }

    fn link(&self) -> PathBuf {
        self.linux().link
    }

    fn of(&self, program: &str, asked: Asked) -> Applied {
        let state = self.dir.path().join("state");
        apply(&self.linux(), &state, asked, Ok(Path::new(program)), None)
    }

    fn does(&self, asked: Asked) -> Applied {
        self.of(HERE, asked)
    }

    fn state(&self) -> (Definition, Registration) {
        let state = self.linux().inspect(Some(Path::new(HERE)));
        (state.definition, state.registration)
    }

    /// Every file and link there, and what each holds or leads to.
    fn files(&self) -> Vec<(PathBuf, Vec<u8>)> {
        fn walk(dir: &Path, found: &mut Vec<(PathBuf, Vec<u8>)>) {
            for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let path = entry.path();
                if let Ok(to) = std::fs::read_link(&path) {
                    found.push((path, to.into_os_string().into_encoded_bytes()));
                } else if path.is_dir() {
                    walk(&path, found);
                } else {
                    let text = std::fs::read(&path).unwrap();
                    found.push((path, text));
                }
            }
        }
        let mut found = Vec::new();
        walk(&self.dir.path().join("config"), &mut found);
        found.sort();
        found
    }
}

#[test]
fn an_entry_is_prepared_turned_on_and_off_and_taken_away() {
    let place = Place::new();
    assert_eq!(place.state(), (Definition::Absent, Registration::Off));
    assert_eq!(place.does(Asked::Install).result, Ok(()));
    assert_eq!(place.state(), (Definition::Current, Registration::Off));
    assert!(!place.link().exists());
    let on = place.does(Asked::Enable);
    assert_eq!(on.result, Ok(()));
    assert_eq!(on.after.program, Program::Ok);
    assert_eq!(on.after.next_login().0, crate::startup::NextLogin::Starts);
    assert_eq!(std::fs::read_link(place.link()).unwrap(), place.unit());
    // Prepared again, it stays on.
    assert_eq!(place.does(Asked::Install).result, Ok(()));
    assert_eq!(place.state(), (Definition::Current, Registration::On));
    let unit = std::fs::read(place.unit()).unwrap();
    assert_eq!(place.does(Asked::Disable).result, Ok(()));
    assert_eq!(place.state(), (Definition::Current, Registration::Off));
    assert_eq!(std::fs::read(place.unit()).unwrap(), unit);
    assert_eq!(place.does(Asked::Uninstall).result, Ok(()));
    assert_eq!(place.files(), []);
    // Once for each command that changed something, and for no other.
    assert_eq!(place.fake.reloads.get(), 4);
}

#[test]
fn an_entry_of_another_copy_is_repaired_and_keeps_being_off() {
    let place = Place::new();
    assert_eq!(place.of(ELSEWHERE, Asked::Install).result, Ok(()));
    assert_eq!(place.state(), (Definition::Stale, Registration::Off));
    assert_eq!(place.does(Asked::Install).result, Ok(()));
    assert_eq!(place.state(), (Definition::Current, Registration::Off));
    assert_eq!(place.of(ELSEWHERE, Asked::Enable).result, Ok(()));
    let repaired = place.does(Asked::Enable);
    assert_eq!(repaired.before.definition, Definition::Stale);
    assert_eq!(repaired.result, Ok(()));
    assert_eq!(place.state(), (Definition::Current, Registration::On));
}

/// What a process ended in between leaves.
#[test]
fn what_was_left_halfway_is_put_right() {
    for mends in [Asked::Enable, Asked::Uninstall] {
        // The link without its unit.
        let place = Place::new();
        place.does(Asked::Enable);
        std::fs::remove_file(place.unit()).unwrap();
        assert_eq!(place.state(), (Definition::Absent, Registration::On));
        assert_eq!(place.does(mends).result, Ok(()));
        // Preparing one does not let that link turn it on.
        let place = Place::new();
        place.does(Asked::Enable);
        std::fs::remove_file(place.unit()).unwrap();
        assert_eq!(place.does(Asked::Install).result, Ok(()));
        assert_eq!(place.state(), (Definition::Current, Registration::Off));
        assert_eq!(place.does(mends).result, Ok(()));
    }
}

#[test]
fn nothing_of_somebody_elses_is_changed_or_followed() {
    let lay: [Case<Place>; 6] = [
        ("an edited unit", |place| {
            place.does(Asked::Enable);
            let text = std::fs::read_to_string(place.unit()).unwrap();
            std::fs::write(place.unit(), text.replace("=no", "=always")).unwrap();
        }),
        ("a link to a unit just like ours", |place| {
            place.does(Asked::Install);
            let own = place.dir.path().join("config/own.service");
            std::fs::rename(place.unit(), &own).unwrap();
            symlink(own, place.unit()).unwrap();
        }),
        ("a mask", |place| {
            std::fs::create_dir_all(place.unit().parent().unwrap()).unwrap();
            symlink("/dev/null", place.unit()).unwrap();
        }),
        ("a folder", |place| {
            std::fs::create_dir_all(place.unit()).unwrap();
            std::fs::write(place.unit().join("x"), "x").unwrap();
        }),
        ("a link that starts another unit", |place| {
            place.does(Asked::Install);
            std::fs::create_dir_all(place.link().parent().unwrap()).unwrap();
            symlink("/etc/other.service", place.link()).unwrap();
        }),
        ("a file in the link's place", |place| {
            place.does(Asked::Install);
            std::fs::create_dir_all(place.link().parent().unwrap()).unwrap();
            std::fs::write(place.link(), "mine").unwrap();
        }),
    ];
    for (what, lay) in lay {
        for asked in [
            Asked::Install,
            Asked::Enable,
            Asked::Disable,
            Asked::Uninstall,
        ] {
            let place = Place::new();
            lay(&place);
            let before = place.files();
            assert_eq!(
                place.does(asked).result,
                Err(Refused::Foreign),
                "{what} {asked:?}"
            );
            assert_eq!(place.files(), before, "{what} {asked:?}");
        }
    }
}

/// It came between the look and the step.
#[test]
fn a_step_leaves_what_took_the_entrys_place_meanwhile() {
    let place = Place::new();
    let linux = place.linux();
    std::fs::create_dir_all(place.link().parent().unwrap()).unwrap();
    std::fs::write(place.unit(), "mine").unwrap();
    symlink("/etc/other.service", place.link()).unwrap();
    let before = place.files();
    for step in [
        Step::Write(Path::new(HERE)),
        Step::TurnOn,
        Step::TurnOff,
        Step::Remove,
    ] {
        assert!(linux.step(step).is_err(), "{step:?}");
    }
    assert_eq!(place.files(), before);
}

#[test]
fn only_the_entrys_own_files_are_taken_away() {
    let place = Place::new();
    place.does(Asked::Enable);
    let units = place.unit().parent().unwrap().to_owned();
    std::fs::write(units.join("other.service"), "mine").unwrap();
    symlink(
        "../other.service",
        place.link().with_file_name("other.service"),
    )
    .unwrap();
    // A person has it start with something else as well.
    let also = units.join("work.target.wants");
    std::fs::create_dir(&also).unwrap();
    symlink(place.unit(), also.join(UNIT)).unwrap();
    assert_eq!(place.does(Asked::Uninstall).result, Ok(()));
    let left: Vec<_> = place.files().into_iter().map(|(path, _)| path).collect();
    let mut expected = [
        place.link().with_file_name("other.service"),
        units.join("other.service"),
        also.join(UNIT),
    ];
    expected.sort();
    assert_eq!(left, expected);
}

/// A link that is not ours, in our folder or another of systemd's: it is
/// left, it is told where it starts the unit, and no unit is written that it
/// would turn on.
#[test]
fn a_link_of_somebody_elses_turns_nothing_on_by_surprise() {
    for dir in [
        "config/systemd/user/work.target.wants",
        // Of an XDG_DATA_HOME that the manager alone was started with.
        "data/systemd/user/default.target.wants",
        "data/systemd/user/x.target.requires",
        "data/systemd/user/x.target.upholds",
    ] {
        let lay = |place: &Place| {
            let dir = place.dir.path().join(dir);
            std::fs::create_dir_all(&dir).unwrap();
            symlink(place.unit(), dir.join(UNIT)).unwrap();
        };
        for asked in [Asked::Install, Asked::Enable] {
            for lost in [false, true] {
                let place = Place::new();
                if lost {
                    // Our own link too, left without its unit.
                    place.does(Asked::Enable);
                    std::fs::remove_file(place.unit()).unwrap();
                }
                lay(&place);
                let refused = place.does(asked);
                assert!(
                    matches!(&refused.result, Err(Refused::Incomplete(Some(why))) if why.contains(dir)),
                    "{:?}",
                    refused.result
                );
                assert_eq!(refused.after.registration, Registration::Off);
                assert!(std::fs::symlink_metadata(place.unit()).is_err());
                if !lost && dir.starts_with("data") {
                    // Not so much as a folder is made.
                    assert!(!place.dir.path().join("config").exists());
                }
            }
        }
        let place = Place::new();
        place.does(Asked::Enable);
        lay(&place);
        let off = place.does(Asked::Disable);
        assert!(std::fs::symlink_metadata(place.link()).is_err());
        assert_eq!(off.after.registration, Registration::On);
        assert_eq!(off.result, Err(Refused::Incomplete(None)));
    }
}

/// Where a link may be that cannot be seen, or systemd does not say where it
/// looks, it is not known whether the unit is off, and nothing is written.
#[test]
fn a_folder_that_cannot_be_looked_in_is_not_an_empty_one() {
    let unread = Problem::Unreadable;
    let ways: [(Case<Place>, Problem); 7] = [
        // A folder that leads to itself, which nobody can read, root neither.
        (
            ("links of a target", |place| {
                let units = place.dir.path().join("data/systemd/user");
                std::fs::create_dir_all(&units).unwrap();
                symlink("x.target.wants", units.join("x.target.wants")).unwrap();
            }),
            unread,
        ),
        (
            ("a folder of units", |place| {
                std::fs::create_dir_all(place.dir.path().join("data/systemd")).unwrap();
                symlink("user", place.dir.path().join("data/systemd/user")).unwrap();
            }),
            unread,
        ),
        (("nothing said", |place| says(place, "")), unread),
        (("none", |place| says(place, "UnitPath=\n")), unread),
        (
            ("one with a space in it", |place| {
                let known = place.fake.paths.borrow().trim_end().to_owned();
                says(place, &format!("{known} [unprintable]\n"));
            }),
            unread,
        ),
        (
            ("one that is not whole", |place| {
                let known = place.fake.paths.borrow().trim_end().to_owned();
                says(place, &format!("{known} $HOME/units\n"));
            }),
            unread,
        ),
        (
            ("not ours", |place| {
                says(place, "UnitPath=/etc/systemd/user\n");
            }),
            Problem::EnvironmentDiffers,
        ),
    ];
    for ((what, lay), problem) in ways {
        let place = Place::new();
        lay(&place);
        for asked in [Asked::Install, Asked::Enable] {
            let refused = place.does(asked);
            assert_eq!(refused.result, Err(Refused::Unavailable), "{what}");
            assert_eq!(refused.after.problem, Some(problem), "{what}");
        }
        // It came between the look and the step.
        let write = Step::Write(Path::new(HERE));
        assert!(place.linux().step(write).is_err(), "{what}");
        assert!(!place.dir.path().join("config").exists(), "{what}");
        assert_eq!(place.fake.reloads.get(), 0, "{what}");

        // One that is on is not told as off, and can be taken away.
        let place = Place::new();
        place.does(Asked::Enable);
        lay(&place);
        let state = (Definition::Current, Registration::Unknown);
        assert_eq!(place.state(), state, "{what}");
        place.does(Asked::Uninstall);
        assert_eq!(place.files(), [], "{what}");
    }
}

fn says(place: &Place, paths: &str) {
    *place.fake.paths.borrow_mut() = paths.to_owned();
}

/// The same folder by another way, as where `~/.config` is a link: ours in
/// it is no link of somebody else's.
#[test]
fn a_folder_named_twice_has_one_link_and_it_is_ours() {
    let place = Place::new();
    let root = place.dir.path();
    symlink("config", root.join("again")).unwrap();
    for first in ["config", "again"] {
        says(
            &place,
            &format!(
                "UnitPath={0}/{first}/systemd/user {0}/again/systemd/user\n",
                root.display()
            ),
        );
        // Where none is there yet, the two are not known to be one.
        std::fs::create_dir_all(place.unit().parent().unwrap()).unwrap();
        assert_eq!(place.does(Asked::Enable).result, Ok(()), "{first}");
        assert_eq!(place.state(), (Definition::Current, Registration::On));
        assert_eq!(place.does(Asked::Disable).result, Ok(()), "{first}");
        assert_eq!(place.does(Asked::Uninstall).result, Ok(()), "{first}");
    }
}

#[test]
fn an_answer_that_is_not_understood_is_not_off() {
    let on = "LoadState=loaded\nFragmentPath=\n";
    for (word, ok, said) in [
        ("is-enabled", false, ""),
        ("is-enabled", true, ""),
        ("is-enabled", false, "what?\n"),
        ("is-enabled", false, "enabled\n"),
        ("is-enabled", true, "disabled\n"),
        ("is-enabled", false, "not-found\n"),
        ("show", true, ""),
        ("show", true, on),
        (
            "show",
            false,
            "LoadState=loaded\nFragmentPath=\nDropInPaths=\n",
        ),
        ("show-environment", false, ""),
    ] {
        let place = Place::new();
        place.does(Asked::Install);
        *place.fake.says.borrow_mut() = Some((word, ok, said));
        let state = place.linux().inspect(Some(Path::new(HERE)));
        let found = (state.registration, state.problem);
        let unread = (Registration::Unknown, Some(Problem::Unreadable));
        assert_eq!(found, unread, "{word} {ok} {said}");
        assert_eq!(place.does(Asked::Enable).result, Err(Refused::Unavailable));
    }
}

/// Of a unit that is not there systemd may fail, and say little.
#[test]
fn a_unit_that_is_not_there_is_off_however_systemd_says_so() {
    for says in [
        ("show", false, "LoadState=not-found\n"),
        (
            "show",
            true,
            "LoadState=not-found\nFragmentPath=\nDropInPaths=\n",
        ),
        ("is-enabled", false, ""),
        ("is-enabled", false, "not-found\n"),
    ] {
        let place = Place::new();
        *place.fake.says.borrow_mut() = Some(says);
        let found = place.state();
        assert_eq!(found, (Definition::Absent, Registration::Off), "{says:?}");
    }
}

#[test]
fn a_change_that_systemd_did_not_take_up_is_not_done() {
    let place = Place::new();
    *place.fake.says.borrow_mut() = Some(("daemon-reload", false, ""));
    let why = Refused::Incomplete(Some("systemd did not read its files again".into()));
    for asked in [
        Asked::Install,
        Asked::Enable,
        Asked::Disable,
        Asked::Uninstall,
    ] {
        assert_eq!(place.does(asked).result, Err(why.clone()), "{asked:?}");
    }
    // Each did its part all the same.
    assert_eq!(place.files(), []);
}

#[test]
fn a_unit_with_more_after_ours_is_not_ours() {
    let ours = unit::text(Path::new(HERE)).unwrap();
    // A unit that fills all that is read, and then goes on.
    let long = format!(
        "/{}",
        "a".repeat(LONGEST as usize - ours.len() + HERE.len() - 1)
    );
    let full = unit::text(Path::new(&long)).unwrap();
    assert_eq!(full.len() as u64, LONGEST);
    for text in [format!("{ours}\n[Service]\n"), format!("{full}junk")] {
        let place = Place::new();
        std::fs::create_dir_all(place.unit().parent().unwrap()).unwrap();
        std::fs::write(place.unit(), &text).unwrap();
        assert_eq!(place.state().0, Definition::Foreign);
        assert_eq!(place.does(Asked::Uninstall).result, Err(Refused::Foreign));
        assert_eq!(std::fs::read_to_string(place.unit()).unwrap(), text);
    }
}

#[test]
fn what_systemd_has_in_the_way_is_told_and_left() {
    let ways: [Case<Fake>; 3] = [
        ("masked for this session", |fake| fake.masked.set(true)),
        ("a drop-in", |fake| fake.drops.set(true)),
        ("another file in front", |fake| {
            let other = PathBuf::from("/run/user/1/systemd/user.control").join(UNIT);
            *fake.from.borrow_mut() = Some(other);
        }),
    ];
    for (what, block) in ways {
        let place = Place::new();
        place.does(Asked::Enable);
        block(&place.fake);
        let blocked = (Definition::Current, Registration::Blocked);
        assert_eq!(place.state(), blocked, "{what}");
        assert_eq!(place.does(Asked::Enable).result, Err(Refused::Blocked));
        assert_eq!(place.does(Asked::Uninstall).result, Ok(()), "{what}");
        assert_eq!(place.files(), [], "{what}");
    }
    // One of that name in another of systemd's folders, and none of ours.
    let place = Place::new();
    *place.fake.from.borrow_mut() = Some(PathBuf::from("/etc/systemd/user").join(UNIT));
    assert_eq!(place.does(Asked::Enable).result, Err(Refused::Foreign));
    assert_eq!(place.files(), []);
}

#[test]
fn with_no_manager_to_ask_nothing_is_prepared_or_turned_on() {
    for problem in [Problem::Unreadable, Problem::TimedOut] {
        let place = Place::new();
        place.fake.problem.set(Some(problem));
        for asked in [Asked::Install, Asked::Enable] {
            let refused = place.does(asked);
            assert_eq!(refused.result, Err(Refused::Unavailable));
            assert_eq!(refused.after.problem, Some(problem));
        }
        assert_eq!(place.files(), []);
        // One that is there can be taken away, and is.
        place.fake.problem.set(None);
        place.does(Asked::Install);
        place.fake.problem.set(Some(problem));
        let refused = place.does(Asked::Enable).result;
        assert_eq!(refused, Err(Refused::Unavailable));
        assert!(!place.link().exists());
        // Though nobody can say that systemd took it up.
        let removed = place.does(Asked::Uninstall).result;
        assert!(matches!(removed, Err(Refused::Incomplete(Some(_)))));
        assert_eq!(place.files(), []);
    }
    let place = Place::new();
    let linux = Linux::<&Fake>::new(place.linux().folders, 0, None);
    let state = linux.inspect(Some(Path::new(HERE)));
    assert_eq!(state.problem, Some(Problem::NotSupported));
    assert_eq!(state.registration, Registration::Unknown);
}

#[test]
fn a_manager_with_other_folders_turns_nothing_on() {
    let mut place = Place::new();
    place.fake.environment = "HOME=/home/ann\n".into();
    let refused = place.does(Asked::Enable);
    assert_eq!(refused.result, Err(Refused::Unavailable));
    assert_eq!(refused.after.problem, Some(Problem::EnvironmentDiffers));
    assert_eq!(place.files(), []);
}

/// A manager may name no home: a program it starts goes by the account's.
/// One that names a folder nobody can understand is another matter.
#[test]
fn a_manager_with_no_home_is_held_against_the_accounts() {
    let place = Place::new();
    let root = place.dir.path();
    says(
        &place,
        &format!("UnitPath={}/.config/systemd/user\n", root.display()),
    );
    let native = |environment: &'static str| {
        *place.fake.says.borrow_mut() = Some(("show-environment", true, environment));
        let user = rustix::process::geteuid().as_raw();
        let folders = Folders {
            config: root.join(".config"),
            state: root.join(".local/state"),
        };
        let native = Linux {
            home: Some(root.to_owned()),
            ..Linux::new(folders, user, Some(&place.fake))
        };
        let state = native.inspect(Some(Path::new(HERE)));
        (state.registration, state.problem)
    };
    assert_eq!(native("PATH=/bin\n"), (Registration::Off, None));
    let differs = (Registration::Unknown, Some(Problem::EnvironmentDiffers));
    for environment in [
        "HOME=/home/ann\n",
        // As a runner of GitHub's has it: words that nothing expanded.
        "XDG_CONFIG_HOME=$'$HOME/.config'\n",
        "XDG_CONFIG_HOME=.config\n",
    ] {
        assert_eq!(native(environment), differs, "{environment}");
    }
}

#[test]
fn the_managers_folders_are_read_and_nothing_else_of_its_environment() {
    let from = |said: &str, home: Option<&str>| {
        Folders::of_manager(said, home.map(Path::new)).map(|folders| {
            let text = |path: PathBuf| path.to_str().unwrap().to_owned();
            (text(folders.config), text(folders.state))
        })
    };
    let of = |said: &str| from(said, None);
    let pair = |config: &str, state: &str| Some((config.to_owned(), state.to_owned()));
    let usual = pair("/home/ann/.config", "/home/ann/.local/state");
    assert_eq!(of("HOME=/home/ann\nPATH=/bin\n"), usual);
    // Set to nothing is not set.
    assert_eq!(
        of("HOME=/home/ann\nXDG_CONFIG_HOME=\nXDG_STATE_HOME=\n"),
        usual
    );
    // The account's home is for where none is named, and for that alone.
    for said in ["PATH=/bin\n", "HOME=\n", "HOMEPAGE=/x\n"] {
        assert_eq!(from(said, Some("/home/ann")), usual, "{said}");
    }
    assert_eq!(from("HOME=/home/ann\n", Some("/home/other")), usual);
    assert_eq!(
        of("XDG_CONFIG_HOME=$'/home/ann/my config'\nHOME=/home/ann\nXDG_STATE_HOME=/s\n"),
        pair("/home/ann/my config", "/s")
    );
    // Not understood, so not taken for the usual one.
    for said in [
        "XDG_CONFIG_HOME=$'/a\\tb'\n",
        "XDG_CONFIG_HOME=$'$HOME/.config'\n",
        "XDG_CONFIG_HOME=\"/a b\"\n",
        "XDG_STATE_HOME=here\n",
        "HOME=here\n",
        "HOME=$'/a\\tb'\n",
    ] {
        assert_eq!(from(said, Some("/home/ann")), None, "{said}");
    }
    assert_eq!(of("PATH=/bin\n"), None);
}

#[test]
fn an_entry_whose_program_went_is_told_and_not_turned_on() {
    let place = Place::new();
    let gone = "/usr/bin/no-such-tabletist";
    let applied = place.of(gone, Asked::Enable);
    // Every step was done, and the system would start nothing.
    assert_eq!(applied.result, Err(Refused::Incomplete(None)));
    let state = place.linux().inspect(Some(Path::new(HERE)));
    assert_eq!(
        (state.definition, state.program),
        (Definition::Stale, Program::Missing)
    );
    assert_eq!(state.next_login().0, crate::startup::NextLogin::DoesNot);
    assert_eq!(place.does(Asked::Enable).result, Ok(()));
}

#[test]
fn an_appimage_is_believed_only_from_the_mount_its_runtime_made() {
    let exe = Path::new("/tmp/.mount_tablet1/usr/bin/tabletist");
    let file = "/home/ann/tabletist.AppImage";
    let of = |exe: &Path, file: &str, mount: &str, mounted: bool, is: bool| {
        let (file, mount) = (Some(PathBuf::from(file)), Some(PathBuf::from(mount)));
        image(exe, file, mount, |_| mounted, |_| is)
    };
    let mount = "/tmp/.mount_tablet1";
    assert_eq!(
        of(exe, file, mount, true, true).as_deref(),
        Some(Path::new(file))
    );
    for (what, found) in [
        ("the root", of(exe, file, "/", true, true)),
        ("nothing", of(exe, file, "", true, true)),
        ("any folder", of(exe, file, "/tmp", true, true)),
        ("no mount", of(exe, file, mount, false, true)),
        ("another file", of(exe, "/bin/sh", mount, true, false)),
        (
            "in the mount itself",
            of(exe, "/tmp/.mount_tablet1/x", mount, true, true),
        ),
        (
            "a relative file",
            of(exe, "tabletist.AppImage", mount, true, true),
        ),
        (
            "an installed one",
            of(Path::new(HERE), file, mount, true, true),
        ),
        ("not set", image(exe, None, None, |_| true, |_| true)),
    ] {
        assert_eq!(found, None, "{what}");
    }
    // Then the program in the mount is what is judged.
    let user = rustix::process::geteuid().as_raw();
    assert_eq!(
        lasting(System::Linux, exe, None, user),
        Err(Unsuitable::Temporary)
    );

    let dir = tempfile::tempdir().unwrap();
    assert!(!mounted(dir.path()) && !mounted(Path::new("/")));
    assert!(mounted(Path::new("/proc")));
    let path = dir.path().join("x");
    for (head, is) in [
        (&b"\x7fELF\x02\x01\x01\x00AI\x02rest"[..], true),
        (b"\x7fELF\x02\x01\x01\x00\x00\x00\x00", false),
        (b"#!/bin/sh\nAI\x02", false),
        (b"", false),
    ] {
        std::fs::write(&path, head).unwrap();
        assert_eq!(is_image(&path), is, "{head:?}");
    }
}
