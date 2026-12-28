//! The entry on Linux: a systemd user unit, and the one link that has
//! `default.target` start it.
//!
//! The files say whether it is there and ours. The user's systemd says
//! whether something else is in the way: it is asked, and told to read its
//! files again, and never to start, stop, enable or disable anything.

use std::io::{ErrorKind, Read as _};
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use super::unix::{Found, Ran, bounded, foreign, judged, lasting, own_text, put};
use super::{
    Definition, Problem, Program, Provider, Registration, State, Step, System, Unsuitable, unit,
};
use crate::paths::AppDirs;

/// The entry's name, for good: a later version finds it by this.
const UNIT: &str = "dev.tabletist.Tabletist.service";

/// How long one question to systemd may take.
const TIME: Duration = Duration::from_secs(3);

/// Where systemd's program is. Never looked for on the `PATH`.
const SYSTEMCTL: [&str; 3] = [
    "/usr/bin/systemctl",
    "/bin/systemctl",
    "/run/current-system/sw/bin/systemctl",
];

/// Where logind marks them, by the account's name.
const LINGER: &str = "/var/lib/systemd/linger";

/// Runs `systemctl --user` with these words.
pub trait Manager {
    fn run(&self, words: &[&str]) -> Result<Ran, Problem>;
}

/// The user's own systemd.
pub struct Systemctl {
    program: PathBuf,
    /// `/run/user/<id>`, where it listens.
    runtime: PathBuf,
}

impl Manager for Systemctl {
    fn run(&self, words: &[&str]) -> Result<Ran, Problem> {
        let mut command = Command::new(&self.program);
        // Nothing of this process's environment: it could name another
        // manager, a pager or a shell.
        command
            .arg("--user")
            .args(words)
            .env_clear()
            .env("XDG_RUNTIME_DIR", &self.runtime)
            .env("LC_ALL", "C.UTF-8");
        bounded(&mut command, TIME)
    }
}

/// The folders that Tabletist's own are in, and systemd's units.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folders {
    pub config: PathBuf,
    pub state: PathBuf,
}

impl Folders {
    /// Those a program that the manager starts would have, out of what
    /// `show-environment` says. Nothing else of it is kept. `home` is the
    /// account's, which a program goes by where nothing names one. None where
    /// one is named that is not understood: which folder the service would
    /// have is not known then.
    fn of_manager(said: &str, home: Option<&Path>) -> Option<Self> {
        // Whether it is set, and the folder it names. One set to nothing
        // counts as not set.
        let of = |name: &str| {
            let mut lines = said.lines();
            let value = lines.find_map(|line| line.strip_prefix(name)?.strip_prefix('='))?;
            let plain = match value.strip_prefix("$'") {
                // As a shell would quote it. An escape in it is not read.
                Some(quoted) => quoted.strip_suffix('\'').filter(|q| !q.contains('\\')),
                None => Some(value),
            };
            match plain {
                Some("") => None,
                plain => Some(plain.map(PathBuf::from).filter(|path| path.is_absolute())),
            }
        };
        let home = of("HOME").unwrap_or_else(|| home.map(Path::to_owned));
        let or_home = |name: &str, usual: &str| match of(name) {
            Some(named) => named,
            None => home.as_ref().map(|home| home.join(usual)),
        };
        Some(Self {
            config: or_home("XDG_CONFIG_HOME", ".config")?,
            state: or_home("XDG_STATE_HOME", ".local/state")?,
        })
    }
}

/// The folders of `UnitPath`, as `show` writes them: with a space between
/// two, and `[unprintable]` for one that has a space itself. None where not
/// every one is known.
fn unit_folders(said: &str) -> Option<Vec<PathBuf>> {
    let paths = said
        .lines()
        .find_map(|line| line.strip_prefix("UnitPath="))?;
    let known = |path: &str| path.starts_with('/').then(|| PathBuf::from(path));
    paths.split(' ').map(known).collect()
}

/// Whether both are one folder, by whatever way each is named.
fn same(one: &Path, other: &Path) -> bool {
    let real = |path: &Path| std::fs::canonicalize(path).ok();
    one == other || real(one).is_some_and(|there| Some(there) == real(other))
}

/// What the manager says of the unit.
struct Told {
    masked: bool,
    /// Changed from outside its file, or not taken by systemd.
    altered: bool,
    /// The file it reads the unit from.
    from: Option<PathBuf>,
    /// Some link has it start. None where it has no such unit to tell of.
    enabled: Option<bool>,
    /// A link that is not ours has it start.
    also: bool,
}

