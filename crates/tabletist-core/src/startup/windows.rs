//! The entry on Windows: a scheduled task, which starts the service when the
//! person logs on. Task Scheduler keeps it, turned on or off.
//!
//! It is asked and told through its own interface. Nothing here runs a
//! task or stops one, and turning a task off or deleting it leaves what it
//! started running.

use std::path::Path;
use std::time::Duration;

use super::{Definition, Problem, Program, Provider, Registration, State, Step, task};

/// A change to the task of one name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// The task as text, in the place of the one that is there.
    Register(String),
    Turn(bool),
    Delete,
}

/// Task Scheduler, asked about one task.
pub trait Scheduler {
    /// The task as text, where there is one.
    fn task(&self) -> Result<Option<String>, Problem>;

    /// Makes the change where the task is still as it was `seen`, and comes
    /// back only when nothing of it is still to come. Why it did not, or is
    /// not known to have, for the person.
    fn change(&self, seen: Option<&str>, change: Change) -> Result<(), String>;

    /// The name the scheduler has for this process's user, with its computer
    /// or domain. Of nobody else, and of nothing a task says.
    fn account(&self) -> Result<String, Problem>;

    /// The program at a path, as it is now.
    fn program(&self, path: &Path) -> Program;
}

/// The task's name, for good: a later version finds it by this. The user's
/// SID follows it, since every user's tasks are in one folder.
const NAME: &str = "dev.tabletist.Tabletist.service";

pub struct Windows<S> {
    /// The person's SID.
    user: String,
    scheduler: S,
    /// What keeps the entry from being told at all.
    problem: Option<Problem>,
}

impl<S: Scheduler> Windows<S> {
    pub fn new(user: String, scheduler: S) -> Self {
        Self {
            user,
            scheduler,
            problem: None,
        }
    }

    /// What it asks: for the native test, which changes the task beside it.
    pub fn scheduler(&self) -> &S {
        &self.scheduler
    }

    /// The task there is, and what it is where it is ours.
    fn found(&self) -> Result<Option<(String, Option<task::Task>)>, Problem> {
        let Some(xml) = self.scheduler.task()? else {
            return Ok(None);
        };
        let ours = task::read(&xml, &self.user, || self.scheduler.account())?;
        Ok(Some((xml, ours)))
    }

    fn take(&self, step: Step<'_>) -> Result<(), String> {
        let foreign = || "the task was changed by something else meanwhile".to_owned();
        let found = self.found();
        let found = found.map_err(|_| "Windows does not tell of the task".to_owned())?;
        let (seen, on) = match found {
            None => (None, None),
            Some((xml, ours)) => (Some(xml), Some(ours.ok_or_else(foreign)?.on)),
        };
        let change = match (step, on) {
            (Step::Write(program), None | Some(false)) => {
                let text = task::text(program, &self.user);
                Change::Register(text.ok_or("Task Scheduler takes no such path")?)
            }
            (Step::TurnOn, Some(false)) => Change::Turn(true),
            (Step::TurnOff, Some(true)) => Change::Turn(false),
            (Step::TurnOff, None | Some(false)) => return Ok(()),
            (Step::Remove, Some(false)) => Change::Delete,
            _ => return Err(foreign()),
        };
        self.scheduler.change(seen.as_deref(), change)
    }
}

impl<S: Scheduler> Provider for Windows<S> {
    fn place(&self) -> String {
        format!("{NAME}.{} in Task Scheduler", self.user)
    }

    fn inspect(&self, program: Option<&Path>) -> State {
        let read = match self.problem {
            Some(problem) => Err(problem),
            None => self.found(),
        };
        let found = match read {
            Err(problem) => return State::unknown(problem),
            Ok(found) => found.map(|(_, ours)| ours),
        };
        let (definition, registration, named) = match found {
            None => (
                Definition::Absent,
                Registration::Off,
                program.map(Path::to_owned),
            ),
            Some(None) => (Definition::Foreign, Registration::Unknown, None),
            Some(Some(task)) => (
                match program.is_some_and(|program| same(program, &task.program)) {
                    true => Definition::Current,
                    false => Definition::Stale,
                },
                match task.on {
                    true => Registration::On,
                    false => Registration::Off,
                },
                Some(task.program),
            ),
        };
        State {
            definition,
            registration,
            program: named
                .as_deref()
                .map_or(Program::Unknown, |named| self.scheduler.program(named)),
            path: named,
            problem: None,
        }
    }

