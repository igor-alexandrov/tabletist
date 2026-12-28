//! What the providers of Linux and macOS share: a file of ours read and
//! written, a program of the system's run, and who may write a program.

use std::fs::Metadata;
use std::io::{ErrorKind, Read as _, Write as _};
use std::os::unix::fs::{MetadataExt as _, OpenOptionsExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use super::{File, Problem, Program, System, Unsuitable, program_for};

/// How much of a program's answer is read.
const MOST: u64 = 256 * 1024;

/// The longest entry that can be ours: a path has 4096 bytes at most.
pub(super) const LONGEST: u64 = 32 * 1024;

/// What a program of the system's answered: whether it did what it was
/// asked, and its words. They can hold the whole environment, so they are
/// never shown or logged.
pub struct Ran {
    pub ok: bool,
    pub said: String,
}

/// Runs `command` to its end, or ends it after `time`.
pub(super) fn bounded(command: &mut Command, time: Duration) -> Result<Ran, Problem> {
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

/// What has the entry's name in one place.
pub(super) enum Found<T> {
    Nothing,
    Ours(T),
    Foreign,
}

/// The text of the file at `path`, where it is one that `user` holds and
/// nobody else may write. The file's own name is never followed.
pub(super) fn own_text(path: &Path, user: u32) -> std::io::Result<Found<String>> {
    let flags = rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK;
    let opened = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(flags.bits().cast_signed())
        .open(path);
    let file = match opened {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Found::Nothing),
        Err(error) if error.raw_os_error() == Some(rustix::io::Errno::LOOP.raw_os_error()) => {
            return Ok(Found::Foreign);
        }
        Err(error) => return Err(error),
    };
    let about = file.metadata()?;
    let others = about.uid() != user || about.mode() & 0o022 != 0;
    if !about.is_file() || others || about.len() > LONGEST {
        return Ok(Found::Foreign);
    }
    let mut text = Vec::new();
    // One byte more than any of ours: it may have grown since.
    file.take(LONGEST + 1).read_to_end(&mut text)?;
    let whole = text.len() as u64 <= LONGEST;
    let text = String::from_utf8(text).ok().filter(|_| whole);
    Ok(text.map_or(Found::Foreign, Found::Ours))
}

/// Writes `text` whole at `path`. `replaces` looks once more, just before,
/// and says whether a file that is there is one to be replaced; with `false`
/// one that came since stays.
pub(super) fn put(
    path: &Path,
    text: &str,
    mode: u32,
    replaces: impl FnOnce() -> std::io::Result<bool>,
) -> std::io::Result<()> {
    let dir = crate::util::directory_of(path);
    crate::util::create_private_dir(dir)?;
    // Its own name ends in nothing that systemd or launchd reads.
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    file.write_all(text.as_bytes())?;
    let mode = std::fs::Permissions::from_mode(mode);
    file.as_file().set_permissions(mode)?;
    file.as_file().sync_all()?;
    match replaces()? {
        true => file.persist(path)?,
        false => file.persist_noclobber(path)?,
    };
    Ok(())
}

pub(super) fn foreign() -> std::io::Error {
    std::io::Error::other("the entry was changed by something else meanwhile")
}

/// The program an entry names, as it is now.
pub(super) fn judged(system: System, path: &Path, user: u32) -> Program {
    match lasting(system, path, None, user) {
        Ok(there) if there == path => Program::Ok,
        Ok(_) => Program::Unsuitable(Unsuitable::Versioned),
        Err(Unsuitable::Gone) => Program::Missing,
        Err(why) => Program::Unsuitable(why),
    }
}

/// The path to write for the program at `exe`, as `system` has its files.
pub(super) fn lasting(
    system: System,
    exe: &Path,
    image: Option<&Path>,
    user: u32,
) -> Result<PathBuf, Unsuitable> {
    let real = |path: &Path| std::fs::canonicalize(path).ok();
    let same = |path: &Path| real(path).is_some_and(|there| Some(there) == real(exe));
    program_for(system, exe, image, same, |path| {
        let about = std::fs::metadata(path).ok()?;
        let (real, regular) = (real(path)?, about.is_file() && about.mode() & 0o111 != 0);
        // Whoever may write a folder on the way can put another file there.
        let folders = path
            .ancestors()
            .chain(real.ancestors())
            .filter(|it| *it != path && *it != real);
        let mut folders = folders.map(std::fs::metadata);
        let others_write = others_write(system, &about, user)
            || folders.any(|it| it.map_or(true, |it| others_write(system, &it, user)));
        Some(File {
            regular,
            others_write,
        })
    })
}

/// By owner and mode: an access list that lets somebody else in is not seen.
pub(super) fn others_write(system: System, about: &Metadata, user: u32) -> bool {
    /// macOS' administrators, who may write `/Applications` and Homebrew's
    /// folders.
    const ADMIN: u32 = 80;
    let mut mode = about.mode();
    if system == System::MacOs && about.is_dir() && about.gid() == ADMIN {
        mode &= !0o020;
    }
    let sticky = about.is_dir() && mode & 0o1000 != 0;
    may_others_write(about.uid(), mode, sticky, user)
}

/// Whether anyone but `user` and root may write a file, or replace what is
/// in a folder. A group is others, whatever its number: nothing here says
/// who is in it. In a `sticky` folder each may replace only their own.
fn may_others_write(owner: u32, mode: u32, sticky: bool, user: u32) -> bool {
    (owner != user && owner != 0) || (mode & 0o022 != 0 && !sticky)
}

#[cfg(test)]
mod tests;
