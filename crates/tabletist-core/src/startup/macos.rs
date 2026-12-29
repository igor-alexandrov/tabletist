//! The entry on macOS: a LaunchAgent, which launchd takes up at a login
//! where it is in `~/Library/LaunchAgents`. Turned off it is kept in
//! Tabletist's own folder, where launchd does not look.
//!
//! launchd is asked what is in the way, and told nothing: `bootstrap` would
//! start the service at once, and `bootout` would end one that runs. It lets
//! go of an agent whose file is gone at the logout.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use super::unix::{Found, exposed, followed, foreign, judged, own_text, put};
use super::{Definition, Problem, Program, Provider, Registration, State, Step, System, plist};

/// The agent's label, and its file's name without `.plist`, for good: a
/// later version finds it by this.
const LABEL: &str = "dev.tabletist.Tabletist.service";

/// What the person, or something of theirs, has said about the agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Allowed {
    Yes,
    /// Turned off in Login Items, or with `launchctl disable`.
    No,
    /// The system does not say, as of an agent it has not seen yet.
    Unknown,
}

/// What macOS says of the agent whose file is at a path, where one is.
/// Changes nothing.
pub trait Asked {
    fn allowed(&self, placed: Option<&Path>) -> Allowed;
}

pub struct Mac<A> {
    /// Where launchd reads it.
    placed: PathBuf,
    /// Where it is while it is off.
    staged: PathBuf,
    user: u32,
    asked: A,
    /// What keeps the entry from being told at all.
    problem: Option<Problem>,
}

impl<A: Asked> Mac<A> {
    pub fn new(home: &Path, state: &Path, user: u32, asked: A) -> Self {
        let file = format!("{LABEL}.plist");
        Self {
            placed: home.join("Library/LaunchAgents").join(&file),
            staged: state.join("startup").join(&file),
            user,
            asked,
            problem: None,
        }
    }

    /// The agent at `path`. In a folder that others may write it is not
    /// known whose it will be, and none is put there.
    fn agent(&self, path: &Path) -> std::io::Result<Found<PathBuf>> {
        kept(crate::util::directory_of(path), self.user)?;
        Ok(match own_text(path, self.user)? {
            Found::Nothing => Found::Nothing,
            Found::Foreign => Found::Foreign,
            Found::Ours(text) => plist::program(&text).map_or(Found::Foreign, Found::Ours),
        })
    }

    /// Puts the agent of `program` at `path`: in the place of one of ours
    /// only where it `replaces`, and never of another's.
    fn put(&self, path: &Path, program: &Path, replaces: bool) -> std::io::Result<()> {
        let text = plist::text(program).ok_or(ErrorKind::InvalidInput)?;
        put(path, &text, 0o644, || match self.agent(path)? {
            Found::Nothing => Ok(false),
            Found::Ours(_) if replaces => Ok(true),
            Found::Ours(_) | Found::Foreign => Err(foreign()),
        })
    }

    /// Removes the agent at `path` where it is still that of `program`. By
    /// its name: one that another program puts there after this look goes.
    fn remove(&self, path: &Path, program: &Path) -> std::io::Result<()> {
        match self.agent(path)? {
            Found::Ours(there) if there == program => std::fs::remove_file(path),
            _ => Err(foreign()),
        }
    }

    fn take(&self, step: Step<'_>) -> std::io::Result<()> {
        use Found::{Nothing, Ours};
        match (step, self.agent(&self.placed)?, self.agent(&self.staged)?) {
            (Step::Write(program), Nothing, _) => self.put(&self.staged, program, true),
            // The same text again, and the first removed after it: ended in
            // between, the one that launchd reads is what counts.
            (Step::TurnOn, Nothing, Ours(program)) => {
                self.put(&self.placed, &program, false)?;
                self.remove(&self.staged, &program)
            }
            (Step::TurnOff, Ours(program), _) => {
                self.put(&self.staged, &program, true)?;
                self.remove(&self.placed, &program)
            }
            (Step::TurnOff, Nothing, _) => Ok(()),
            (Step::Remove, Nothing, Ours(program)) => self.remove(&self.staged, &program),
            _ => Err(foreign()),
        }
    }
}

impl<A: Asked> Provider for Mac<A> {
    fn place(&self) -> String {
        self.placed.display().to_string()
    }

    fn inspect(&self, program: Option<&Path>) -> State {
        if let Some(problem) = self.problem {
            return State::unknown(problem);
        }
        let (Ok(placed), Ok(staged)) = (self.agent(&self.placed), self.agent(&self.staged)) else {
            return State::unknown(Problem::Unreadable);
        };
        let on = matches!(placed, Found::Ours(_));
        let (definition, named) = match (placed, staged) {
            (Found::Foreign, _) | (_, Found::Foreign) => (Definition::Foreign, None),
            (Found::Ours(named), _) | (Found::Nothing, Found::Ours(named)) => {
                match Some(&*named) == program {
                    true => (Definition::Current, Some(named)),
                    false => (Definition::Stale, Some(named)),
                }
            }
            (Found::Nothing, Found::Nothing) => (Definition::Absent, program.map(Path::to_owned)),
        };
        // An agent that is off and one that is on are told apart by where
        // the file is, whatever launchd says.
        let (registration, problem) = if definition == Definition::Foreign {
            (Registration::Unknown, None)
        } else {
            match (self.asked.allowed(on.then_some(&*self.placed)), on) {
                (Allowed::No, _) => (Registration::Blocked, None),
                (Allowed::Yes, true) => (Registration::On, None),
                (Allowed::Unknown, true) => (Registration::On, Some(Problem::ApprovalUnknown)),
                (Allowed::Yes | Allowed::Unknown, false) => (Registration::Off, None),
            }
        };
        State {
            definition,
            registration,
            program: named.as_deref().map_or(Program::Unknown, |named| {
                judged(System::MacOs, named, self.user)
            }),
            path: named,
            problem,
        }
    }

