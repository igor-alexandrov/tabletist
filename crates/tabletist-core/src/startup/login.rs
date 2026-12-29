//! Login start as the commands and the doctor have it: the provider of this
//! system with this copy's program, what was read as one object, and the
//! words for a person.

use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::{
    Applied, Command, Definition, NextLogin, Problem, Program, Provider, Reason, Refused,
    Registration, State, Unsuitable, apply,
};
use crate::paths::AppDirs;

/// How long an inspection may take, beside whatever else is being answered.
/// A provider's own questions are bounded too, and can add up to more.
const INSPECT: Duration = Duration::from_secs(4);

/// This system's entry, and what a new one would name.
pub struct Login {
    /// None where the system has nothing for it.
    provider: Option<Box<dyn Provider>>,
    program: Result<PathBuf, Unsuitable>,
    /// Where the lock of whoever changes it is.
    state: PathBuf,
}

impl Login {
    pub fn new(
        provider: Option<Box<dyn Provider>>,
        program: Result<PathBuf, Unsuitable>,
        state: PathBuf,
    ) -> Self {
        Self {
            provider,
            program,
            state,
        }
    }

    /// The person's own. Blocks, on the system's list of users too.
    pub fn native(dirs: &AppDirs) -> Self {
        #[cfg(target_os = "linux")]
        let (provider, program): (Option<Box<dyn Provider>>, _) = (
            Some(Box::new(super::linux::Linux::native(dirs))),
            super::linux::this_program(),
        );
        #[cfg(target_os = "macos")]
        let (provider, program): (Option<Box<dyn Provider>>, _) = (
            Some(Box::new(super::macos::Mac::native(dirs))),
            super::macos::this_program(),
        );
        #[cfg(windows)]
        let (provider, program): (Option<Box<dyn Provider>>, _) = (
            Some(Box::new(super::windows::Windows::native())),
            super::windows::this_program(),
        );
        #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
        let (provider, program) = (None, Err(Unsuitable::Gone));
        Self::new(provider, program, dirs.state.clone())
    }

    /// Changes nothing.
    fn inspect(&self) -> Seen {
        let Some(provider) = &self.provider else {
            return Seen::unknown(Problem::NotSupported);
        };
        let state = provider.inspect(self.program.as_deref().ok());
        Seen::new(state, provider.lingers()).at(provider.place())
    }

    /// Does `command`, and says what came of it. `shown`: what the person
    /// decided by, of which anything else that is found is refused as
    /// `startup_changed`. A command shows nothing first, and gives none.
    /// Blocks for as long as the system takes: a change that is given up on
    /// could still come.
    pub fn does(&self, command: Command, shown: Option<&Seen>) -> Result<Done, Undone> {
        let Some(provider) = &self.provider else {
            let now = Seen::unknown(Problem::NotSupported);
            return Err(Undone::new(&Refused::Unavailable, now));
        };
        let program = self.program.as_deref().map_err(|why| *why);
        let applied = apply(
            provider.as_ref(),
            &self.state,
            command,
            program,
            shown.map(|seen| &seen.state),
        );
        let Applied {
            before,
            after,
            result,
        } = applied;
        let now = Seen::new(after, provider.lingers()).at(provider.place());
        match result {
            Err(why) => Err(Undone::new(&why, now)),
            Ok(()) => Ok(Done {
                result: match (command, before == now.state) {
                    (_, true) => "unchanged",
                    (Command::Install, _) => "installed",
                    (Command::Enable, _) => "enabled",
                    (Command::Disable, _) => "disabled",
                    (Command::Uninstall, _) => "uninstalled",
                },
                entry: match (before.definition, now.state.definition) {
                    (was, is) if was == is => "unchanged",
                    (Definition::Absent, _) => "prepared",
                    (_, Definition::Current) => "repaired",
                    _ => "removed",
                },
                now,
            }),
        }
    }

