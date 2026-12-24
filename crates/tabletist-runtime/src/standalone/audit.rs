//! The standalone audit log (design §11): one file a profile and a user,
//! at a fixed place the operator lays out. The folders down to the
//! profile's are root's, checked by the trusted walk; the user's own
//! folder is the operator's too, owned by that user and 0700, and the
//! process never makes it. The log's files are made by the process, 0600,
//! never over a link; one that is there must be the user's, exactly 0600
//! and its only name (no hard link: no two logs, or another SQLite file,
//! share it), and is never repaired. The rollback journal SQLite may make
//! beside the log, the same way, is checked where it is there.

use std::ffi::OsStr;
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rustix::fs::{FileType, Mode, OFlags};
use rustix::io::Errno;
use tabletist_access::Log;

use super::trust::Trust;

/// The folder of every profile's audit logs.
pub const ROOT: &str = "/var/lib/tabletist/standalone/audit";

/// The log's file, and the two SQLite keeps beside it in WAL.
pub const FILES: [&str; 3] = ["audit.sqlite3", "audit.sqlite3-wal", "audit.sqlite3-shm"];

/// The rollback journal SQLite makes beside the log while it is not yet
/// in WAL, with the log's owner and mode. Never made by the process;
/// checked where it is there.
pub const JOURNAL: &str = "audit.sqlite3-journal";

/// The folder of `profile`'s log for the user `uid`, as the operator lays
/// it out.
pub fn folder(profile: &str, uid: u32) -> PathBuf {
    PathBuf::from(format!("{ROOT}/{profile}/{uid}"))
}

/// Why the audit log cannot be used: said with its place and the kind of
/// problem, never repaired.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unavailable(pub String);

impl std::fmt::Display for Unavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// What the checks of the user's folder found, for `doctor` too.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checked {
    /// The folder, as the operator laid it out.
    pub folder: PathBuf,
    /// Where the log is on this system, for SQLite to open.
    pub real: PathBuf,
}

/// Checks the place of `profile`'s log for the user `uid` and the files
/// there, without making any.
pub fn check(trust: &Trust, profile: &str, uid: u32) -> Result<Checked, Unavailable> {
    let (folder, logical) = user_folder(trust, profile, uid)?;
    for name in FILES.into_iter().chain([JOURNAL]) {
        if let Some(problem) = existing(&folder, name, uid) {
            return Err(unavailable(&logical.join(name), &problem));
        }
    }
    Ok(Checked {
        real: trust.real(&logical.join(FILES[0])),
        folder: logical,
    })
}

/// Opens `profile`'s log for the user `uid`: its files made where they
/// are not there, each checked where it is.
pub fn open(trust: &Trust, profile: &str, uid: u32) -> Result<Log, Unavailable> {
    let (folder, logical) = user_folder(trust, profile, uid)?;
    for name in FILES {
        made_or_checked(&folder, name, uid)
            .map_err(|problem| unavailable(&logical.join(name), &problem))?;
    }
    if let Some(problem) = existing(&folder, JOURNAL, uid) {
        return Err(unavailable(&logical.join(JOURNAL), &problem));
    }
    let checked = identity(&folder, FILES[0])
        .map_err(|problem| unavailable(&logical.join(FILES[0]), &problem))?;
    let real = trust.real(&logical.join(FILES[0]));
    let log = Log::open_shared(&real).map_err(|_| {
        unavailable(
            &logical.join(FILES[0]),
            "it could not be opened as the audit log",
        )
    })?;
    // SQLite opened it by its path: the file there now must still be the
    // one checked, and still its only name.
    let after = identity(&folder, FILES[0])
        .map_err(|problem| unavailable(&logical.join(FILES[0]), &problem))?;
    if after != checked {
        return Err(unavailable(
            &logical.join(FILES[0]),
            "it was replaced while it was opened",
        ));
    }
    for name in FILES.into_iter().chain([JOURNAL]) {
        if let Some(problem) = existing(&folder, name, uid) {
            return Err(unavailable(&logical.join(name), &problem));
        }
    }
    Ok(log)
}

/// The device and inode of `name` in `folder`, never through a link.
fn identity(folder: &OwnedFd, name: &str) -> Result<(u64, u64), String> {
    let found = rustix::fs::openat(
        folder,
        OsStr::new(name),
        OFlags::PATH | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|error| format!("it cannot be opened ({error})"))?;
    let stat = rustix::fs::fstat(&found).map_err(|error| format!("it cannot be read ({error})"))?;
    Ok((stat.st_dev, stat.st_ino))
}

