//! The entry with a scheduler that is only a word: no task is made, on
//! Windows neither.

use std::cell::{Cell, RefCell};
use std::sync::{Mutex, mpsc};

use super::*;
use crate::startup::{Applied, Command, NextLogin, Refused, apply};

const ANN: &str = "S-1-5-21-1-2-3-1001";
const HERE: &str = r"C:\Apps\Tabletist\tabletist.exe";
const ELSEWHERE: &str = r"D:\Old\tabletist.exe";

struct Place {
    dir: tempfile::TempDir,
    task: RefCell<Option<String>>,
    /// Each change that was made.
    made: RefCell<Vec<Change>>,
    fails: Cell<bool>,
    silent: Cell<bool>,
    /// The user's name, where Windows says it.
    account: Cell<Option<&'static str>>,
}

impl Scheduler for &Place {
    fn task(&self) -> Result<Option<String>, Problem> {
        match self.silent.get() {
            true => Err(Problem::TimedOut),
            false => Ok(self.task.borrow().clone()),
        }
    }

    fn change(&self, seen: Option<&str>, change: Change) -> Result<(), String> {
        assert_eq!(seen, self.task.borrow().as_deref());
        if self.fails.get() {
            return Err("no".to_owned());
        }
        let was = self.task.take();
        *self.task.borrow_mut() = match &change {
            Change::Register(text) => Some(text.clone()),
            Change::Turn(on) => was.map(|text| turned(&text, *on)),
            Change::Delete => None,
        };
        self.made.borrow_mut().push(change);
        Ok(())
    }

    fn account(&self) -> Result<String, Problem> {
        let said = self.account.get().ok_or(Problem::TimedOut);
        said.map(str::to_owned)
    }

    fn program(&self, _: &Path) -> Program {
        Program::Ok
    }
}

/// The task turned on or off: its trigger stays on either way.
fn turned(text: &str, on: bool) -> String {
    let (before, settings) = text.split_once("<Settings>").unwrap();
    let is = |on: bool| format!("<Enabled>{on}</Enabled>");
    format!("{before}<Settings>{}", settings.replace(&is(!on), &is(on)))
}

fn ours(program: &str, on: bool) -> String {
    turned(&task::text(Path::new(program), ANN).unwrap(), on)
}

impl Place {
    fn with(task: Option<String>) -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
            task: RefCell::new(task),
            made: RefCell::default(),
            fails: Cell::new(false),
            silent: Cell::new(false),
            account: Cell::new(None),
        }
    }

    fn does(&self, command: Command) -> Applied {
        let windows = Windows::new(ANN.to_owned(), self);
        let program = Ok(Path::new(HERE));
        apply(&windows, self.dir.path(), command, program, None)
    }

    fn state(&self) -> (Definition, Registration) {
        let state = Windows::new(ANN.to_owned(), self).inspect(Some(Path::new(HERE)));
        (state.definition, state.registration)
    }
}

const COMMANDS: [Command; 4] = [
    Command::Install,
    Command::Enable,
    Command::Disable,
    Command::Uninstall,
];

#[test]
fn a_task_is_prepared_turned_on_and_off_and_taken_away() {
    let place = Place::with(None);
    assert_eq!(place.state(), (Definition::Absent, Registration::Off));
    assert_eq!(place.does(Command::Install).result, Ok(()));
    assert_eq!(place.state(), (Definition::Current, Registration::Off));
    let on = place.does(Command::Enable);
    assert_eq!(
        (on.result, on.after.next_login().0),
        (Ok(()), NextLogin::Starts)
    );
    assert_eq!(place.does(Command::Install).result, Ok(()));
    assert_eq!(place.state(), (Definition::Current, Registration::On));
    assert_eq!(place.does(Command::Disable).result, Ok(()));
    assert_eq!(place.does(Command::Uninstall).result, Ok(()));
    assert_eq!(place.state(), (Definition::Absent, Registration::Off));
    let made = place.made.take();
    let registered = Change::Register(ours(HERE, false));
    let (on, off) = (Change::Turn(true), Change::Turn(false));
    assert_eq!(made, [registered, on, off, Change::Delete]);
}

