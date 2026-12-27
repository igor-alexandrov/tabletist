//! Which file a SQLite session has open, so that a proposed change is
//! written to the file it was previewed on and to no other file at that
//! path.
//!
//! On Unix it is the device and inode the path names, read with `stat`.
//! Nothing is opened for it: POSIX record locks belong to the process, and
//! closing *any* descriptor of a file releases every lock the process holds
//! on it, its SQLite sessions' included. SQLite's own `HAS_MOVED` file
//! control then says whether the file the session has open is still the one
//! at the path (not renamed, unlinked or replaced).
//!
//! On Windows it is the volume and file index of a handle opened beside the
//! session's: a lock there belongs to the handle that took it, and another
//! handle's close does not release it. SQLite opens its file without
//! `FILE_SHARE_DELETE`, so the file cannot be renamed or deleted while a
//! session has it open.
//!
//! Limits: the identity is not held. A file deleted after its preview,
//! whose inode a new file at the same path is given, has the same identity;
//! the write then compares the new file's metadata and rows, whole, with
//! the preview's, and goes on only where they are the same, which is the
//! same logical state. Elsewhere (neither Unix nor Windows) there is no
//! identity, and no SQLite proposal is written.

use std::path::{Path, PathBuf};

/// The file a path names now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FileId {
    #[cfg(unix)]
    device: u64,
    #[cfg(unix)]
    inode: u64,
    #[cfg(windows)]
    handle: std::sync::Arc<same_file::Handle>,
}

impl FileId {
    /// The file `path` names, or `None` where it cannot be told.
    pub(crate) fn of(path: &Path) -> Option<Self> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            // `stat`: nothing is opened, so no lock of this process is let go.
            let metadata = std::fs::metadata(path).ok()?;
            metadata.is_file().then(|| Self {
                device: metadata.dev(),
                inode: metadata.ino(),
            })
        }
        #[cfg(windows)]
        {
            same_file::Handle::from_path(path).ok().map(|handle| Self {
                handle: std::sync::Arc::new(handle),
            })
        }
        #[cfg(not(any(unix, windows)))]
        {
            let _ = path;
            None
        }
    }
}

/// A session's file: the path it opened, and the file the path named
/// before the open and after the session's first reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OpenedFile {
    path: PathBuf,
    id: FileId,
}

impl OpenedFile {
    /// The path it was opened at.
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// The file `path` named before and after `connection` opened it and
    /// read from it, where it was the same one.
    pub(crate) fn of(
        path: &Path,
        before: Option<FileId>,
        connection: &rusqlite::Connection,
    ) -> Option<Self> {
        let after = FileId::of(path)?;
        (before? == after && !moved(connection)?).then(|| Self {
            path: path.to_path_buf(),
            id: after,
        })
    }

    /// Whether the file `connection` (this session's) has open is still
    /// this one, at its path. Asked under the write's lock and again
    /// before its `COMMIT`.
    pub(crate) fn still(&self, connection: &rusqlite::Connection) -> bool {
        FileId::of(&self.path).is_some_and(|now| now == self.id) && moved(connection) == Some(false)
    }

    /// The device and inode of the file.
    #[cfg(unix)]
    pub(crate) fn numbers(&self) -> Option<(u64, u64)> {
        Some((self.id.device, self.id.inode))
    }

    /// The serial number of the file's volume and its index there, from the
    /// handle this identity holds.
    #[cfg(windows)]
    pub(crate) fn numbers(&self) -> Option<(u64, u64)> {
        let file = winapi_util::file::information(self.id.handle.as_file()).ok()?;
        Some((file.volume_serial_number(), file.file_index()))
    }

    /// Whether `other` is the same file at the same path.
    pub(crate) fn same(&self, other: &Self) -> bool {
        self == other
    }
}

/// Whether the file `main` has open was renamed, unlinked or replaced at
/// its path since it was opened: SQLite's own `HAS_MOVED`, which compares
/// the open descriptor with the path without opening anything.
#[cfg(unix)]
fn moved(connection: &rusqlite::Connection) -> Option<bool> {
    let mut moved: std::ffi::c_int = 0;
    connection
        .file_control(
            Some(rusqlite::MAIN_DB),
            rusqlite::FileControl::HasMoved(&mut moved),
        )
        .ok()?;
    Some(moved != 0)
}

/// Windows: SQLite's file cannot be renamed or deleted while it is open.
#[cfg(not(unix))]
fn moved(_connection: &rusqlite::Connection) -> Option<bool> {
    Some(false)
}

#[cfg(test)]
#[cfg(windows)]
mod tests {
    use super::*;

    #[test]
    fn a_files_numbers_are_the_volumes_and_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let numbers = |name: &str| {
            let path = dir.path().join(name);
            let connection = rusqlite::Connection::open(&path).unwrap();
            connection
                .execute_batch("CREATE TABLE IF NOT EXISTS t (id INTEGER PRIMARY KEY)")
                .unwrap();
            let opened = OpenedFile::of(&path, FileId::of(&path), &connection).unwrap();
            opened.numbers().unwrap()
        };
        let (volume, file) = numbers("a.db");
        assert_eq!(numbers("a.db"), (volume, file));
        let (beside, other) = numbers("b.db");
        assert_eq!(beside, volume);
        assert_ne!(other, file);
    }
}

// Unix: Windows renames no file over one that is open.
#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn a_file_replaced_at_its_path_is_another() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.db");
        let other = dir.path().join("b.db");
        rusqlite::Connection::open(&path)
            .unwrap()
            .execute_batch("CREATE TABLE t (id INTEGER PRIMARY KEY)")
            .unwrap();
        rusqlite::Connection::open(&other)
            .unwrap()
            .execute_batch("CREATE TABLE t (id INTEGER PRIMARY KEY)")
            .unwrap();
        let connection = rusqlite::Connection::open(&path).unwrap();
        connection
            .query_row("SELECT count(*) FROM t", [], |_| Ok(()))
            .unwrap();
        let opened = OpenedFile::of(&path, FileId::of(&path), &connection).unwrap();
        assert!(opened.still(&connection));
        std::fs::rename(&other, &path).unwrap();
        assert!(!opened.still(&connection));
        assert_eq!(OpenedFile::of(&path, FileId::of(&path), &connection), None);
    }
}