    /// Removes the entry where it starts this very program, for the
    /// uninstaller of this copy. Another copy's stays, and that is no
    /// failure. One that is not ours, or cannot be read, stays as well.
    /// Where nothing is removed, nothing is written: no lock either.
    pub fn removes_own(&self) -> Result<Done, Undone> {
        let seen = self.inspect();
        match seen.state.definition {
            Definition::Current => self.does(Command::Uninstall, Some(&seen)),
            Definition::Absent | Definition::Stale => Ok(Done {
                result: "unchanged",
                entry: "unchanged",
                now: seen,
            }),
            Definition::Foreign => Err(Undone::new(&Refused::Foreign, seen)),
            Definition::Unknown => Err(Undone::new(&Refused::Unavailable, seen)),
        }
    }
}

/// `login`'s entry as it is now, within four seconds, made and asked on a
/// thread of its own. One that never answers keeps the thread, and whoever
/// asks goes on. Changes nothing.
pub async fn inspected(login: impl FnOnce() -> Login + Send + 'static) -> Seen {
    inspected_within(login, INSPECT).await
}

/// [`inspected`] in no more than `time`.
pub async fn inspected_within(
    login: impl FnOnce() -> Login + Send + 'static,
    time: Duration,
) -> Seen {
    let (says, said) = tokio::sync::oneshot::channel();
    let asked = std::thread::Builder::new()
        .name("tabletist-startup".into())
        .spawn(move || {
            let _ = says.send(login().inspect());
        });
    if asked.is_err() {
        return Seen::unknown(Problem::Unreadable);
    }
    match tokio::time::timeout(time.min(INSPECT), said).await {
        Ok(Ok(seen)) => seen,
        // It ended without a word.
        Ok(Err(_)) => Seen::unknown(Problem::Unreadable),
        Err(_) => Seen::unknown(Problem::TimedOut),
    }
}

/// The entry as it was found: what is said of it, and what a window gives
/// back with a command, to have it done on that and nothing else.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seen {
    state: State,
    pub startup: Startup,
    /// Where the entry is, for the person to find one that is not ours.
    /// Empty where the system was not asked.
    pub place: String,
}

impl Seen {
    fn new(state: State, lingers: bool) -> Self {
        let startup = Startup::of(&state, lingers);
        Self {
            state,
            startup,
            place: String::new(),
        }
    }

    fn at(self, place: String) -> Self {
        Self { place, ..self }
    }

    /// One a test makes: no system is asked.
    #[cfg(any(test, feature = "testing"))]
    pub fn made(state: State) -> Self {
        Self::new(state, false).at("/its/place".into())
    }

    fn unknown(problem: Problem) -> Self {
        Self::new(State::unknown(problem), false)
    }
}

/// What a command did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Done {
    pub result: &'static str,
    /// What became of the entry itself, whether or not it is on.
    pub entry: &'static str,
    /// Read after it was done.
    pub now: Seen,
}

/// Why it did not: a code that stays, and words for the person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Undone {
    pub code: &'static str,
    pub message: String,
    /// What the step that failed said, where one did.
    pub why: Option<String>,
    /// What is wrong with this copy's program, where that is why.
    pub unsuitable: Option<Unsuitable>,
    /// As it was left, which may be part of the way.
    pub now: Box<Seen>,
}