pub struct Linux<M> {
    folders: Folders,
    unit: PathBuf,
    link: PathBuf,
    user: u32,
    /// The account's own folder, as the system has it.
    home: Option<PathBuf>,
    /// None where this system has no systemd for the user.
    manager: Option<M>,
    /// logind's mark for an account whose manager runs from boot.
    linger: Option<PathBuf>,
}

impl Linux<Systemctl> {
    /// This user's own.
    pub fn native(dirs: &AppDirs) -> Self {
        let above = |dir: &Path| dir.parent().unwrap_or(dir).to_owned();
        let program = SYSTEMCTL.iter().map(PathBuf::from).find(|it| it.is_file());
        let manager = program
            .zip(dirs.runtime.clone())
            .map(|(program, runtime)| Systemctl { program, runtime });
        let folders = Folders {
            config: above(&dirs.config),
            state: above(&dirs.state),
        };
        let user = nix::unistd::geteuid();
        let account = nix::unistd::User::from_uid(user).ok().flatten();
        let linger = account.as_ref().map(|it| Path::new(LINGER).join(&it.name));
        Self {
            linger,
            home: account.map(|account| account.dir),
            ..Self::new(folders, user.as_raw(), manager)
        }
    }
}

impl<M: Manager> Linux<M> {
    pub fn new(folders: Folders, user: u32, manager: Option<M>) -> Self {
        let units = folders.config.join("systemd/user");
        Self {
            unit: units.join(UNIT),
            link: units.join("default.target.wants").join(UNIT),
            folders,
            user,
            home: None,
            manager,
            linger: None,
        }
    }

    /// The program the unit's file names.
    fn entry(&self) -> std::io::Result<Found<PathBuf>> {
        Ok(match own_text(&self.unit, self.user)? {
            Found::Nothing => Found::Nothing,
            Found::Foreign => Found::Foreign,
            Found::Ours(text) => unit::program(&text).map_or(Found::Foreign, Found::Ours),
        })
    }

    /// Whether our link is there. `systemctl enable` makes the same one.
    fn linked(&self) -> std::io::Result<Found<()>> {
        match std::fs::read_link(&self.link) {
            Ok(to) if to == self.unit || to == Path::new("..").join(UNIT) => Ok(Found::Ours(())),
            Ok(_) => Ok(Found::Foreign),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(Found::Nothing),
            // No link, but something.
            Err(error) if error.kind() == ErrorKind::InvalidInput => Ok(Found::Foreign),
            Err(error) => Err(error),
        }
    }

    /// Every folder the manager looks for units in, as it says itself: a
    /// variable that it was started with can add any. The entry's own has to
    /// be one.
    fn looked_in(&self) -> Result<Vec<PathBuf>, Problem> {
        let manager = self.manager.as_ref().ok_or(Problem::NotSupported)?;
        let shown = manager.run(&["show", "--property=UnitPath"])?;
        if !shown.ok {
            return Err(Problem::Unreadable);
        }
        let folders = unit_folders(&shown.said).ok_or(Problem::Unreadable)?;
        let own = crate::util::directory_of(&self.unit);
        if !folders.iter().any(|folder| same(folder, own)) {
            return Err(Problem::EnvironmentDiffers);
        }
        Ok(folders)
    }

    /// A link that is not ours and has systemd start whatever unit has the
    /// entry's name, in any of these folders. It counts where it leads to
    /// nothing too. One that cannot be looked for is an error.
    fn also(&self, folders: &[PathBuf]) -> std::io::Result<Option<PathBuf>> {
        let own = crate::util::directory_of(&self.link);
        for dir in folders {
            let listed = match std::fs::read_dir(dir) {
                Ok(listed) => listed,
                Err(error) if error.kind() == ErrorKind::NotFound => continue,
                Err(error) => return Err(error),
            };
            for entry in listed {
                let of = entry?.path();
                let starts = of
                    .extension()
                    .is_some_and(|it| it == "wants" || it == "requires" || it == "upholds");
                if !starts || same(&of, own) {
                    continue;
                }
                let link = of.join(UNIT);
                match std::fs::symlink_metadata(&link) {
                    Ok(_) => return Ok(Some(link)),
                    Err(error)
                        if matches!(
                            error.kind(),
                            ErrorKind::NotFound | ErrorKind::NotADirectory
                        ) => {}
                    Err(error) => return Err(error),
                }
            }
        }
        Ok(None)
    }

