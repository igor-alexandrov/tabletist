//! The walk on Linux, from `/` with descriptors: every folder is opened
//! without following a link and must be root's and writable by no group and
//! no other user; the file itself is first opened as a path (`O_PATH`), so
//! that a FIFO or a device is looked at and never read; then it must be a
//! regular file, root's, writable by no group and no other user, within its
//! bound. It is opened for reading from its folder's descriptor, and must
//! be the file the walk found. What is read is what is checked and used.

use std::ffi::{OsStr, OsString};
use std::io::Read;
use std::os::fd::{AsFd, OwnedFd};
use std::path::{Component, Path, PathBuf};

use rustix::fs::{CWD, FileType, Mode, OFlags, Stat};
use rustix::io::Errno;

use super::{Found, Kind, Trusted, Untrusted, normal};

/// Where the walk starts and whom it trusts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trust {
    base: PathBuf,
    owner: u32,
}

impl Trust {
    /// The system's: from `/`, root's.
    pub fn system() -> Self {
        Self {
            base: PathBuf::from("/"),
            owner: 0,
        }
    }

    /// The same walk with `base` standing for `/` and `owner` for root: for
    /// tests, which cannot make files root's. Never in a release.
    #[cfg(any(test, feature = "testing"))]
    pub fn under(base: impl Into<PathBuf>, owner: u32) -> Self {
        Self {
            base: base.into(),
            owner,
        }
    }

    /// The owner every folder and file must have.
    pub fn owner(&self) -> u32 {
        self.owner
    }

    /// Where `logical`, an absolute path as a profile names it, is on this
    /// system: itself, or under the test's folder.
    pub fn real(&self, logical: &Path) -> PathBuf {
        self.base.join(logical.strip_prefix("/").unwrap_or(logical))
    }

