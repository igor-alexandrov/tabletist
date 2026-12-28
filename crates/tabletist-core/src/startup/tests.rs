//! The commands over an entry kept in memory, which can fail at any step:
//! no system's login is read or changed.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};

use super::*;

const HERE: &str = "/usr/bin/tabletist";
const ELSEWHERE: &str = "/old/tabletist";

const COMMANDS: [Command; 4] = [
    Command::Install,
    Command::Enable,
    Command::Disable,
    Command::Uninstall,
];

/// An entry as a system would keep it.
#[derive(Default)]
struct Kept {
    /// The program it names.
    entry: RefCell<Option<PathBuf>>,
    on: Cell<bool>,
    /// What it says of itself instead of what is kept.
    registration: Cell<Option<Registration>>,
    definition: Cell<Option<Definition>>,
    program: Cell<Option<Program>>,
    /// How many steps are done before one fails.
    fails_after: Cell<Option<usize>>,
    /// Steps say they are done, and nothing is.
    idle: Cell<bool>,
    taken: Cell<usize>,
}

impl Kept {
    fn of(entry: Option<&str>, on: bool) -> Self {
        Self {
            entry: RefCell::new(entry.map(PathBuf::from)),
            on: Cell::new(on),
            ..Self::default()
        }
    }

    /// Each entry of ours there can be, none, and what a lost one left on.
    fn each() -> impl Iterator<Item = Self> {
        [
            (None, false),
            (None, true),
            (Some(HERE), false),
            (Some(HERE), true),
            (Some(ELSEWHERE), false),
            (Some(ELSEWHERE), true),
        ]
        .into_iter()
        .map(|(entry, on)| Self::of(entry, on))
    }

    fn apply(&self, command: Command) -> Applied {
        let dir = tempfile::tempdir().unwrap();
        apply(self, dir.path(), command, Ok(Path::new(HERE)), None)
    }
}

impl Provider for Kept {
    fn inspect(&self, program: Option<&Path>) -> State {
        let entry = self.entry.borrow().clone();
        let definition = match &entry {
            None => Definition::Absent,
            Some(named) if Some(named.as_path()) == program => Definition::Current,
            Some(_) => Definition::Stale,
        };
        let registration = match self.on.get() {
            true => Registration::On,
            false => Registration::Off,
        };
        State {
            definition: self.definition.get().unwrap_or(definition),
            registration: self.registration.get().unwrap_or(registration),
            program: self.program.get().unwrap_or(Program::Ok),
            path: entry,
            problem: None,
        }
    }

    fn place(&self) -> String {
        "memory".into()
    }

    fn step(&self, step: Step<'_>) -> Result<(), String> {
        if self.fails_after.get() == Some(self.taken.get()) {
            return Err("the disk is full".into());
        }
        self.taken.set(self.taken.get() + 1);
        if self.idle.get() {
            return Ok(());
        }
        let there = self.entry.borrow().is_some();
        match step {
            Step::Write(program) => {
                assert!(!self.on.get(), "an entry that is on was written over");
                *self.entry.borrow_mut() = Some(program.to_owned());
            }
            Step::TurnOn => {
                assert!(there, "nothing to turn on");
                self.on.set(true);
            }
            Step::TurnOff => self.on.set(false),
            Step::Remove => {
                assert!(there && !self.on.get(), "an entry that is on was removed");
                *self.entry.borrow_mut() = None;
            }
        }
        Ok(())
    }
}

fn state(definition: Definition, registration: Registration) -> State {
    State {
        definition,
        registration,
        program: Program::Ok,
        path: None,
        problem: None,
    }
}