    fn ask(&self) -> Result<Told, Problem> {
        let manager = self.manager.as_ref().ok_or(Problem::NotSupported)?;
        let environment = manager.run(&["show-environment"])?;
        if !environment.ok {
            return Err(Problem::Unreadable);
        }
        let folders = Folders::of_manager(&environment.said, self.home.as_deref());
        if folders.as_ref() != Some(&self.folders) {
            return Err(Problem::EnvironmentDiffers);
        }
        let also = self.also(&self.looked_in()?);
        let also = also.map_err(|_| Problem::Unreadable)?.is_some();
        let shown = manager.run(&[
            "show",
            "--property=LoadState,FragmentPath,DropInPaths",
            "--",
            UNIT,
        ])?;
        let of = |name: &str| {
            let mut lines = shown.said.lines();
            lines.find_map(|line| line.strip_prefix(name)?.strip_prefix('='))
        };
        let load = of("LoadState").ok_or(Problem::Unreadable)?;
        // Of a unit that is not there it may say no more, and fail.
        let missing = load == "not-found";
        let (from, drops) = match (of("FragmentPath"), of("DropInPaths")) {
            (Some(from), Some(drops)) if shown.ok || missing => (from, drops),
            (from, drops) if missing => (from.unwrap_or(""), drops.unwrap_or("")),
            _ => return Err(Problem::Unreadable),
        };
        // It fails for a unit that is off or missing. Its word says which,
        // and one that is not known is no answer.
        let asked = manager.run(&["is-enabled", "--", UNIT])?;
        let word = asked.said.trim();
        let masked = load == "masked" || matches!(word, "masked" | "masked-runtime");
        let enabled = match (word, asked.ok) {
            ("enabled" | "enabled-runtime", true) => Some(true),
            ("disabled", false) => Some(false),
            // An older systemd says this on its standard error alone.
            ("not-found", false) => None,
            ("", false) if missing => None,
            _ if masked => None,
            _ => return Err(Problem::Unreadable),
        };
        Ok(Told {
            masked,
            altered: !drops.is_empty() || !matches!(load, "loaded" | "not-found" | "masked"),
            from: Some(PathBuf::from(from)).filter(|from| !from.as_os_str().is_empty()),
            enabled,
            also,
        })
    }

    /// The unit's file, whole: made where there is none, or put in the place
    /// of one of ours. Whatever else has the name by then stays.
    fn write(&self, program: &Path) -> std::io::Result<()> {
        let text = unit::text(program).ok_or(ErrorKind::InvalidInput)?;
        let replaces = || match self.entry()? {
            Found::Nothing => {
                // The new unit would be turned on by being there.
                let link = match self.linked()? {
                    Found::Nothing => {
                        let folders = self.looked_in().map_err(|_| {
                            std::io::Error::other("systemd did not say where it looks for units")
                        })?;
                        self.also(&folders)?
                    }
                    Found::Ours(()) | Found::Foreign => Some(self.link.clone()),
                };
                match link {
                    None => Ok(false),
                    Some(link) => Err(std::io::Error::other(format!(
                        "{} would turn it on: remove that link first",
                        link.display()
                    ))),
                }
            }
            Found::Ours(_) => Ok(true),
            Found::Foreign => Err(foreign()),
        };
        // Before a folder is made for it, and again just before it is there.
        replaces()?;
        put(&self.unit, &text, 0o600, replaces)
    }

    fn turn_on(&self) -> std::io::Result<()> {
        let Found::Ours(_) = self.entry()? else {
            return Err(foreign());
        };
        crate::util::create_private_dir(crate::util::directory_of(&self.link))?;
        match std::os::unix::fs::symlink(&self.unit, &self.link) {
            Err(error)
                if error.kind() == ErrorKind::AlreadyExists
                    && matches!(self.linked()?, Found::Ours(())) =>
            {
                Ok(())
            }
            made => made,
        }
    }

    fn turn_off(&self) -> std::io::Result<()> {
        match self.linked()? {
            Found::Nothing => Ok(()),
            Found::Ours(()) => std::fs::remove_file(&self.link),
            Found::Foreign => Err(foreign()),
        }
    }

    fn remove(&self) -> std::io::Result<()> {
        match (self.entry()?, self.linked()?) {
            (Found::Ours(_), Found::Nothing) => std::fs::remove_file(&self.unit),
            _ => Err(foreign()),
        }
    }
}

impl<M: Manager> Provider for Linux<M> {
    fn place(&self) -> String {
        self.unit.display().to_string()
    }

    fn lingers(&self) -> bool {
        self.linger.as_ref().is_some_and(|mark| mark.exists())
    }