    fn step(&self, step: Step<'_>) -> Result<(), String> {
        self.take(step)
    }
}

/// Whether two paths are one to Windows, but for letters outside ASCII.
fn same(one: &Path, other: &Path) -> bool {
    one.as_os_str().eq_ignore_ascii_case(other.as_os_str())
}

/// Does `work` on a thread of its own, for `time` at most: only what changes
/// nothing, since it goes on where it took longer.
fn within<T: Send + 'static>(
    time: Duration,
    work: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    let (says, said) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = says.send(work());
    });
    said.recv_timeout(time).ok()
}

/// Does `work` on a thread of its own to its end, however long it takes.
/// The caller holds the lock of the entry: a change given up on could still
/// come, over a newer one. `None` where the thread was lost.
fn finished<T: Send>(work: impl FnOnce() -> T + Send) -> Option<T> {
    std::thread::scope(|scope| scope.spawn(work).join().ok())
}

#[cfg(windows)]
pub use native::{TaskScheduler, this_program};

#[cfg(windows)]
mod native {
    use std::path::PathBuf;

    use tabletist_runtime::standalone::sid::{self, Sid};
    use tabletist_runtime::standalone::{trust, user};
    use winsafe::prelude::*;
    use winsafe::{HrResult, IRegisteredTask, ITaskFolder, ITaskService, co};

    use super::super::{File, System, Unsuitable, program_for};
    use super::{
        Change, Duration, NAME, Path, Problem, Program, Scheduler, Windows, finished, within,
    };

    /// How long Task Scheduler may take to tell of the task.
    const TIME: Duration = Duration::from_secs(5);

    /// This user's task in the computer's own Task Scheduler.
    pub struct TaskScheduler {
        name: String,
        user: Option<Sid>,
    }

    impl Windows<TaskScheduler> {
        /// This user's own.
        pub fn native() -> Self {
            let user = user::current().ok().map(|user| user.sid);
            let text = user.map_or(String::new(), |user| user.to_string());
            let problem = match user::raised() {
                // A task made now may not be the person's own to change
                // later, or is that of an administrator who helped out.
                Some(true) => Some(Problem::Elevated),
                // The system's own accounts never log on.
                Some(false) if sid::allowed(std::slice::from_ref(&text)).is_err() => {
                    Some(Problem::NotSupported)
                }
                Some(false) => None,
                None => Some(Problem::Unreadable),
            };
            let name = format!("{NAME}.{text}");
            Self {
                problem,
                ..Self::new(text, TaskScheduler { name, user })
            }
        }
    }

    /// Does `ask` with Task Scheduler and its folder. For a thread of its
    /// own, whose COM is as it is set here.
    fn with<T>(ask: impl FnOnce(&ITaskService, &ITaskFolder) -> HrResult<T>) -> HrResult<T> {
        // Dropped last, after everything that needs it.
        let _com = winsafe::CoInitializeEx(co::COINIT::MULTITHREADED)?;
        let service = winsafe::CoCreateInstance::<ITaskService>(
            &co::CLSID::TaskScheduler,
            None::<&winsafe::IUnknown>,
            co::CLSCTX::INPROC_SERVER,
        )?;
        service.Connect(None, None, None, None)?;
        let folder = service.GetFolder("\\")?;
        ask(&service, &folder)
    }

    /// The task `name`; `None` where there is none.
    fn registered(folder: &ITaskFolder, name: &str) -> HrResult<Option<IRegisteredTask>> {
        match folder.GetTask(name) {
            Ok(task) => Ok(Some(task)),
            Err(why) if why == co::ERROR::FILE_NOT_FOUND.to_hresult() => Ok(None),
            Err(why) => Err(why),
        }
    }

    /// Its text.
    fn text(folder: &ITaskFolder, name: &str) -> HrResult<Option<String>> {
        registered(folder, name)?
            .map(|task| task.get_Xml())
            .transpose()
    }

