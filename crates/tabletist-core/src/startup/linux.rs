//! The entry on Linux: a systemd user unit, and the one link that has
//! `default.target` start it.
//!
//! The files say whether it is there and ours. The user's systemd says
//! whether something else is in the way: it is asked, and told to read its
//! files again, and never to start, stop, enable or disable anything.

use std::io::{ErrorKind, Read as _, Write as _};
use std::os::unix::fs::{MetadataExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use super::{
    Definition, File, Problem, Program, Provider, Registration, State, Step, System, Unsuitable,
    program_for, unit,
};
use crate::paths::AppDirs;

/// The entry's name, for good: a later version finds it by this.
const UNIT: &str = "dev.tabletist.Tabletist.service";

/// How long one question to systemd may take, and how much of its answer is
/// read.
const TIME: Duration = Duration::from_secs(3);
const MOST: u64 = 256 * 1024;

/// The longest unit that can be ours: a path has 4096 bytes at most.
const LONGEST: u64 = 16 * 1024;

/// Where systemd's program is. Never looked for on the `PATH`.
const SYSTEMCTL: [&str; 3] = [
    "/usr/bin/systemctl",
    "/bin/systemctl",
    "/run/current-system/sw/bin/systemctl",
];

/// Where systemd looks for every user's units.
const SYSTEM_UNITS: [&str; 6] = [
    "/etc/systemd/user",
    "/run/systemd/user",
    "/usr/local/share/systemd/user",
    "/usr/share/systemd/user",
    "/usr/local/lib/systemd/user",
    "/usr/lib/systemd/user",
];

/// What the user's systemd answered: whether it did what it was asked, and
/// its words. They can hold the whole environment, so they are never shown
/// or logged.
pub struct Ran {
    pub ok: bool,
    pub said: String,
}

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

/// Runs `command` to its end, or ends it after `time`.
fn bounded(command: &mut Command, time: Duration) -> Result<Ran, Problem> {
    let deadline = Instant::now() + time;
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = {
        let _alone = tabletist_db::starting::alone();
        command.spawn().map_err(|_| Problem::Unreadable)?
    };
    let (says, said) = std::sync::mpsc::channel();
    if let Some(pipe) = child.stdout.take() {
        // Beside the wait: a full pipe would keep it from ending.
        std::thread::spawn(move || {
            let mut words = Vec::new();
            let read = pipe.take(MOST).read_to_end(&mut words);
            let _ = says.send(read.map(|_| words));
        });
    }
    let left = || deadline.saturating_duration_since(Instant::now());
    let said = said.recv_timeout(left());
    let ended = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if !left().is_zero() => std::thread::sleep(Duration::from_millis(5)),
            Ok(None) | Err(_) => break None,
        }
    };
    let Some(status) = ended else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(Problem::TimedOut);
    };
    let words = match said {
        Ok(Ok(words)) if (words.len() as u64) < MOST => words,
        Ok(_) => return Err(Problem::Unreadable),
        Err(_) => return Err(Problem::TimedOut),
    };
    Ok(Ran {
        ok: status.success(),
        said: String::from_utf8(words).map_err(|_| Problem::Unreadable)?,
    })
}

/// The folders that Tabletist's own are in, and systemd's units.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folders {
    pub config: PathBuf,
    pub state: PathBuf,
}

impl Folders {
    /// Those a program that the manager starts would have, out of what
    /// `show-environment` says. Nothing else of it is kept.
    fn of_manager(said: &str) -> Option<Self> {
        let of = |name: &str| {
            let value = said
                .lines()
                .find_map(|line| line.strip_prefix(name)?.strip_prefix('='))?;
            let plain = match value.strip_prefix("$'") {
                // As a shell would quote it. An escape in it is not read.
                Some(quoted) => quoted.strip_suffix('\'').filter(|q| !q.contains('\\'))?,
                None => value,
            };
            Some(PathBuf::from(plain)).filter(|path| path.is_absolute())
        };
        let set = |name: &str| said.lines().any(|line| line.starts_with(name));
        let or_home = |name: &str, usual: &str| match of(name) {
            // Set, and not understood.
            None if set(&format!("{name}=$'")) => None,
            None => Some(of("HOME")?.join(usual)),
            found => found,
        };
        Some(Self {
            config: or_home("XDG_CONFIG_HOME", ".config")?,
            state: or_home("XDG_STATE_HOME", ".local/state")?,
        })
    }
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
}

/// What has the entry's name in one place.
enum Found<T> {
    Nothing,
    Ours(T),
    Foreign,
}

pub struct Linux<M> {
    folders: Folders,
    unit: PathBuf,
    link: PathBuf,
    /// Other folders of systemd's, where a link can have the unit start.
    others: Vec<PathBuf>,
    user: u32,
    /// None where this system has no systemd for the user.
    manager: Option<M>,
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
        let runtime = dirs.runtime.iter().map(|dir| dir.join("systemd/user"));
        let share = dirs
            .home
            .iter()
            .map(|home| home.join(".local/share/systemd/user"));
        let others = SYSTEM_UNITS.iter().map(PathBuf::from);
        let others = others.chain(runtime).chain(share).collect();
        Self::new(
            folders,
            others,
            rustix::process::geteuid().as_raw(),
            manager,
        )
    }
}

impl<M: Manager> Linux<M> {
    pub fn new(folders: Folders, others: Vec<PathBuf>, user: u32, manager: Option<M>) -> Self {
        let units = folders.config.join("systemd/user");
        Self {
            unit: units.join(UNIT),
            link: units.join("default.target.wants").join(UNIT),
            folders,
            others,
            user,
            manager,
        }
    }