    /// Reads the file at `logical` (absolute and normal), at most its
    /// kind's bound.
    pub fn read(&self, logical: &Path, kind: Kind) -> Result<Trusted, Untrusted> {
        normal(logical)?;
        let (folder, leaf) = self.folder_of(logical)?;
        let seen = self.leaf(&folder, &leaf, logical)?;
        if u64::try_from(seen.st_size).unwrap_or(u64::MAX) > kind.bound() {
            return Err(Untrusted::TooLarge(logical.to_path_buf()));
        }
        if kind == Kind::Secret && seen.st_mode & 0o007 != 0 {
            return Err(Untrusted::OthersMayRead(logical.to_path_buf()));
        }
        let unreadable =
            |error: Errno| Untrusted::Unreadable(logical.to_path_buf(), error.to_string());
        let opened = rustix::fs::openat(
            &folder,
            leaf.as_os_str(),
            OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(|error| match error {
            Errno::LOOP => Untrusted::Link(logical.to_path_buf()),
            error => unreadable(error),
        })?;
        let now = rustix::fs::fstat(&opened).map_err(unreadable)?;
        if (now.st_dev, now.st_ino) != (seen.st_dev, seen.st_ino) {
            return Err(Untrusted::Replaced(logical.to_path_buf()));
        }
        let mut bytes = Vec::new();
        std::fs::File::from(opened)
            .take(kind.bound() + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| {
                Untrusted::Unreadable(logical.to_path_buf(), error.kind().to_string())
            })?;
        if bytes.len() as u64 > kind.bound() {
            return Err(Untrusted::TooLarge(logical.to_path_buf()));
        }
        Ok(Trusted {
            path: logical.to_path_buf(),
            bytes,
        })
    }

    /// Checks the file at `logical` as [`Self::read`] would, and opens it
    /// for reading as this process, as the call will, without reading a
    /// byte of it: for `doctor`, which says whether a password file can be
    /// used and never reads what it holds. An empty password file is
    /// refused, as reading it would be.
    pub fn look(&self, logical: &Path, kind: Kind) -> Result<(), Untrusted> {
        normal(logical)?;
        let (folder, leaf) = self.folder_of(logical)?;
        let seen = self.leaf(&folder, &leaf, logical)?;
        if u64::try_from(seen.st_size).unwrap_or(u64::MAX) > kind.bound() {
            return Err(Untrusted::TooLarge(logical.to_path_buf()));
        }
        if kind == Kind::Secret && seen.st_mode & 0o007 != 0 {
            return Err(Untrusted::OthersMayRead(logical.to_path_buf()));
        }
        if kind == Kind::Secret && seen.st_size == 0 {
            return Err(Untrusted::Empty(logical.to_path_buf()));
        }
        let unreadable =
            |error: Errno| Untrusted::Unreadable(logical.to_path_buf(), error.to_string());
        // Opened as `read` opens it, so a file this user may not read is
        // found here; closed unread.
        let opened = rustix::fs::openat(
            &folder,
            leaf.as_os_str(),
            OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(|error| match error {
            Errno::LOOP => Untrusted::Link(logical.to_path_buf()),
            error => unreadable(error),
        })?;
        let now = rustix::fs::fstat(&opened).map_err(unreadable)?;
        if (now.st_dev, now.st_ino) != (seen.st_dev, seen.st_ino) {
            return Err(Untrusted::Replaced(logical.to_path_buf()));
        }
        Ok(())
    }

    /// Finds the file at `logical` as [`Self::read`] would, and reads its
    /// first `head` bytes alone: for a SQLite snapshot, which its driver
    /// opens.
    pub fn find(&self, logical: &Path, head: usize) -> Result<Found, Untrusted> {
        normal(logical)?;
        let (folder, leaf) = self.folder_of(logical)?;
        let seen = self.leaf(&folder, &leaf, logical)?;
        let unreadable =
            |error: Errno| Untrusted::Unreadable(logical.to_path_buf(), error.to_string());
        let opened = rustix::fs::openat(
            &folder,
            leaf.as_os_str(),
            OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(unreadable)?;
        let now = rustix::fs::fstat(&opened).map_err(unreadable)?;
        if (now.st_dev, now.st_ino) != (seen.st_dev, seen.st_ino) {
            return Err(Untrusted::Replaced(logical.to_path_buf()));
        }
        let mut header = Vec::new();
        std::fs::File::from(opened)
            .take(head as u64)
            .read_to_end(&mut header)
            .map_err(|error| {
                Untrusted::Unreadable(logical.to_path_buf(), error.kind().to_string())
            })?;
        Ok(Found {
            real: self.real(logical),
            id: (seen.st_dev, seen.st_ino),
            header,
        })
    }

    /// Whether the file at `logical` is still the one `found` was, and still
    /// trusted, without opening it to read: a process that closes a file it
    /// opened lets go of every POSIX lock it holds on it, a database
    /// driver's too. Closing one opened as a path (`O_PATH`) does not.
    pub fn still(&self, logical: &Path, found: &Found) -> Result<(), Untrusted> {
        normal(logical)?;
        let (folder, leaf) = self.folder_of(logical)?;
        let now = self.leaf(&folder, &leaf, logical)?;
        match (now.st_dev, now.st_ino) == found.id {
            true => Ok(()),
            false => Err(Untrusted::Replaced(logical.to_path_buf())),
        }
    }

    /// Whether `name` is absent from the folder `logical` is in, every
    /// folder on the way trusted: a file the walk could not find there.
    pub fn absent_beside(&self, logical: &Path, name: &OsStr) -> Result<bool, Untrusted> {
        normal(logical)?;
        let (folder, _) = self.folder_of(logical)?;
        match rustix::fs::openat(
            &folder,
            name,
            OFlags::PATH | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        ) {
            Err(Errno::NOENT) => Ok(true),
            Ok(_) => Ok(false),
            Err(error) => Err(Untrusted::Unreadable(
                logical.to_path_buf(),
                error.to_string(),
            )),
        }
    }

    /// Checks every folder from `/` to the one `logical` is in, and gives
    /// that folder, opened as a path, with the file's name.
    fn folder_of(&self, logical: &Path) -> Result<(OwnedFd, OsString), Untrusted> {
        let parts: Vec<&OsStr> = logical
            .components()
            .filter_map(|part| match part {
                Component::Normal(part) => Some(part),
                _ => None,
            })
            .collect();
        let Some((leaf, folders)) = parts.split_last() else {
            return Err(Untrusted::NotNormal(logical.display().to_string()));
        };
        Ok((self.walk(folders)?, leaf.to_os_string()))
    }

    /// Checks every folder from `/` to `logical` itself, and gives that
    /// folder, opened as a path: for the audit log's place.
    pub fn folder_at(&self, logical: &Path) -> Result<OwnedFd, Untrusted> {
        normal(logical)?;
        let parts: Vec<&OsStr> = logical
            .components()
            .filter_map(|part| match part {
                Component::Normal(part) => Some(part),
                _ => None,
            })
            .collect();
        self.walk(&parts)
    }

    /// Opens `/`, then each of `folders` from the one before, checking
    /// each, and gives the last.
    fn walk(&self, folders: &[&OsStr]) -> Result<OwnedFd, Untrusted> {
        let unreadable =
            |at: &Path, error: Errno| Untrusted::Unreadable(at.to_path_buf(), error.to_string());
        let mut at = PathBuf::from("/");
        let mut folder = rustix::fs::openat(
            CWD,
            &self.base,
            OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(|error| unreadable(&at, error))?;
        self.folder(&folder, &at)?;
        for part in folders {
            at.push(part);
            folder = rustix::fs::openat(
                &folder,
                *part,
                OFlags::PATH | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                Mode::empty(),
            )
            .map_err(|error| match error {
                Errno::NOENT => Untrusted::MissingFolder(at.clone()),
                // A link, opened without following it, as a folder.
                Errno::LOOP | Errno::NOTDIR => self.not_a_folder(&at),
                error => unreadable(&at, error),
            })?;
            self.folder(&folder, &at)?;
        }
        Ok(folder)
    }

    /// Why `at`, which did not open as a folder, is not one: a link, or
    /// something else.
    fn not_a_folder(&self, at: &Path) -> Untrusted {
        match std::fs::symlink_metadata(self.real(at)) {
            Ok(found) if found.file_type().is_symlink() => Untrusted::Link(at.to_path_buf()),
            Ok(_) => Untrusted::NotAFolder(at.to_path_buf()),
            Err(_) => Untrusted::MissingFolder(at.to_path_buf()),
        }
    }

    /// Checks one folder on the way, by its descriptor.
    fn folder(&self, folder: &impl AsFd, at: &Path) -> Result<(), Untrusted> {
        let stat = rustix::fs::fstat(folder)
            .map_err(|error| Untrusted::Unreadable(at.to_path_buf(), error.to_string()))?;
        if FileType::from_raw_mode(stat.st_mode) != FileType::Directory {
            return Err(Untrusted::NotAFolder(at.to_path_buf()));
        }
        self.held(&stat, at)
    }

    /// Looks at the file `leaf` in `folder` without reading it: opened as
    /// a path, not following a link.
    fn leaf(&self, folder: &OwnedFd, leaf: &OsStr, logical: &Path) -> Result<Stat, Untrusted> {
        let path = rustix::fs::openat(
            folder,
            leaf,
            OFlags::PATH | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(|error| match error {
            Errno::NOENT => Untrusted::Absent(logical.to_path_buf()),
            error => Untrusted::Unreadable(logical.to_path_buf(), error.to_string()),
        })?;
        let stat = rustix::fs::fstat(&path)
            .map_err(|error| Untrusted::Unreadable(logical.to_path_buf(), error.to_string()))?;
        match FileType::from_raw_mode(stat.st_mode) {
            FileType::RegularFile => {}
            FileType::Symlink => return Err(Untrusted::Link(logical.to_path_buf())),
            _ => return Err(Untrusted::NotAFile(logical.to_path_buf())),
        }
        self.held(&stat, logical)?;
        Ok(stat)
    }

    /// Whether an entry is the trusted owner's and writable by no group and
    /// no other user.
    fn held(&self, stat: &Stat, at: &Path) -> Result<(), Untrusted> {
        if stat.st_uid != self.owner {
            return Err(Untrusted::NotRoots(at.to_path_buf()));
        }
        if stat.st_mode & 0o022 != 0 {
            return Err(Untrusted::Writable(at.to_path_buf()));
        }
        Ok(())
    }
}
