//! What the providers of Linux and macOS share: a file of ours read and
//! written, a program of the system's run, and who may write a program.

use std::ffi::OsString;
use std::fs::Metadata;
use std::io::{ErrorKind, Read as _, Write as _};
use std::os::unix::fs::{MetadataExt as _, OpenOptionsExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[cfg(target_os = "macos")]
use tabletist_runtime::standalone::trust::{others_may_change, others_may_change_at};

use super::{File, Problem, Program, System, Unsuitable, program_for};

/// Whether an access list lets others change a file, beside its mode. Linux
/// shows in the group's bits what a list lets anyone do.
#[cfg(not(target_os = "macos"))]
fn others_may_change(_: &std::fs::File) -> std::io::Result<bool> {
    Ok(false)
}

#[cfg(not(target_os = "macos"))]
fn others_may_change_at(_: &Path) -> std::io::Result<bool> {
    Ok(false)
}

/// How much of a program's answer is read.
const MOST: u64 = 256 * 1024;

/// The longest entry that can be ours: a path has 4096 bytes at most.
pub(super) const LONGEST: u64 = 32 * 1024;

/// How many links Linux follows in one path. macOS follows fewer.
const LINKS: usize = 40;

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
    if !about.is_file() || others || about.len() > LONGEST || others_may_change(&file)? {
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
/// one that came since stays. With `true`, one that another program puts
/// there between that look and the rename is replaced: no system has a
/// rename that depends on what is there. Two of Tabletist's never cross:
/// whoever changes an entry holds its lock.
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
    // What the folder has its new files take over.
    if others_may_change(file.as_file())? {
        return Err(exposed(dir));
    }
    match replaces()? {
        true => file.persist(path)?,
        false => file.persist_noclobber(path)?,
    };
    Ok(())
}

pub(super) fn foreign() -> std::io::Error {
    std::io::Error::other("the entry was changed by something else meanwhile")
}

/// Why nothing is put in `dir`.
pub(super) fn exposed(dir: &Path) -> std::io::Error {
    let why = format!("others may change what is in {}", dir.display());
    std::io::Error::new(ErrorKind::PermissionDenied, why)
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
        let (about, others_write) = followed(system, path, user).ok()?;
        Some(File {
            regular: about.is_file() && about.mode() & 0o111 != 0,
            others_write,
        })
    })
}

/// What `path` leads to, and whether anyone but `user` and the system may
/// change that or lead the path elsewhere. It is followed as the system does,
/// a name at a time, so that every folder and link on the way is judged, also
/// those that only a link names. A name that was judged is no other's to
/// replace, so what is read of it by its path stays true of it.
pub(super) fn followed(
    system: System,
    path: &Path,
    user: u32,
) -> std::io::Result<(Metadata, bool)> {
    // The last first. A root among them starts over from there.
    let names = |path: &Path| {
        let names = path.components().rev();
        let names = names.map(|name| name.as_os_str().to_owned());
        names.collect::<Vec<OsString>>()
    };
    let end = std::fs::metadata(path)?;
    let (mut left, mut at) = (names(path), PathBuf::new());
    let (mut links, mut others) = (0, false);
    while let Some(name) = left.pop() {
        match name.to_str() {
            Some(".") => continue,
            // Of the folder that a link led to, not of the link's own.
            Some("..") => {
                at.pop();
                continue;
            }
            _ => at.push(name),
        }
        let about = std::fs::symlink_metadata(&at)?;
        others |= others_write(system, &about, user) || others_may_change_at(&at).unwrap_or(true);
        if about.is_symlink() {
            links += 1;
            if links > LINKS {
                return Err(rustix::io::Errno::LOOP.into());
            }
            left.extend(names(&std::fs::read_link(&at)?));
            at.pop();
        }
    }
    let last = std::fs::symlink_metadata(&at)?;
    if (last.dev(), last.ino()) != (end.dev(), end.ino()) {
        return Err(std::io::Error::other("the path changed meanwhile"));
    }
    Ok((end, others))
}

/// By owner and mode.
pub(super) fn others_write(system: System, about: &Metadata, user: u32) -> bool {
    may_others_write(system, (about.uid(), about.gid()), about.mode(), user)
}

/// Whether anyone but `user` and the system may write a file, or replace what
/// is in a folder, by its `owner` and group and its whole mode. A group is
/// others, whatever its number: nothing here says who is in it.
fn may_others_write(system: System, (owner, group): (u32, u32), mode: u32, user: u32) -> bool {
    const KIND: u32 = 0o170_000;
    const LINK: u32 = 0o120_000;
    const FOLDER: u32 = 0o040_000;
    /// macOS' administrators, who may write `/Applications` and Homebrew's
    /// folders.
    const ADMIN: u32 = 80;
    let by = match mode & KIND {
        // Its mode says nothing: who may write its folder may replace it.
        LINK => 0,
        // In a sticky folder each may replace only their own.
        FOLDER if mode & 0o1000 != 0 => 0,
        FOLDER if system == System::MacOs && group == ADMIN => 0o002,
        _ => 0o022,
    };
    (owner != user && owner != 0) || mode & by != 0
}

#[cfg(test)]
mod tests;
