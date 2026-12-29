//! Start at login as a file of the test's folder: what a system would keep
//! of it, and each way a system fails to say. This program has no way to
//! the computer's own.

use std::path::{Path, PathBuf};
use std::time::Duration;

use tabletist_core::paths::AppDirs;
use tabletist_core::startup::login::Login;
use tabletist_core::startup::{
    Definition, Problem, Program, Provider, Registration, State, Step, Unsuitable,
};

/// The test's folder, which `dirs` are in.
pub fn root(dirs: &AppDirs) -> &Path {
    dirs.config.parent().expect("a folder of the test's")
}

pub fn login(dirs: &AppDirs) -> Login {
    let system = Kept(root(dirs).to_owned());
    let program = match system.way().as_str() {
        "unsuitable" => Err(Unsuitable::Temporary),
        _ => Ok(PathBuf::from("/usr/bin/tabletist")),
    };
    Login::new(Some(Box::new(system)), program, dirs.state.clone())
}

struct Kept(PathBuf);

impl Kept {
    /// The entry: the program it names. Beside it, `system.on`.
    fn entry(&self) -> PathBuf {
        self.0.join("system.entry")
    }

    fn on(&self) -> PathBuf {
        self.0.join("system.on")
    }

    /// How the system behaves (`system.way`): as it should where it is not
    /// said.
    fn way(&self) -> String {
        std::fs::read_to_string(self.0.join("system.way")).unwrap_or_default()
    }
}

impl Provider for Kept {
    fn inspect(&self, program: Option<&Path>) -> State {
        let way = self.way();
        match way.as_str() {
            "fails" => return State::unknown(Problem::Unreadable),
            "differs" => return State::unknown(Problem::EnvironmentDiffers),
            "hangs" => std::thread::sleep(Duration::from_secs(600)),
            "panics" => panic!("the system's answer does not parse"),
            _ => {}
        }
        let named = std::fs::read_to_string(self.entry())
            .ok()
            .map(PathBuf::from);
        State {
            definition: match &named {
                _ if way == "foreign" => Definition::Foreign,
                None => Definition::Absent,
                Some(named) if Some(named.as_path()) == program => Definition::Current,
                Some(_) => Definition::Stale,
            },
            registration: match self.on().exists() {
                _ if way == "foreign" => Registration::Unknown,
                _ if way == "blocked" => Registration::Blocked,
                true => Registration::On,
                false => Registration::Off,
            },
            program: Program::Ok,
            path: named,
            problem: None,
        }
    }

    fn place(&self) -> String {
        self.entry().display().to_string()
    }

    fn lingers(&self) -> bool {
        self.way() == "lingers"
    }

    fn step(&self, step: Step<'_>) -> Result<(), String> {
        let done = match step {
            Step::TurnOn if self.way() == "stuck" => return Err("the disk is full".into()),
            // Until the test ends the program, between two steps.
            Step::TurnOn if self.way() == "stalls" => {
                std::thread::sleep(Duration::from_secs(600));
                Ok(())
            }
            Step::Write(program) => std::fs::write(self.entry(), program.display().to_string()),
            Step::TurnOn => std::fs::write(self.on(), ""),
            Step::TurnOff if !self.on().exists() => Ok(()),
            Step::TurnOff => std::fs::remove_file(self.on()),
            Step::Remove => std::fs::remove_file(self.entry()),
        };
        done.map_err(|error| error.to_string())
    }
}