/// Deletes from `log` the calls older than `days`: each process prunes its
/// own file after its own entry, so no profile's retention reaches
/// another's.
pub async fn prune(log: &Log, days: u32) {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let now = i64::try_from(now).unwrap_or(i64::MAX);
    let before = now.saturating_sub(i64::from(days) * 86_400_000);
    // A log that cannot be pruned now is pruned by the next process.
    let _ = log.forget_before(before).await;
}

fn unavailable(at: &Path, problem: &str) -> Unavailable {
    Unavailable(format!(
        "The audit log at {} cannot be used: {problem}. Your administrator lays it out.",
        at.display()
    ))
}

/// The user's folder, through the root's folders above it: there, a
/// folder and no link, the user's, 0700.
fn user_folder(trust: &Trust, profile: &str, uid: u32) -> Result<(OwnedFd, PathBuf), Unavailable> {
    let above = PathBuf::from(format!("{ROOT}/{profile}"));
    let logical = folder(profile, uid);
    let parent = trust.folder_at(&above).map_err(|why| {
        Unavailable(format!(
            "The audit log's folder cannot be used: {why}. Your administrator lays it out."
        ))
    })?;
    let name = uid.to_string();
    let opened = rustix::fs::openat(
        &parent,
        name.as_str(),
        OFlags::PATH | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|error| {
        let problem = match error {
            Errno::NOENT => "it is not there".to_owned(),
            Errno::LOOP | Errno::NOTDIR => "it is a link or not a folder".to_owned(),
            error => format!("it cannot be opened ({error})"),
        };
        unavailable(&logical, &problem)
    })?;
    let stat = rustix::fs::fstat(&opened)
        .map_err(|error| unavailable(&logical, &format!("it cannot be read ({error})")))?;
    if FileType::from_raw_mode(stat.st_mode) != FileType::Directory {
        return Err(unavailable(&logical, "it is not a folder"));
    }
    if stat.st_uid != uid {
        return Err(unavailable(&logical, "it is not this user's"));
    }
    if stat.st_mode & 0o7777 != 0o700 {
        return Err(unavailable(&logical, "its mode is not 0700"));
    }
    Ok((opened, logical))
}

/// What is wrong with `name` in `folder`, where it is there; `None` where
/// it is not, or is as it must be.
fn existing(folder: &OwnedFd, name: &str, uid: u32) -> Option<String> {
    match rustix::fs::openat(
        folder,
        OsStr::new(name),
        OFlags::PATH | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    ) {
        Err(Errno::NOENT) => None,
        Err(error) => Some(format!("it cannot be opened ({error})")),
        Ok(found) => as_it_must_be(&found, uid).err(),
    }
}

/// Makes `name` in `folder`, 0600 and never over a link, or checks the one
/// that is there.
fn made_or_checked(folder: &OwnedFd, name: &str, uid: u32) -> Result<(), String> {
    // Twice at most: another process may make it between the two tries.
    for _ in 0..2 {
        match rustix::fs::openat(
            folder,
            OsStr::new(name),
            OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::from_raw_mode(0o600),
        ) {
            Ok(made) => {
                // A umask can only have taken bits away; set them as they
                // must be, on the file this process made.
                rustix::fs::fchmod(&made, Mode::from_raw_mode(0o600))
                    .map_err(|error| format!("it could not be made 0600 ({error})"))?;
                return Ok(());
            }
            Err(Errno::EXIST) => match rustix::fs::openat(
                folder,
                OsStr::new(name),
                OFlags::PATH | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                Mode::empty(),
            ) {
                Ok(found) => return as_it_must_be(&found, uid),
                // SQLite took it away as the last process closed it.
                Err(Errno::NOENT) => {}
                Err(error) => return Err(format!("it cannot be opened ({error})")),
            },
            Err(error) => return Err(format!("it could not be made ({error})")),
        }
    }
    Err("it came and went while it was made".into())
}

fn as_it_must_be(found: &OwnedFd, uid: u32) -> Result<(), String> {
    let stat = rustix::fs::fstat(found).map_err(|error| format!("it cannot be read ({error})"))?;
    match FileType::from_raw_mode(stat.st_mode) {
        FileType::RegularFile => {}
        FileType::Symlink => return Err("it is a link".into()),
        _ => return Err("it is not a regular file".into()),
    }
    if stat.st_uid != uid {
        return Err("it is not this user's".into());
    }
    if stat.st_mode & 0o7777 != 0o600 {
        return Err("its mode is not 0600".into());
    }
    if stat.st_nlink != 1 {
        return Err("it has another name (a hard link)".into());
    }
    Ok(())
}