    fn step(&self, step: Step<'_>) -> Result<(), String> {
        self.take(step).map_err(|error| error.to_string())
    }
}

/// Fails where others may put another file in `dir`, or another folder in
/// its place. Of one that is not there yet, the folder that it would be made
/// in is asked: nothing is made in one that others may write.
pub(super) fn kept(dir: &Path, user: u32) -> std::io::Result<()> {
    match followed(System::MacOs, dir, user) {
        Ok((_, false)) => Ok(()),
        Ok((_, true)) => Err(exposed(dir)),
        // A link that leads to nothing is there.
        Err(error) if error.kind() == ErrorKind::NotFound && dir.symlink_metadata().is_err() => {
            dir.parent().map_or(Err(error), |above| kept(above, user))
        }
        Err(error) => Err(error),
    }
}

/// Whether `launchctl print-disabled` names the agent as disabled. The text
/// is no interface that Apple keeps: `None` where it is not as it is known.
fn disabled(said: &str) -> Option<bool> {
    let mut lines = said.lines().map(str::trim);
    lines.find(|line| *line == "disabled services = {")?;
    let mut found = Some(false);
    for line in lines {
        if line == "}" {
            return found;
        }
        let (label, word) = line.split_once(" => ")?;
        if label.trim_matches('"') == LABEL {
            found = match word {
                // As macOS 11 and 12 have it, and later ones.
                "true" | "disabled" => Some(true),
                "false" | "enabled" => Some(false),
                _ => return None,
            };
        }
    }
    // It was cut off.
    None
}

#[cfg(target_os = "macos")]
pub use native::{Launchd, this_program};

#[cfg(target_os = "macos")]
mod native {
    use std::process::Command;
    use std::time::Duration;

    use tabletist_appkit::LoginItem;

    use super::super::unix::{bounded, lasting};
    use super::super::{System, Unsuitable};
    use super::{Allowed, Asked, Mac, Path, PathBuf, Problem, disabled};
    use crate::paths::AppDirs;

    /// How long each of the two may take to say.
    const TIME: Duration = Duration::from_secs(3);

    /// This user's own launchd, and Login Items.
    pub struct Launchd {
        user: u32,
    }

    impl Mac<Launchd> {
        /// This user's own, with the folders of `dirs`. launchd goes by the
        /// account's home and starts the service with it, whatever `HOME`
        /// is here.
        pub fn native(dirs: &AppDirs) -> Self {
            let user = nix::unistd::geteuid();
            let account = nix::unistd::User::from_uid(user).ok().flatten();
            let theirs = account.and_then(|account| account.dir.canonicalize().ok());
            let home = dirs.home.as_deref().unwrap_or(Path::new("/"));
            let same = theirs.is_some() && home.canonicalize().ok() == theirs;
            let user = user.as_raw();
            Self {
                problem: (!same).then_some(Problem::EnvironmentDiffers),
                ..Self::new(home, &dirs.state, user, Launchd { user })
            }
        }
    }

    impl Asked for Launchd {
        fn allowed(&self, placed: Option<&Path>) -> Allowed {
            let mut command = Command::new("/bin/launchctl");
            command
                .args(["print-disabled", &format!("gui/{}", self.user)])
                .env_clear();
            let ran = bounded(&mut command, TIME).ok().filter(|ran| ran.ok);
            let disabled = ran.and_then(|ran| disabled(&ran.said));
            if disabled == Some(true) {
                return Allowed::No;
            }
            let item = placed.map_or(LoginItem::Unknown, login_item);
            match (item, disabled) {
                (LoginItem::NeedsApproval, _) => Allowed::No,
                (LoginItem::Allowed, Some(false)) => Allowed::Yes,
                (LoginItem::Allowed | LoginItem::Unknown, _) => Allowed::Unknown,
            }
        }
    }

    /// What Login Items says, within [`TIME`]: it is another process of the
    /// system's that answers. A call that never ends keeps its thread.
    fn login_item(placed: &Path) -> LoginItem {
        let (says, said) = std::sync::mpsc::channel();
        let placed = placed.to_owned();
        std::thread::spawn(move || {
            let _ = says.send(tabletist_appkit::login_item(&placed));
        });
        said.recv_timeout(TIME).unwrap_or(LoginItem::Unknown)
    }

    /// The path an entry of this program names.
    pub fn this_program() -> Result<PathBuf, Unsuitable> {
        let exe = std::env::current_exe().map_err(|_| Unsuitable::Gone)?;
        let user = rustix::process::geteuid().as_raw();
        lasting(System::MacOs, &exe, None, user)
    }
}

#[cfg(test)]
mod tests;