    /// The program the unit's file names. Its own name is never followed.
    fn entry(&self) -> std::io::Result<Found<PathBuf>> {
        let flags = rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK;
        let opened = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(flags.bits().cast_signed())
            .open(&self.unit);
        let file = match opened {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Found::Nothing),
            Err(error) if error.raw_os_error() == Some(rustix::io::Errno::LOOP.raw_os_error()) => {
                return Ok(Found::Foreign);
            }
            Err(error) => return Err(error),
        };
        let about = file.metadata()?;
        if !about.is_file() || about.uid() != self.user || about.len() > LONGEST {
            return Ok(Found::Foreign);
        }
        let mut text = Vec::new();
        // One byte more than any of ours: it may have grown since.
        file.take(LONGEST + 1).read_to_end(&mut text)?;
        let ours = String::from_utf8(text)
            .ok()
            .filter(|text| text.len() as u64 <= LONGEST)
            .and_then(|text| unit::program(&text));
        Ok(ours.map_or(Found::Foreign, Found::Ours))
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

    /// A link that is not ours and has systemd start whatever unit has the
    /// entry's name, in any of its folders.
    fn also(&self) -> std::io::Result<Option<PathBuf>> {
        let own = crate::util::directory_of(&self.unit);
        for dir in std::iter::once(own).chain(self.others.iter().map(PathBuf::as_path)) {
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
                let link = of.join(UNIT);
                if starts && link != self.link && std::fs::symlink_metadata(&link).is_ok() {
                    return Ok(Some(link));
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
        if Folders::of_manager(&environment.said).as_ref() != Some(&self.folders) {
            return Err(Problem::EnvironmentDiffers);
        }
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
        })
    }

    /// The program an entry names, as it is now.
    fn judged(&self, path: &Path) -> Program {
        match lasting(path, None, self.user) {
            Ok(there) if there == path => Program::Ok,
            Ok(_) => Program::Unsuitable(Unsuitable::Versioned),
            Err(Unsuitable::Gone) => Program::Missing,
            Err(why) => Program::Unsuitable(why),
        }
    }

    /// The unit's file, whole: made where there is none, or put in the place
    /// of one of ours. Whatever else has the name by then stays.
    fn write(&self, program: &Path) -> std::io::Result<()> {
        let dir = crate::util::directory_of(&self.unit);
        crate::util::create_private_dir(dir)?;
        let text = unit::text(program).ok_or(ErrorKind::InvalidInput)?;
        // Its own name ends in nothing that systemd reads.
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        file.write_all(text.as_bytes())?;
        file.as_file().sync_all()?;
        match self.entry()? {
            Found::Nothing => {
                // The new unit would be turned on by being there.
                let link = match self.linked()? {
                    Found::Nothing => self.also()?,
                    Found::Ours(()) | Found::Foreign => Some(self.link.clone()),
                };
                if let Some(link) = link {
                    let why = format!(
                        "{} would turn it on: remove that link first",
                        link.display()
                    );
                    return Err(std::io::Error::other(why));
                }
                file.persist_noclobber(&self.unit)?
            }
            Found::Ours(_) => file.persist(&self.unit)?,
            Found::Foreign => return Err(foreign()),
        };
        Ok(())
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

fn foreign() -> std::io::Error {
    std::io::Error::other("the entry was changed by something else meanwhile")
}

impl<M: Manager> Provider for Linux<M> {
    fn inspect(&self, program: Option<&Path>) -> State {
        let (Ok(entry), Ok(link), Ok(also)) = (self.entry(), self.linked(), self.also()) else {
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
            Ok(told) => match (told.enabled, &link, &also) {
                (Some(true), _, _) | (_, Found::Ours(()), _) | (_, _, Some(_)) => {
                    (Registration::On, None)
                }
                (Some(false), _, None) => (Registration::Off, None),
                // Ours is there, and it knows of none.
                (None, _, None) => (Registration::Unknown, Some(Problem::Unreadable)),
            },
        };
        State {
            definition,
            registration,
            program: named
                .as_deref()
                .map_or(Program::Unknown, |named| self.judged(named)),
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
    lasting(&exe, image.as_deref(), rustix::process::geteuid().as_raw())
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

fn lasting(exe: &Path, image: Option<&Path>, user: u32) -> Result<PathBuf, Unsuitable> {
    let real = |path: &Path| std::fs::canonicalize(path).ok();
    let same = |path: &Path| real(path).is_some_and(|there| Some(there) == real(exe));
    program_for(System::Linux, exe, image, same, |path| {
        let about = std::fs::metadata(path).ok()?;
        let (real, regular) = (real(path)?, about.is_file() && about.mode() & 0o111 != 0);
        // Whoever may write a folder on the way can put another file there.
        let folders = path
            .ancestors()
            .chain(real.ancestors())
            .filter(|it| *it != path && *it != real);
        let mut folders = folders.map(std::fs::metadata);
        let others_write = others_write(&about, user)
            || folders.any(|it| it.map_or(true, |it| others_write(&it, user)));
        Some(File {
            regular,
            others_write,
        })
    })
}

fn others_write(about: &std::fs::Metadata, user: u32) -> bool {
    let sticky = about.is_dir() && about.mode() & 0o1000 != 0;
    may_others_write(about.uid(), about.mode(), sticky, user)
}

/// Whether anyone but `user` and root may write a file, or replace what is
/// in a folder. A group is others, whatever its number: nothing here says
/// who is in it. In a `sticky` folder each may replace only their own.
fn may_others_write(owner: u32, mode: u32, sticky: bool, user: u32) -> bool {
    (owner != user && owner != 0) || (mode & 0o022 != 0 && !sticky)
}

#[cfg(test)]
mod tests;