impl Undone {
    fn new(why: &Refused, now: Seen) -> Self {
        let place = &now.place;
        let (code, message) = match why {
            Refused::Changed => (
                "startup_changed",
                "Start at login was changed by something else meanwhile. Nothing was changed. \
                 See `tabletist service status`, then try again."
                    .to_owned(),
            ),
            Refused::Foreign => (
                "startup_foreign",
                format!(
                    "Something that Tabletist did not write, or that was edited since, has the \
                     name of its entry, and was left alone: {place}. Remove it yourself if you \
                     do not need it, then try again."
                ),
            ),
            Refused::Blocked => ("startup_blocked", format!("{BLOCKED} Nothing was changed.")),
            Refused::Program(why) => (
                "program_unsuitable",
                format!("This tabletist cannot be started at login: {}", why.said()),
            ),
            Refused::Unavailable => match now.state.problem {
                Some(Problem::EnvironmentDiffers) => (
                    "environment_differs",
                    format!(
                        "{} Nothing was changed.",
                        Problem::EnvironmentDiffers.said()
                    ),
                ),
                problem => (
                    "startup_unavailable",
                    format!(
                        "{} Nothing was changed.",
                        problem.map_or(
                            "Start at login could not be read whole, or another Tabletist is \
                             changing it.",
                            Problem::said
                        )
                    ),
                ),
            },
            Refused::Incomplete(why) => (
                "startup_incomplete",
                format!(
                    "Not everything was done{}. `tabletist service status` says how it is now. \
                     The same command can be run again.",
                    why.as_ref().map_or(String::new(), |why| format!(": {why}"))
                ),
            ),
        };
        Self {
            code,
            message,
            why: match why {
                Refused::Incomplete(why) => why.clone(),
                _ => None,
            },
            unsuitable: match why {
                Refused::Program(why) => Some(*why),
                _ => None,
            },
            now: Box::new(now),
        }
    }
}

/// What has the service started at login, one to a system.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum System {
    SystemdUser,
    LaunchAgent,
    TaskScheduler,
}

impl System {
    /// This system's, known also where it does not answer.
    const HERE: Option<Self> = if cfg!(target_os = "linux") {
        Some(Self::SystemdUser)
    } else if cfg!(target_os = "macos") {
        Some(Self::LaunchAgent)
    } else if cfg!(windows) {
        Some(Self::TaskScheduler)
    } else {
        None
    };
}

/// What the next login will do, in a command's answer and in the doctor's
/// report. No key of it is `state`, at any depth: installers of releases
/// that are out look for `"state":"stopped"` anywhere in the text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Startup {
    /// What starts it on this system. None where nothing does.
    pub provider: Option<System>,
    pub definition: Definition,
    pub registration: Registration,
    /// `ok`, `missing`, `unsuitable` or `unknown`.
    pub program: String,
    /// Why it is unsuitable.
    #[serde(default)]
    pub unsuitable: Option<Unsuitable>,
    /// The program the entry names, or would.
    pub path: Option<String>,
    pub next_login: NextLogin,
    pub reasons: Vec<Reason>,
    pub problem: Option<Problem>,
}

impl Startup {
    fn of(state: &State, lingers: bool) -> Self {
        let (next_login, reason) = state.next_login();
        let lingers = lingers && next_login == NextLogin::Starts;
        let (program, unsuitable) = match state.program {
            Program::Ok => ("ok", None),
            Program::Missing => ("missing", None),
            Program::Unsuitable(why) => ("unsuitable", Some(why)),
            Program::Unknown => ("unknown", None),
        };
        Self {
            provider: System::HERE,
            definition: state.definition,
            registration: state.registration,
            program: program.to_owned(),
            unsuitable,
            path: state.path.as_deref().map(|path| path.display().to_string()),
            next_login,
            reasons: reason
                .into_iter()
                .chain(lingers.then_some(Reason::Lingers))
                .collect(),
            problem: state.problem,
        }
    }

    /// Of which nothing is known.
    pub fn unknown(problem: Problem) -> Self {
        Self::of(&State::unknown(problem), false)
    }