/// The table of the design's §3.
#[test]
fn each_command_does_what_the_entry_needs() {
    use Command::{Disable, Enable, Install, Uninstall};
    use Definition::{Absent, Current, Foreign, Stale};
    use Registration::{Blocked, Off, On};
    use Step::{Remove, TurnOff, TurnOn};
    let here = Path::new(HERE);
    let write = Step::Write(here);
    let unread = Registration::Unknown;
    for (command, definition, registration, expected) in [
        (Install, Absent, Off, Ok(vec![write])),
        // What was left on without its entry would turn the new one on.
        (Install, Absent, On, Ok(vec![TurnOff, write])),
        (Install, Absent, Blocked, Ok(vec![TurnOff, write])),
        (Install, Absent, unread, Err(Refused::Unavailable)),
        (Install, Current, Off, Ok(vec![])),
        (Install, Current, On, Ok(vec![])),
        (Install, Stale, Off, Ok(vec![write])),
        (Install, Stale, On, Ok(vec![])),
        (Install, Stale, Blocked, Ok(vec![])),
        (Install, Stale, unread, Ok(vec![])),
        (Enable, Absent, Off, Ok(vec![write, TurnOn])),
        (Enable, Absent, On, Ok(vec![TurnOff, write, TurnOn])),
        (Enable, Current, Off, Ok(vec![TurnOn])),
        (Enable, Current, On, Ok(vec![])),
        (Enable, Stale, Off, Ok(vec![write, TurnOn])),
        (Enable, Stale, On, Ok(vec![TurnOff, write, TurnOn])),
        (Enable, Absent, Blocked, Err(Refused::Blocked)),
        (Enable, Current, Blocked, Err(Refused::Blocked)),
        (Enable, Absent, unread, Err(Refused::Unavailable)),
        (Enable, Current, unread, Err(Refused::Unavailable)),
        (Disable, Absent, Off, Ok(vec![])),
        (Disable, Absent, On, Ok(vec![TurnOff])),
        (Disable, Current, Off, Ok(vec![])),
        (Disable, Current, On, Ok(vec![TurnOff])),
        (Disable, Stale, On, Ok(vec![TurnOff])),
        (Disable, Current, Blocked, Ok(vec![TurnOff])),
        (Disable, Current, unread, Ok(vec![TurnOff])),
        (Uninstall, Absent, Off, Ok(vec![])),
        (Uninstall, Absent, On, Ok(vec![TurnOff])),
        (Uninstall, Absent, Blocked, Ok(vec![TurnOff])),
        (Uninstall, Current, Off, Ok(vec![Remove])),
        (Uninstall, Stale, On, Ok(vec![TurnOff, Remove])),
        (Uninstall, Current, Blocked, Ok(vec![TurnOff, Remove])),
    ] {
        let state = state(definition, registration);
        let found = steps(command, &state, Ok(here));
        assert_eq!(
            found, expected,
            "{command:?} {definition:?} {registration:?}"
        );
    }
    for command in COMMANDS {
        for registration in [Off, On, Blocked, unread] {
            let of = |definition| steps(command, &state(definition, registration), Ok(here));
            assert_eq!(of(Foreign), Err(Refused::Foreign));
            assert_eq!(of(Definition::Unknown), Err(Refused::Unavailable));
        }
    }
}

/// A copy that cannot be named turns nothing on, also an entry that seems
/// right, and can turn off and remove what is there.
#[test]
fn an_unsuitable_copy_turns_nothing_on_and_can_take_an_entry_away() {
    use Definition::{Absent, Current, Stale};
    use Registration::{Off, On};
    let build = Err(Unsuitable::Build);
    let of =
        |command, definition, registration| steps(command, &state(definition, registration), build);
    let refused = Err(Refused::Program(Unsuitable::Build));
    for registration in [Off, On] {
        assert_eq!(of(Command::Install, Absent, registration), refused);
        for definition in [Absent, Current, Stale] {
            assert_eq!(of(Command::Enable, definition, registration), refused);
        }
    }
    assert_eq!(of(Command::Install, Stale, Off), refused);
    assert_eq!(of(Command::Disable, Stale, On), Ok(vec![Step::TurnOff]));
    let removed = Ok(vec![Step::TurnOff, Step::Remove]);
    assert_eq!(of(Command::Uninstall, Stale, On), removed);
}