#[test]
fn a_task_of_another_copy_is_repaired_and_keeps_being_off() {
    let place = Place::with(Some(ours(ELSEWHERE, false)));
    assert_eq!(place.state(), (Definition::Stale, Registration::Off));
    assert_eq!(place.does(Command::Install).result, Ok(()));
    assert_eq!(place.task.take(), Some(ours(HERE, false)));
    // One that is on is off while it is written.
    let place = Place::with(Some(ours(ELSEWHERE, true)));
    assert_eq!(place.does(Command::Enable).result, Ok(()));
    let steps = [
        Change::Turn(false),
        Change::Register(ours(HERE, false)),
        Change::Turn(true),
    ];
    assert_eq!(place.made.take(), steps);
    // Windows tells no case apart.
    let place = Place::with(Some(ours(&HERE.to_uppercase(), true)));
    assert_eq!(place.state(), (Definition::Current, Registration::On));
}

#[test]
fn nothing_is_done_to_a_task_that_is_not_wholly_ours() {
    let action = "<Exec><Command>calc.exe</Command></Exec></Actions>";
    for task in [
        ours(HERE, true).replace("</Actions>", action),
        ours(HERE, false).replace("LeastPrivilege", "HighestAvailable"),
        ours(HERE, false).replace(ANN, "S-1-5-21-1-2-3-1002"),
        "not a task".to_owned(),
    ] {
        let place = Place::with(Some(task));
        for command in COMMANDS {
            assert_eq!(place.does(command).result, Err(Refused::Foreign));
        }
        let windows = Windows::new(ANN.to_owned(), &place);
        for step in [
            Step::Write(Path::new(HERE)),
            Step::TurnOn,
            Step::TurnOff,
            Step::Remove,
        ] {
            assert!(windows.step(step).is_err());
        }
        assert_eq!(place.made.take(), []);
    }
}

/// Windows gives the trigger's user back by name. The entry is ours all the
/// same, and everything can be done with it.
#[test]
fn a_task_that_windows_wrote_by_name_is_handled_as_ours() {
    let named = |on| ours(HERE, on).replacen(ANN, r"ANNS-PC\ann", 1);
    let place = Place::with(Some(named(false)));
    place.account.set(Some(r"ANNS-PC\ann"));
    assert_eq!(place.state(), (Definition::Current, Registration::Off));
    assert_eq!(place.does(Command::Install).result, Ok(()));
    assert_eq!(place.does(Command::Enable).result, Ok(()));
    assert_eq!(place.task.borrow().as_deref(), Some(&*named(true)));
    assert_eq!(place.does(Command::Disable).result, Ok(()));
    assert_eq!(place.does(Command::Uninstall).result, Ok(()));
    let steps = [Change::Turn(true), Change::Turn(false), Change::Delete];
    assert_eq!(place.made.take(), steps);
    // Another user of this computer, and a name that Windows does not say:
    // nothing is touched, and only the first is somebody else's.
    let left = (Definition::Foreign, Refused::Foreign);
    let untold = (Definition::Unknown, Refused::Unavailable);
    for (account, (definition, why)) in [(Some(r"ANNS-PC\bob"), left), (None, untold)] {
        let place = Place::with(Some(named(true)));
        place.account.set(account);
        assert_eq!(place.state(), (definition, Registration::Unknown));
        for command in COMMANDS {
            assert_eq!(place.does(command).result, Err(why.clone()));
        }
        let windows = Windows::new(ANN.to_owned(), &place);
        assert!(windows.step(Step::TurnOff).is_err());
        assert_eq!(place.made.take(), []);
    }
}

/// A step is taken only from where it belongs, whatever was read before.
#[test]
fn a_task_that_is_on_is_neither_written_over_nor_removed() {
    let place = Place::with(Some(ours(HERE, true)));
    let windows = Windows::new(ANN.to_owned(), &place);
    assert!(windows.step(Step::Write(Path::new(HERE))).is_err());
    assert!(windows.step(Step::Remove).is_err());
    assert_eq!(place.made.take(), []);
}

#[test]
fn what_is_not_told_is_unknown_and_nothing_is_changed() {
    let place = Place::with(None);
    place.silent.set(true);
    for command in COMMANDS {
        let done = place.does(command);
        assert_eq!(done.result, Err(Refused::Unavailable));
        assert_eq!(done.after, State::unknown(Problem::TimedOut));
    }
    place.silent.set(false);
    let raised = Windows {
        problem: Some(Problem::Elevated),
        ..Windows::new(ANN.to_owned(), &place)
    };
    let program = Ok(Path::new(HERE));
    let done = apply(&raised, place.dir.path(), Command::Enable, program, None);
    assert_eq!(done.result, Err(Refused::Unavailable));
    assert_eq!(place.made.take(), []);
}

