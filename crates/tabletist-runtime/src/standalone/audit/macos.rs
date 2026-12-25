//! The audit log's folder and files on macOS. The workload's own folder is
//! reached by the trusted walk, and its access control list, read from its
//! descriptor, must let nobody in, so nothing made in it starts with an
//! entry. Below it the workload may change what a path names: its files are
//! looked at from the folder's descriptor. Their lists are not read: that
//! takes a descriptor of the file, and closing one takes away the locks
//! SQLite holds on it in this process.

use std::ffi::OsStr;
use std::os::fd::OwnedFd;
use std::path::PathBuf;

use rustix::fs::{AtFlags, FileType, Mode, OFlags, Stat};
use rustix::io::Errno;

use super::{FILES, Unavailable, folder, root, unavailable};
use crate::standalone::acl::Problem;
use crate::standalone::acl::macos::{Role, problem};
use crate::standalone::trust::Trust;
use crate::standalone::trust::macos::{entries, id, keeps_owners, object, searching};

/// The user's folder, opened for searching.
pub(super) type Folder = OwnedFd;

/// The user's folder, through the root's folders above it: there, a
/// folder and no link, the user's, 0700, with no list that lets others in.
pub(super) fn user_folder(
    trust: &Trust,
    profile: &str,
    uid: u32,
) -> Result<(Folder, PathBuf), Unavailable> {
    let above = PathBuf::from(root()).join(profile);
    let logical = folder(profile, uid);
    let parent = trust.folder_at(&above).map_err(|why| {
        Unavailable(format!(
            "The audit log's folder cannot be used: {why}. Your administrator lays it out."
        ))
    })?;
    let opened = rustix::fs::openat(&parent, uid.to_string(), searching(), Mode::empty()).map_err(
        |error| {
            let problem = match error {
                Errno::NOENT => "it is not there".to_owned(),
                Errno::LOOP | Errno::NOTDIR => "it is a link or not a folder".to_owned(),
                error => format!("it cannot be opened ({error})"),
            };
            unavailable(&logical, &problem)
        },
    )?;
    let unread = |why: String| unavailable(&logical, &format!("it cannot be read ({why})"));
    let stat = rustix::fs::fstat(&opened).map_err(|error| unread(error.to_string()))?;
    if FileType::from_raw_mode(stat.st_mode) != FileType::Directory {
        return Err(unavailable(&logical, "it is not a folder"));
    }
    if !keeps_owners(&opened).map_err(|error| unread(error.to_string()))? {
        return Err(unavailable(
            &logical,
            "it is on a volume that does not keep owners",
        ));
    }
    let acl = entries(&opened).map_err(unread)?;
    match problem(&object(&stat, &acl), Role::AuditFolder(uid), trust.owner()) {
        None => Ok((opened, logical)),
        Some(Problem::Owner) => Err(unavailable(&logical, "it is not this user's")),
        Some(Problem::Writable) => Err(unavailable(&logical, "its mode is not 0700")),
        Some(Problem::Readable | Problem::Inherits | Problem::Unknown) => Err(unavailable(
            &logical,
            "its access control list lets someone in",
        )),
    }
}

/// `name` in `folder`, looked at and never followed.
fn looked(folder: &Folder, name: &str) -> Result<Stat, Errno> {
    rustix::fs::statat(folder, OsStr::new(name), AtFlags::SYMLINK_NOFOLLOW)
}

/// The device and inode of `name` in `folder`, never through a link.
pub(super) fn identity(folder: &Folder, name: &str) -> Result<(u64, u64), String> {
    looked(folder, name)
        .map(|stat| id(&stat))
        .map_err(|error| format!("it cannot be read ({error})"))
}

/// What is wrong with `name` in `folder`, where it is there; `None` where
/// it is not, or is as it must be.
pub(super) fn existing(folder: &Folder, name: &str, uid: u32) -> Option<String> {
    match looked(folder, name) {
        Err(Errno::NOENT) => None,
        Err(error) => Some(format!("it cannot be read ({error})")),
        Ok(stat) => as_it_must_be(&stat, name, uid).err(),
    }
}

/// Makes `name` in `folder`, 0600 and never over a link, or checks the one
/// that is there.
pub(super) fn made_or_checked(folder: &Folder, name: &str, uid: u32) -> Result<(), String> {
    // Three times at most: another process may make it between the tries,
    // and SQLite may take it away again before it is looked at.
    for _ in 0..3 {
        match rustix::fs::openat(
            folder,
            OsStr::new(name),
            OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::from_raw_mode(0o600),
        ) {
            Ok(made) => {
                // A umask can only have taken bits away; set them as they
                // must be, on the file this process made.
                return rustix::fs::fchmod(&made, Mode::from_raw_mode(0o600))
                    .map_err(|error| format!("it could not be made 0600 ({error})"));
            }
            Err(Errno::EXIST) => match looked(folder, name) {
                Ok(stat) => {
                    if as_it_must_be(&stat, name, uid)? {
                        return Ok(());
                    }
                }
                // SQLite took it away as the last process closed it.
                Err(Errno::NOENT) => {}
                Err(error) => return Err(format!("it cannot be read ({error})")),
            },
            Err(error) => return Err(format!("it could not be made ({error})")),
        }
    }
    Err("it came and went while it was made".into())
}

/// Whether the file `name` is as a log's file must be, and still has its
/// name: a sidecar SQLite is removing may be seen with none, and only a
/// sidecar may.
fn as_it_must_be(stat: &Stat, name: &str, uid: u32) -> Result<bool, String> {
    if stat.st_nlink == 0 {
        return match name == FILES[0] {
            true => Err("it was removed while it was checked".into()),
            false => Ok(false),
        };
    }
    match FileType::from_raw_mode(stat.st_mode) {
        FileType::RegularFile => {}
        FileType::Symlink => return Err("it is a link".into()),
        _ => return Err("it is not a regular file".into()),
    }
    // Its list is not read: see above.
    match problem(&object(stat, &[]), Role::AuditFile(uid), 0) {
        None => {}
        Some(Problem::Owner) => return Err("it is not this user's".into()),
        Some(_) => return Err("its mode is not 0600".into()),
    }
    if stat.st_nlink != 1 {
        return Err("it has another name (a hard link)".into());
    }
    Ok(true)
}
