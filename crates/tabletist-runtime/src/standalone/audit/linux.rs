//! The audit log's folder and files on Linux, each looked at and made by
//! descriptor from the folder the trusted walk ends at.

use std::ffi::OsStr;
use std::os::fd::OwnedFd;
use std::path::PathBuf;

use rustix::fs::{FileType, Mode, OFlags};
use rustix::io::Errno;

use super::{FILES, ROOT, Unavailable, folder, unavailable};
use crate::standalone::trust::Trust;

/// The user's folder, opened as a path.
pub(super) type Folder = OwnedFd;

/// The device and inode of `name` in `folder`, never through a link.
pub(super) fn identity(folder: &Folder, name: &str) -> Result<(u64, u64), String> {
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

/// The user's folder, through the root's folders above it: there, a
/// folder and no link, the user's, 0700.
pub(super) fn user_folder(
    trust: &Trust,
    profile: &str,
    uid: u32,
) -> Result<(Folder, PathBuf), Unavailable> {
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
pub(super) fn existing(folder: &Folder, name: &str, uid: u32) -> Option<String> {
    match rustix::fs::openat(
        folder,
        OsStr::new(name),
        OFlags::PATH | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    ) {
        Err(Errno::NOENT) => None,
        Err(error) => Some(format!("it cannot be opened ({error})")),
        Ok(found) => match as_it_must_be(&found, name, uid) {
            Ok(Found::Present) => None,
            // A sidecar SQLite removed after it was opened: not there.
            Ok(Found::Gone) => None,
            Err(problem) => Some(problem),
        },
    }
}

/// Makes `name` in `folder`, 0600 and never over a link, or checks the one
/// that is there.
pub(super) fn made_or_checked(folder: &Folder, name: &str, uid: u32) -> Result<(), String> {
    // Three times at most: another process may make it between the tries,
    // and SQLite may take it away again between a look and its check.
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
                Ok(found) => match as_it_must_be(&found, name, uid)? {
                    Found::Present => return Ok(()),
                    // SQLite took the sidecar away after it was found.
                    Found::Gone => {}
                },
                // SQLite took it away as the last process closed it.
                Err(Errno::NOENT) => {}
                Err(error) => return Err(format!("it cannot be opened ({error})")),
            },
            Err(error) => return Err(format!("it could not be made ({error})")),
        }
    }
    Err("it came and went while it was made".into())
}

/// What one look at a file of the log found, where nothing was wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Found {
    /// There, as it must be.
    Present,
    /// A sidecar with no name left: SQLite removed it after it was opened,
    /// as it removes a `-wal` file when its last process closes it.
    Gone,
}

/// Whether `found`, the file `name`, is as a log's file must be, from one
/// `fstat`. Only a sidecar may be gone: the log itself with no name left
/// is a problem.
fn as_it_must_be(found: &Folder, name: &str, uid: u32) -> Result<Found, String> {
    let stat = rustix::fs::fstat(found).map_err(|error| format!("it cannot be read ({error})"))?;
    if stat.st_nlink == 0 {
        if name == FILES[0] {
            return Err("it was removed while it was checked".into());
        }
        return Ok(Found::Gone);
    }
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
    Ok(Found::Present)
}

#[cfg(test)]
mod sidecars {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn opened(dir: &std::path::Path, name: &str) -> OwnedFd {
        let folder =
            rustix::fs::open(dir, OFlags::PATH | OFlags::DIRECTORY, Mode::empty()).unwrap();
        rustix::fs::openat(
            &folder,
            OsStr::new(name),
            OFlags::PATH | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .unwrap()
    }

    /// A sidecar SQLite removed between the look and its check has no
    /// name left: one `fstat` says it is gone, not a hard link. The log
    /// itself gone is a problem. One with a second name still is too.
    #[test]
    fn a_sidecar_removed_after_its_look_is_gone_and_the_log_is_not() {
        let dir = tempfile::tempdir().unwrap();
        let uid = rustix::process::geteuid().as_raw();
        let make = |name: &str| {
            let path = dir.path().join(name);
            std::fs::write(&path, "").unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
            path
        };
        let wal = make(FILES[1]);
        let found = opened(dir.path(), FILES[1]);
        assert_eq!(as_it_must_be(&found, FILES[1], uid), Ok(Found::Present));
        std::fs::remove_file(&wal).unwrap();
        assert_eq!(as_it_must_be(&found, FILES[1], uid), Ok(Found::Gone));

        let log = make(FILES[0]);
        let found = opened(dir.path(), FILES[0]);
        std::fs::remove_file(&log).unwrap();
        assert_eq!(
            as_it_must_be(&found, FILES[0], uid),
            Err("it was removed while it was checked".into())
        );

        let shm = make(FILES[2]);
        std::fs::hard_link(&shm, dir.path().join("elsewhere")).unwrap();
        let found = opened(dir.path(), FILES[2]);
        assert_eq!(
            as_it_must_be(&found, FILES[2], uid),
            Err("it has another name (a hard link)".into())
        );
    }
}
