//! What is known of the entry, and what each command does about it. Pure:
//! a system is read and changed by its provider.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::Unsuitable;

/// The entry itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Definition {
    Absent,
    /// As this version writes it, for this copy.
    Current,
    /// Ours, for another program or in an older form.
    Stale,
    /// Somebody else's, or edited since: never changed or removed.
    Foreign,
    Unknown,
}

/// Whether the system is to start it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Registration {
    Off,
    On,
    /// The system or another tool keeps it from starting. Whether it is on
    /// beneath that is not told.
    Blocked,
    Unknown,
}

/// The program the entry names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Program {
    Ok,
    Missing,
    Unsuitable(Unsuitable),
    Unknown,
}

/// Why something is unknown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Problem {
    Unreadable,
    TimedOut,
    /// This system has nothing that Tabletist can have start it.
    NotSupported,
    /// It would start the service with other folders than this program's.
    EnvironmentDiffers,
    /// This process has an administrator's rights that Windows asked for.
    /// The entry is made and read without them.
    Elevated,
    /// It is set up, and the system does not say whether it lets it start.
    ApprovalUnknown,
    /// The command was given a folder of a test's, and looked no further.
    NotAsked,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct State {
    pub definition: Definition,
    pub registration: Registration,
    pub program: Program,
    /// The program the entry names, or would.
    pub path: Option<PathBuf>,
    pub problem: Option<Problem>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NextLogin {
    Starts,
    DoesNot,
    Unknown,
}

/// What keeps the next login from being [`NextLogin::Starts`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    NotInstalled,
    TurnedOff,
    Foreign,
    Blocked,
    ProgramMissing,
    ProgramUnsuitable,
    /// Part of it could not be read.
    Unread,
    /// [`Problem::ApprovalUnknown`].
    ApprovalUnknown,
    /// Nothing keeps it: it starts, and at boot already.
    Lingers,
}

impl State {
    /// An entry of which nothing could be read.
    pub fn unknown(problem: Problem) -> Self {
        Self {
            definition: Definition::Unknown,
            registration: Registration::Unknown,
            program: Program::Unknown,
            path: None,
            problem: Some(problem),
        }
    }

    /// Whether the service starts at the next login, and what stands in the
    /// way. What is not known is said to be so, and never to be off.
    pub fn next_login(&self) -> (NextLogin, Option<Reason>) {
        use NextLogin::{DoesNot, Starts, Unknown};
        match self.definition {
            Definition::Absent => return (DoesNot, Some(Reason::NotInstalled)),
            Definition::Foreign => return (Unknown, Some(Reason::Foreign)),
            Definition::Unknown => return (Unknown, Some(Reason::Unread)),
            Definition::Current | Definition::Stale => {}
        }
        match (self.registration, self.program) {
            (Registration::Off, _) => (DoesNot, Some(Reason::TurnedOff)),
            (Registration::Blocked, _) => (DoesNot, Some(Reason::Blocked)),
            (_, Program::Missing) => (DoesNot, Some(Reason::ProgramMissing)),
            (Registration::Unknown, _) | (_, Program::Unknown) => (Unknown, Some(Reason::Unread)),
            // The system asks less of a program than Tabletist does.
            (Registration::On, Program::Unsuitable(_)) => {
                (Unknown, Some(Reason::ProgramUnsuitable))
            }
            (Registration::On, Program::Ok) => match self.problem {
                Some(Problem::ApprovalUnknown) => (Unknown, Some(Reason::ApprovalUnknown)),
                _ => (Starts, None),
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Install,
    Enable,
    Disable,
    Uninstall,
}

/// One change to the entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step<'a> {
    /// Writes the entry for this program, turned off. One of ours that is
    /// there, and off, is replaced.
    Write(&'a Path),
    TurnOn,
    /// Also with no entry there: a link left without its unit would turn on
    /// the next one that is written.
    TurnOff,
    /// Removes an entry that is off.
    Remove,
}

/// Why a command did not do what it was asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// The entry is not the one the person was shown.
    Changed,
    Foreign,
    Blocked,
    /// It could not be read, or somebody else is changing it.
    Unavailable,
    Program(Unsuitable),
    /// Not every step was done, or the system does not show it: why, where
    /// a step said so.
    Incomplete(Option<String>),
}

/// What `command` does to an entry in `state`, for the copy at `program`:
/// the table of the design's §3. No step where there is nothing to do.
pub fn steps<'a>(
    command: Command,
    state: &State,
    program: Result<&'a Path, Unsuitable>,
) -> Result<Vec<Step<'a>>, Refused> {
    use Definition::{Absent, Current, Foreign, Stale};
    use Registration::{Blocked, Off, On};
    use Step::{Remove, TurnOff, TurnOn};
    match state.definition {
        Foreign => return Err(Refused::Foreign),
        Definition::Unknown => return Err(Refused::Unavailable),
        Absent | Current | Stale => {}
    }
    let off = state.registration == Off;
    match command {
        Command::Install => match state.definition {
            // What it would turn on by being written could not be told.
            Absent if state.registration == Registration::Unknown => Err(Refused::Unavailable),
            Absent | Stale if off => Ok(vec![written(program)?]),
            Absent => Ok(vec![TurnOff, written(program)?]),
            // One that is on, or may be, is `enable`'s to repair.
            _ => Ok(Vec::new()),
        },
        Command::Enable => {
            match state.registration {
                Blocked => return Err(Refused::Blocked),
                // What it would do could not be checked.
                Registration::Unknown => return Err(Refused::Unavailable),
                Off | On => {}
            }
            let write = written(program)?;
            if state.definition != Current {
                return Ok(match off {
                    true => vec![write, TurnOn],
                    false => vec![TurnOff, write, TurnOn],
                });
            }
            // The entry stays as it is, so what it names has to be right.
            match state.program {
                Program::Ok if off => Ok(vec![TurnOn]),
                Program::Ok => Ok(Vec::new()),
                Program::Missing => Err(Refused::Program(Unsuitable::Gone)),
                Program::Unsuitable(why) => Err(Refused::Program(why)),
                Program::Unknown => Err(Refused::Unavailable),
            }
        }
        // Neither asks anything of the program: what cannot be started can
        // still be taken away.
        Command::Disable if off => Ok(Vec::new()),
        Command::Disable => Ok(vec![TurnOff]),
        Command::Uninstall => Ok(match (state.definition, off) {
            (Absent, true) => Vec::new(),
            (Absent, false) => vec![TurnOff],
            (_, true) => vec![Remove],
            (_, false) => vec![TurnOff, Remove],
        }),
    }
}

fn written(program: Result<&Path, Unsuitable>) -> Result<Step<'_>, Refused> {
    program.map(Step::Write).map_err(Refused::Program)
}

impl Command {
    /// Whether `state`, read after its steps, is what it was to bring about.
    pub(super) fn reached(self, state: &State) -> bool {
        // What blocks it is left, and hides what is beneath.
        let off = matches!(
            state.registration,
            Registration::Off | Registration::Blocked
        );
        match self {
            Self::Install => state.definition == Definition::Current && off,
            Self::Enable => {
                state.definition == Definition::Current
                    && state.registration == Registration::On
                    && state.program == Program::Ok
            }
            Self::Disable => off,
            // Ours is gone, also where another of its name shows now. With
            // nothing there, a system that cannot be asked keeps nothing on.
            Self::Uninstall => {
                let gone = matches!(state.definition, Definition::Absent | Definition::Foreign);
                gone && state.registration != Registration::On
            }
        }
    }
}