    fn inspect(&self, program: Option<&Path>) -> State {
        let (Ok(entry), Ok(link)) = (self.entry(), self.linked()) else {
            return State::unknown(Problem::Unreadable);
        };
        let told = self.ask();
        let elsewhere = told
            .as_ref()
            .is_ok_and(|told| told.from.as_ref().is_some_and(|from| *from != self.unit));
        let masked = told.as_ref().is_ok_and(|told| told.masked);
        let (definition, named) = match (entry, &link) {
            (Found::Foreign, _) | (_, Found::Foreign) => (Definition::Foreign, None),
            // A unit of this name that a package or a person has in another
            // of systemd's folders, which ours would stand in front of.
            (Found::Nothing, _) if elsewhere && !masked => (Definition::Foreign, None),
            (Found::Nothing, _) => (Definition::Absent, program.map(Path::to_owned)),
            (Found::Ours(named), _) if Some(&*named) == program => {
                (Definition::Current, Some(named))
            }
            (Found::Ours(named), _) => (Definition::Stale, Some(named)),
        };
        let (registration, problem) = match &told {
            _ if definition == Definition::Foreign => (Registration::Unknown, None),
            Err(problem) => (Registration::Unknown, Some(*problem)),
            Ok(told) if told.masked || told.altered || elsewhere => (Registration::Blocked, None),
            // Another's link starts nothing while there is no unit.
            Ok(_) if definition == Definition::Absent => match link {
                Found::Nothing => (Registration::Off, None),
                Found::Ours(()) | Found::Foreign => (Registration::On, None),
            },
            Ok(told) => match (told.enabled, &link, told.also) {
                (Some(true), _, _) | (_, Found::Ours(()), _) | (_, _, true) => {
                    (Registration::On, None)
                }
                (Some(false), _, false) => (Registration::Off, None),
                // Ours is there, and it knows of none.
                (None, _, false) => (Registration::Unknown, Some(Problem::Unreadable)),
            },
        };
        State {
            definition,
            registration,
            program: named.as_deref().map_or(Program::Unknown, |named| {
                judged(System::Linux, named, self.user)
            }),
            path: named,
            problem,
        }
    }

    fn step(&self, step: Step<'_>) -> Result<(), String> {
        let done = match step {
            Step::Write(program) => self.write(program),
            Step::TurnOn => self.turn_on(),
            Step::TurnOff => self.turn_off(),
            Step::Remove => self.remove(),
        };
        done.map_err(|error| error.to_string())
    }

    /// Starts nothing. The files are changed by then, and stay so: only that
    /// systemd read them is not known where it does not say.
    fn finish(&self) -> Result<(), String> {
        let Some(manager) = &self.manager else {
            return Ok(());
        };
        match manager.run(&["daemon-reload"]) {
            Ok(Ran { ok: true, .. }) => Ok(()),
            Ok(_) | Err(_) => Err("systemd did not read its files again".into()),
        }
    }
}

/// The path an entry of this program names.
pub fn this_program() -> Result<PathBuf, Unsuitable> {
    let exe = std::env::current_exe().map_err(|_| Unsuitable::Gone)?;
    let of = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let image = image(&exe, of("APPIMAGE"), of("APPDIR"), mounted, is_image);
    lasting(
        System::Linux,
        &exe,
        image.as_deref(),
        rustix::process::geteuid().as_raw(),
    )
}

/// The AppImage that `exe` runs from. The two variables are inherited by
/// whatever an AppImage starts and can be set by anyone, so neither is
/// believed: `exe` is in the mount that an AppImage's runtime makes, and the
/// other file is an AppImage. Where that is not so, `exe` itself is judged,
/// and one in such a mount is refused.
fn image(
    exe: &Path,
    image: Option<PathBuf>,
    mount: Option<PathBuf>,
    mounted: impl Fn(&Path) -> bool,
    is_image: impl Fn(&Path) -> bool,
) -> Option<PathBuf> {
    let (image, mount) = (image?, mount?);
    let made = mount.is_absolute()
        && mount
            .file_name()
            .is_some_and(|name| name.as_encoded_bytes().starts_with(b".mount_"));
    let inside = exe.starts_with(&mount) && !image.starts_with(&mount);
    (made && inside && image.is_absolute() && mounted(&mount) && is_image(&image)).then_some(image)
}

/// Whether something is mounted at `dir`.
fn mounted(dir: &Path) -> bool {
    let device = |path: &Path| std::fs::symlink_metadata(path).ok().map(|it| it.dev());
    let above = dir.parent().and_then(device);
    above.is_some() && device(dir).is_some_and(|here| Some(here) != above)
}

/// Whether a file says it is an AppImage of type 2, the one Tabletist's is:
/// an ELF program with `AI` and 2 where ELF leaves room.
fn is_image(path: &Path) -> bool {
    let mut head = [0; 11];
    let read = std::fs::File::open(path).and_then(|mut file| file.read_exact(&mut head));
    read.is_ok() && head.starts_with(b"\x7fELF") && head.ends_with(b"AI\x02")
}

#[cfg(test)]
mod tests;