/// An entry of ours whose program went, or that somebody else may write, is
/// not turned on or said to be, and can be taken away.
#[test]
fn an_entry_whose_program_is_not_right_is_not_enabled() {
    for (program, why) in [
        (Program::Missing, Refused::Program(Unsuitable::Gone)),
        (
            Program::Unsuitable(Unsuitable::Writable),
            Refused::Program(Unsuitable::Writable),
        ),
        (Program::Unknown, Refused::Unavailable),
    ] {
        for on in [false, true] {
            let kept = Kept::of(Some(HERE), on);
            kept.program.set(Some(program));
            assert_eq!(kept.apply(Command::Enable).result, Err(why.clone()));
            assert_eq!((kept.taken.get(), kept.on.get()), (0, on));
            assert_eq!(kept.apply(Command::Disable).result, Ok(()));
            assert_eq!(kept.apply(Command::Uninstall).result, Ok(()));
            assert!(kept.entry.borrow().is_none());
        }
        // It went while the entry was written: all steps done, and not so.
        let kept = Kept::default();
        kept.program.set(Some(program));
        let applied = kept.apply(Command::Enable);
        assert_eq!(applied.result, Err(Refused::Incomplete(None)));
    }
}

#[test]
fn the_next_login_starts_it_only_where_all_of_it_is_known_to_be_right() {
    let of = |definition, registration, program| {
        let state = State {
            program,
            ..state(definition, registration)
        };
        state.next_login()
    };
    use Definition::{Absent, Current, Foreign, Stale};
    use NextLogin::{DoesNot, Starts, Unknown};
    use Registration::{Blocked, Off, On};
    let unread = Registration::Unknown;
    for (definition, registration, program, expected) in [
        (Current, On, Program::Ok, (Starts, None)),
        (Stale, On, Program::Ok, (Starts, None)),
        (
            Absent,
            Off,
            Program::Ok,
            (DoesNot, Some(Reason::NotInstalled)),
        ),
        (
            Current,
            Off,
            Program::Ok,
            (DoesNot, Some(Reason::TurnedOff)),
        ),
        (
            Current,
            Blocked,
            Program::Ok,
            (DoesNot, Some(Reason::Blocked)),
        ),
        (
            Stale,
            On,
            Program::Missing,
            (DoesNot, Some(Reason::ProgramMissing)),
        ),
        (
            Current,
            unread,
            Program::Missing,
            (DoesNot, Some(Reason::ProgramMissing)),
        ),
        (
            Current,
            On,
            Program::Unsuitable(Unsuitable::Writable),
            (Unknown, Some(Reason::ProgramUnsuitable)),
        ),
        (
            Current,
            On,
            Program::Unknown,
            (Unknown, Some(Reason::Unread)),
        ),
        (
            Current,
            unread,
            Program::Ok,
            (Unknown, Some(Reason::Unread)),
        ),
        (Foreign, On, Program::Ok, (Unknown, Some(Reason::Foreign))),
    ] {
        let found = of(definition, registration, program);
        assert_eq!(
            found, expected,
            "{definition:?} {registration:?} {program:?}"
        );
    }
    // Nothing read is not "off".
    let nothing = State::unknown(Problem::TimedOut);
    assert_eq!(nothing.next_login(), (Unknown, Some(Reason::Unread)));
}

#[test]
fn every_command_brings_every_entry_of_ours_where_it_says() {
    for command in COMMANDS {
        for kept in Kept::each() {
            let on_before = kept.on.get();
            let applied = kept.apply(command);
            assert_eq!(applied.result, Ok(()), "{command:?} {:?}", applied.before);
            let after = (applied.after.definition, applied.after.registration);
            match command {
                // Never turned on by it. An entry that was there is not
                // turned off either; what was left without one is.
                Command::Install => {
                    let on = on_before && applied.before.path.is_some();
                    assert_eq!(kept.on.get(), on);
                }
                Command::Enable => {
                    assert_eq!(after, (Definition::Current, Registration::On));
                }
                Command::Disable => {
                    assert_eq!(applied.after.registration, Registration::Off);
                    assert_eq!(applied.after.path, applied.before.path);
                }
                Command::Uninstall => {
                    assert_eq!(after, (Definition::Absent, Registration::Off));
                }
            }
            // Again, it has nothing left to do.
            kept.taken.set(0);
            assert_eq!(kept.apply(command).result, Ok(()));
            assert_eq!(kept.taken.get(), 0, "{command:?}");
        }
    }
}