#[test]
fn a_change_that_is_refused_is_told_with_what_is_there() {
    let place = Place::with(Some(ours(HERE, true)));
    place.fails.set(true);
    let done = place.does(Command::Disable);
    let why = Refused::Incomplete(Some("no".to_owned()));
    assert_eq!(done.result, Err(why));
    assert_eq!(done.after.registration, Registration::On);
}

/// Only a reading is given up on. A change is waited for past any time that
/// a reading has.
#[test]
fn a_reading_has_a_limit_and_a_change_has_none() {
    let (time, longer) = (Duration::from_millis(20), Duration::from_millis(200));
    let slow = move || {
        std::thread::sleep(longer);
        7
    };
    assert_eq!(within(time, slow), None);
    assert_eq!(finished(slow), Some(7));
    assert_eq!(within(Duration::from_secs(30), || 7), Some(7));
    // One that was lost is not taken for one that was made.
    assert_eq!(
        finished(|| -> u8 { panic!("lost, as the test wants") }),
        None
    );
}

/// A scheduler whose next change waits until it is let go.
struct Slow {
    task: Mutex<Option<String>>,
    gate: Mutex<Option<(mpsc::Sender<()>, mpsc::Receiver<()>)>>,
}

impl Scheduler for &Slow {
    fn task(&self) -> Result<Option<String>, Problem> {
        Ok(self.task.lock().unwrap().clone())
    }

    fn change(&self, seen: Option<&str>, change: Change) -> Result<(), String> {
        let gate = self.gate.lock().unwrap().take();
        let made = finished(|| {
            if let Some((begun, go)) = gate {
                begun.send(()).unwrap();
                go.recv().unwrap();
            }
            let mut task = self.task.lock().unwrap();
            assert_eq!(seen, task.as_deref());
            let Change::Turn(on) = change else {
                panic!("only turned here");
            };
            *task = task.take().map(|text| turned(&text, on));
        });
        made.ok_or_else(|| "lost".to_owned())
    }

    fn account(&self) -> Result<String, Problem> {
        panic!("a name was asked for")
    }

    fn program(&self, _: &Path) -> Program {
        Program::Ok
    }
}

/// While one change is under way nobody makes another, and it cannot come
/// after a newer one.
#[test]
fn a_slow_enable_never_undoes_a_newer_disable() {
    let dir = tempfile::tempdir().unwrap();
    let (begun, begins) = mpsc::channel();
    let (go, waits) = mpsc::channel();
    let slow = Slow {
        task: Mutex::new(Some(ours(HERE, false))),
        gate: Mutex::new(Some((begun, waits))),
    };
    let does = |command| {
        let windows = Windows::new(ANN.to_owned(), &slow);
        apply(&windows, dir.path(), command, Ok(Path::new(HERE)), None)
    };
    std::thread::scope(|scope| {
        let enable = scope.spawn(|| does(Command::Enable));
        begins.recv().unwrap();
        // It is refused and not put off: nothing of it comes later.
        assert_eq!(does(Command::Disable).result, Err(Refused::Unavailable));
        assert!(!enable.is_finished());
        go.send(()).unwrap();
        let enabled = enable.join().unwrap();
        assert_eq!(enabled.result, Ok(()));
        assert_eq!(enabled.after.registration, Registration::On);
    });
    let disabled = does(Command::Disable);
    assert_eq!(disabled.result, Ok(()));
    assert_eq!(disabled.after.registration, Registration::Off);
}

/// A change whose outcome is lost is told as that, with what is there now.
#[test]
fn an_unknown_outcome_is_not_a_success() {
    struct Lost(Mutex<bool>);
    impl Scheduler for &Lost {
        fn task(&self) -> Result<Option<String>, Problem> {
            match *self.0.lock().unwrap() {
                true => Err(Problem::TimedOut),
                false => Ok(Some(ours(HERE, false))),
            }
        }

        fn change(&self, _: Option<&str>, _: Change) -> Result<(), String> {
            *self.0.lock().unwrap() = true;
            Err("not known".to_owned())
        }

        fn account(&self) -> Result<String, Problem> {
            panic!("a name was asked for")
        }

        fn program(&self, _: &Path) -> Program {
            Program::Ok
        }
    }
    let (dir, lost) = (tempfile::tempdir().unwrap(), Lost(Mutex::new(false)));
    let windows = Windows::new(ANN.to_owned(), &lost);
    let program = Ok(Path::new(HERE));
    let done = apply(&windows, dir.path(), Command::Enable, program, None);
    let why = Refused::Incomplete(Some("not known".to_owned()));
    assert_eq!(done.result, Err(why));
    assert_eq!(done.after, State::unknown(Problem::TimedOut));
}