    /// Its lines in a table, each with its label.
    pub fn lines(&self) -> Vec<String> {
        let because = self.reasons.first().map(|reason| match reason {
            Reason::NotInstalled => {
                "it is not set up. `tabletist service enable` sets it up".to_owned()
            }
            Reason::TurnedOff => {
                "it is turned off. `tabletist service enable` turns it on".to_owned()
            }
            Reason::Foreign => "something that Tabletist did not write has its entry's name, and \
                                is left alone"
                .to_owned(),
            Reason::Blocked => BLOCKED.to_owned(),
            Reason::ProgramMissing => {
                "the program it names is not there any more. `tabletist service enable` names \
                 this one"
                    .to_owned()
            }
            Reason::ProgramUnsuitable => self.unsuitable.map_or(String::new(), Unsuitable::said),
            Reason::Unread | Reason::ApprovalUnknown => self
                .problem
                .unwrap_or(Problem::Unreadable)
                .said()
                .to_owned(),
            Reason::Lingers => "and at boot, since your account's services linger".to_owned(),
        });
        let next = match (self.next_login, because) {
            (NextLogin::Starts, None) => "the service starts".to_owned(),
            (NextLogin::Starts, Some(also)) => format!("the service starts, {also}"),
            (NextLogin::DoesNot, why) => format!("no: {}", why.unwrap_or_default()),
            (NextLogin::Unknown, why) => format!("not known: {}", why.unwrap_or_default()),
        };
        let mut lines = vec![format!("at login        {next}")];
        let ours = matches!(self.definition, Definition::Current | Definition::Stale);
        if let (true, Some(path)) = (ours, &self.path) {
            lines.push(format!("login program   {path}"));
        }
        if self.definition == Definition::Stale {
            lines.push(
                "login entry     of another copy or version of Tabletist. `tabletist service \
                 enable` makes it this one's"
                    .to_owned(),
            );
        }
        lines
    }
}

/// What keeps it from starting though it is set up, and whose it is to lift.
#[cfg(target_os = "macos")]
const BLOCKED: &str = "macOS keeps it from starting: allow Tabletist in System Settings › General \
                       › Login Items & Extensions.";
#[cfg(windows)]
const BLOCKED: &str = "Windows keeps it from starting: its task, or Task Scheduler's own \
                       settings, were changed. Look at it in Task Scheduler.";
#[cfg(not(any(target_os = "macos", windows)))]
const BLOCKED: &str = "systemd keeps it from starting: the unit is masked, or something changes it \
                       from outside its file. `systemctl --user status \
                       dev.tabletist.Tabletist.service` says what.";

impl Problem {
    /// What it means for the person.
    pub fn said(self) -> &'static str {
        match self {
            Self::Unreadable => "The system's own record of start at login could not be read.",
            Self::TimedOut => "The system did not say in time how start at login is set.",
            Self::NotSupported => {
                "This system, or this account, has nothing that Tabletist can have start it at \
                 login."
            }
            Self::EnvironmentDiffers => {
                "At login the service would have other folders than this program's: HOME or an \
                 XDG folder is set differently here."
            }
            Self::Elevated => {
                "This terminal runs with an administrator's rights. Use one without them: start \
                 at login is a person's own."
            }
            Self::ApprovalUnknown => {
                "The system does not say whether it lets it start. See Login Items in System \
                 Settings."
            }
            Self::NotAsked => "It was not asked for.",
        }
    }
}

impl Unsuitable {
    /// What is wrong with the program's place, and what helps.
    pub fn said(self) -> String {
        match self {
            Self::Path => {
                "its path cannot be written in the system's entry. Install Tabletist \
                           in an ordinary folder of this computer."
            }
            Self::Gone => {
                "it is not there any more, or was replaced since it started. Run the \
                           installed one."
            }
            Self::Versioned => {
                "its folder is of one version, and goes with the next. Run it by \
                                the path that stays."
            }
            Self::Build => "it is a build in a source tree. Use an installed one.",
            Self::Mounted => "it is on a mounted disk. Install Tabletist on this computer first.",
            Self::Temporary => "it is in a temporary folder. Install Tabletist first.",
            Self::Writable => {
                "somebody else may write it, or a folder it is in. Install \
                               Tabletist where only you or an administrator can."
            }
            Self::NotDesktop => "it is not Tabletist's own program. Run `tabletist` itself.",
        }
        .to_owned()
    }
}

#[cfg(test)]
mod tests;