    /// `false` where the task is no longer as it was `seen`, which is asked
    /// last before the change, with nothing left to prepare. Task Scheduler
    /// has no change that depends on what the task is, so one that another
    /// program makes between this look and the change is lost with it. Two
    /// of Tabletist's never cross: the caller holds the entry's lock.
    fn changed(
        service: &ITaskService,
        folder: &ITaskFolder,
        name: &str,
        seen: Option<&str>,
        change: Change,
    ) -> HrResult<bool> {
        match change {
            Change::Register(xml) => {
                let task = service.NewTask()?;
                task.put_XmlText(&xml)?;
                // One that came or went since is not written over.
                let how = match seen {
                    None => co::TASK_CREATION::CREATE,
                    Some(_) => co::TASK_CREATION::UPDATE,
                };
                let as_who = co::TASK_LOGON::INTERACTIVE_TOKEN;
                if text(folder, name)?.as_deref() != seen {
                    return Ok(false);
                }
                folder.RegisterTaskDefinition(Some(name), &task, how, None, None, as_who, None)?;
            }
            Change::Turn(on) => {
                // The one that is turned is the one that was looked at.
                let Some(task) = registered(folder, name)? else {
                    return Ok(false);
                };
                if Some(task.get_Xml()?.as_str()) != seen {
                    return Ok(false);
                }
                task.put_Enabled(on)?;
            }
            Change::Delete => {
                if text(folder, name)?.as_deref() != seen {
                    return Ok(false);
                }
                folder.DeleteTask(name)?;
            }
        }
        Ok(true)
    }

    impl Scheduler for TaskScheduler {
        fn task(&self) -> Result<Option<String>, Problem> {
            let name = self.name.clone();
            match within(TIME, move || with(|_, folder| text(folder, &name))) {
                Some(read) => read.map_err(|_| Problem::Unreadable),
                None => Err(Problem::TimedOut),
            }
        }

        fn change(&self, seen: Option<&str>, change: Change) -> Result<(), String> {
            let work =
                || with(|service, folder| changed(service, folder, &self.name, seen, change));
            match finished(work) {
                Some(Ok(true)) => Ok(()),
                Some(Ok(false)) => Err("the task was changed by something else meanwhile".into()),
                Some(Err(why)) => Err(format!(
                    "Task Scheduler answered with an error ({:#010x})",
                    why.raw()
                )),
                None => Err("it is not known whether the task was changed".into()),
            }
        }

        fn account(&self) -> Result<String, Problem> {
            // Its own word for who asks, over the connection that a reading
            // has anyway. Not `LookupAccountSid`, which asks a domain's
            // controller: this is read by `doctor` too.
            let ask = || {
                with(|service, _| {
                    Ok((service.get_ConnectedDomain()?, service.get_ConnectedUser()?))
                })
            };
            match within(TIME, ask) {
                Some(Ok((domain, user))) if !domain.is_empty() && !user.is_empty() => {
                    Ok(format!("{domain}\\{user}"))
                }
                Some(_) => Err(Problem::Unreadable),
                None => Err(Problem::TimedOut),
            }
        }

        fn program(&self, path: &Path) -> Program {
            match lasting(path, self.user) {
                Ok(there) if there == path => Program::Ok,
                Err(Unsuitable::Gone) => Program::Missing,
                Err(why) => Program::Unsuitable(why),
                Ok(_) => Program::Unknown,
            }
        }
    }

    fn lasting(exe: &Path, user: Option<Sid>) -> Result<PathBuf, Unsuitable> {
        // `held_by` refuses it too, and could not say why.
        if trust::through_link(exe) {
            return Err(Unsuitable::Path);
        }
        program_for(
            System::Windows,
            exe,
            None,
            |_| false,
            |path| {
                let about = std::fs::metadata(path).ok()?;
                Some(File {
                    regular: about.is_file(),
                    others_write: !user.is_some_and(|user| trust::held_by(user, path)),
                })
            },
        )
    }

    /// The path an entry of this program names.
    pub fn this_program() -> Result<PathBuf, Unsuitable> {
        let exe = std::env::current_exe().map_err(|_| Unsuitable::Gone)?;
        lasting(&exe, user::current().ok().map(|user| user.sid))
    }
}

#[cfg(test)]
mod tests;