/// Wherever a command is cut off, it does not say it is done, says how the
/// entry is, and the next one puts that right.
#[test]
fn a_failure_after_any_step_is_told_and_mended() {
    let mut failures = 0;
    for command in COMMANDS {
        for done in 0..3 {
            for mends in [Command::Enable, Command::Uninstall] {
                for kept in Kept::each() {
                    kept.fails_after.set(Some(done));
                    let applied = kept.apply(command);
                    assert_eq!(applied.after, kept.inspect(Some(Path::new(HERE))));
                    if applied.result.is_err() {
                        failures += 1;
                        let why = Refused::Incomplete(Some("the disk is full".into()));
                        assert_eq!(applied.result, Err(why));
                    }
                    kept.fails_after.set(None);
                    let mended = kept.apply(mends);
                    assert_eq!(mended.result, Ok(()), "{command:?} {done} {mends:?}");
                }
            }
        }
    }
    assert!(failures > 0);
}

#[test]
fn steps_that_change_nothing_are_not_said_to_be_done() {
    for (command, entry, on) in [
        (Command::Install, None, false),
        (Command::Uninstall, None, true),
        (Command::Enable, Some(HERE), false),
        (Command::Disable, Some(HERE), true),
        (Command::Uninstall, Some(HERE), false),
    ] {
        let kept = Kept::of(entry, on);
        kept.idle.set(true);
        let applied = kept.apply(command);
        assert_eq!(
            applied.result,
            Err(Refused::Incomplete(None)),
            "{command:?}"
        );
        assert_eq!(applied.before, applied.after);
    }
}

#[test]
fn what_blocks_an_entry_is_left_and_the_entry_can_be_turned_off_beneath_it() {
    let kept = Kept::of(Some(HERE), true);
    kept.registration.set(Some(Registration::Blocked));
    assert_eq!(kept.apply(Command::Enable).result, Err(Refused::Blocked));
    assert_eq!(kept.taken.get(), 0);
    let applied = kept.apply(Command::Disable);
    assert_eq!(applied.result, Ok(()));
    assert_eq!(applied.after.registration, Registration::Blocked);
    assert!(!kept.on.get());
}

#[test]
fn an_entry_that_is_not_ours_or_not_as_shown_is_not_touched() {
    let dir = tempfile::tempdir().unwrap();
    let here = Path::new(HERE);
    for command in COMMANDS {
        for (definition, why) in [
            (Definition::Foreign, Refused::Foreign),
            (Definition::Unknown, Refused::Unavailable),
        ] {
            let kept = Kept::of(Some(HERE), true);
            kept.definition.set(Some(definition));
            assert_eq!(kept.apply(command).result, Err(why));
            assert_eq!(kept.taken.get(), 0);
        }
        // Turned on by another since the person was shown it off.
        let kept = Kept::of(Some(ELSEWHERE), false);
        let shown = kept.inspect(Some(here));
        kept.on.set(true);
        let applied = apply(&kept, dir.path(), command, Ok(here), Some(&shown));
        assert_eq!(applied.result, Err(Refused::Changed));
        assert_eq!(applied.after.registration, Registration::On);
        assert_eq!(kept.taken.get(), 0);
        let shown = applied.after;
        let applied = apply(&kept, dir.path(), command, Ok(here), Some(&shown));
        assert_eq!(applied.result, Ok(()));
    }
}

#[test]
fn one_change_waits_out_another_and_then_gives_up() {
    let dir = tempfile::tempdir().unwrap();
    let here = Ok(Path::new(HERE));
    let kept = Kept::default();
    let other = lock(dir.path()).unwrap();
    let applied = apply(&kept, dir.path(), Command::Enable, here, None);
    assert_eq!(applied.result, Err(Refused::Unavailable));
    assert_eq!(kept.taken.get(), 0);
    drop(other);
    let applied = apply(&kept, dir.path(), Command::Enable, here, None);
    assert_eq!(applied.result, Ok(()));
}
