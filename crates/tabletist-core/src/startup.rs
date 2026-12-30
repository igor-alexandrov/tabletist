//! Whether the system starts the background service at login
//! (`docs/superpowers/specs/2026-12-28-native-service-management-design.md`).
//!
//! The system's own entry (a systemd user unit, a LaunchAgent, a scheduled
//! task) is the only record of it. Nothing here starts, stops or asks a
//! running service.
//!
//! What a command does is worked out from the [`State`] that was read
//! ([`steps`]). A system's part is a [`Provider`]: it reads that state, and
//! takes one [`Step`] at a time.

use std::path::Path;

#[cfg(target_os = "linux")]
pub mod linux;
// Its tests are over folders, so they run on Linux as well.
pub mod login;
#[cfg(any(target_os = "macos", all(test, target_os = "linux")))]
pub mod macos;
#[cfg(any(target_os = "macos", test))]
mod plist;
mod program;
mod state;
#[cfg(any(windows, test))]
mod task;
#[cfg(any(target_os = "linux", test))]
mod unit;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod unix;
// Its tests are over a stand-in, so they run everywhere.
#[cfg(any(windows, test))]
pub mod windows;

pub use program::{File, System, Unsuitable, program_for};
pub use state::{
    Command, Definition, NextLogin, Problem, Program, Reason, Refused, Registration, State, Step,
    steps,
};

/// systemd's name of the entry, for good: a later version finds it by this.
pub const UNIT: &str = "dev.tabletist.Tabletist.service";

/// The lock of whoever changes the entry: a window and a command do not
/// cross. It holds off Tabletist alone, and no tool of the system's.
const LOCK: &str = "startup.lock";

/// The entry as one system keeps it.
pub trait Provider {
    /// The entry as it is now, held against the one that would be written
    /// for `program`, where this copy has one to name. Changes nothing.
    /// What cannot be read is unknown.
    fn inspect(&self, program: Option<&Path>) -> State;

    /// Where the entry is, for the person to find one that is not ours.
    fn place(&self) -> String;

    /// Whether what starts at login starts at boot as well, with nobody
    /// there (systemd's lingering).
    fn lingers(&self) -> bool {
        false
    }

    /// Takes one step, whole or not at all, and only on an entry that is
    /// still ours. Turning off what is off is no failure. Why it could not,
    /// for the person.
    fn step(&self, step: Step<'_>) -> Result<(), String>;

    /// Has the system take up what the steps changed, once, after the last
    /// of them or the one that failed. Why it did not, for the person.
    fn finish(&self) -> Result<(), String> {
        Ok(())
    }
}

/// What came of a command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Applied {
    /// The entry before anything was done, and as it was read afterwards:
    /// also where the command was refused or got only part of the way.
    pub before: State,
    pub after: State,
    pub result: Result<(), Refused>,
}

/// Does `command`, for the copy at `program`, on the entry the person was
/// shown as `shown`; with none it is the one found now. The lock is in the
/// folder `state`. Blocks, so it runs off the interface's thread.
pub fn apply(
    provider: &(impl Provider + ?Sized),
    state: &Path,
    command: Command,
    program: Result<&Path, Unsuitable>,
    shown: Option<&State>,
) -> Applied {
    let locked = lock(state);
    let before = provider.inspect(program.ok());
    let untouched = |why| Applied {
        after: before.clone(),
        before: before.clone(),
        result: Err(why),
    };
    let Ok(_locked) = locked else {
        return untouched(Refused::Unavailable);
    };
    if shown.is_some_and(|shown| *shown != before) {
        return untouched(Refused::Changed);
    }
    let steps = match steps(command, &before, program) {
        Ok(steps) => steps,
        Err(why) => return untouched(why),
    };
    if steps.is_empty() {
        return Applied {
            after: before.clone(),
            before,
            result: Ok(()),
        };
    }
    let taken = steps.into_iter().try_for_each(|step| provider.step(step));
    let finished = provider.finish();
    let after = provider.inspect(program.ok());
    let result = match taken.and(finished) {
        Err(why) => Err(Refused::Incomplete(Some(why))),
        // Every step said it was done, and the system does not show it.
        Ok(()) if !command.reached(&after) => Err(Refused::Incomplete(None)),
        Ok(()) => Ok(()),
    };
    Applied {
        before,
        after,
        result,
    }
}

fn lock(state: &Path) -> std::io::Result<std::fs::File> {
    crate::util::create_private_dir(state)?;
    let mut options = std::fs::OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let file = options.open(state.join(LOCK))?;
    crate::ownership::lock_within_grace(&file)?;
    Ok(file)
}

#[cfg(test)]
mod tests;
