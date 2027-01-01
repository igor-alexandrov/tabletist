//! Where a Files session writes what does not fit in memory: a folder of its
//! own, for as long as the session.
//!
//! SQL may read the folder DuckDB is given, and DuckDB makes it when it
//! first needs it and removes it when it is done. In a folder others may
//! write to, as the system's for temporary files is, someone else could then
//! make one by that name. So it is given a name inside a folder that only
//! this user may open, which is made first and stays until the session ends.

use std::path::{Path, PathBuf};

use crate::Access;

/// A folder made for one session, and the one inside it that is DuckDB's
/// to make.
pub(super) struct Folder {
    held: PathBuf,
    spill: PathBuf,
}

impl Folder {
    /// Makes one in the system's folder for temporary files. `None` where
    /// it cannot be made, or where another user could put a folder of
    /// theirs in its place: the session then keeps to memory.
    ///
    /// On Windows who may write there is in access control lists, which are
    /// not read here, and a service's folder may be one all users share. So
    /// a read-only session there, as every program's read has, always keeps
    /// to memory.
    pub(super) fn new(access: Access) -> Option<Self> {
        match access {
            Access::ReadOnly if !cfg!(unix) => None,
            Access::ReadOnly | Access::Writable => Self::within(&std::env::temp_dir()),
        }
    }

    fn within(base: &Path) -> Option<Self> {
        use std::hash::{BuildHasher as _, RandomState};
        // Links on the way are followed once, here. Windows' own spelling
        // of the result is not one DuckDB is given.
        #[cfg(unix)]
        let base = std::fs::canonicalize(base).ok()?;
        #[cfg(not(unix))]
        let base = std::path::absolute(base).ok()?;
        #[cfg(unix)]
        let builder = {
            let mut builder = std::fs::DirBuilder::new();
            std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
            builder
        };
        #[cfg(not(unix))]
        let builder = std::fs::DirBuilder::new();
        let held = (0..8).find_map(|_| {
            let name = RandomState::new().hash_one(std::process::id());
            let at = base.join(format!("tabletist-duckdb-{name:016x}"));
            // Fails where anything is there already, a link too.
            builder.create(&at).ok().map(|()| at)
        })?;
        let made = Self {
            spill: held.join("spill"),
            held,
        };
        made.stays().then_some(made)
    }

    /// Whether the folder is this user's alone, and nobody but them and
    /// root can rename or remove it or one above it.
    #[cfg(unix)]
    fn stays(&self) -> bool {
        use std::os::unix::fs::MetadataExt as _;
        const STICKY: u32 = 0o1000;
        const OTHERS_WRITE: u32 = 0o022;
        // Each itself, no link followed: a link is not a folder here.
        let folder = |at: &Path| {
            std::fs::symlink_metadata(at)
                .ok()
                .filter(|is| is.file_type().is_dir())
        };
        let Some(own) = folder(&self.held) else {
            return false;
        };
        let above = self.held.ancestors().skip(1).all(|at| {
            folder(at).is_some_and(|is| {
                (is.uid() == own.uid() || is.uid() == 0)
                    && (is.mode() & OTHERS_WRITE == 0 || is.mode() & STICKY != 0)
            })
        });
        above && own.mode() & 0o777 == 0o700 && self.owner() == Some(own.uid())
    }

    /// The user this process makes files as, its effective one: whose a
    /// file made in the folder now is.
    #[cfg(unix)]
    fn owner(&self) -> Option<u32> {
        use std::os::unix::fs::MetadataExt as _;
        let probe = self.held.join("owner");
        let made = std::fs::File::create_new(&probe).ok()?;
        let uid = made.metadata().ok().map(|is| is.uid());
        std::fs::remove_file(&probe).ok()?;
        uid
    }

    #[cfg(not(unix))]
    fn stays(&self) -> bool {
        true
    }

    /// The folder DuckDB is told of, which is not there yet.
    pub(super) fn at(&self) -> &Path {
        &self.spill
    }
}

impl Drop for Folder {
    /// DuckDB has removed its files with the session. Folders are removed
    /// only empty, and nothing in them is looked for: whatever is there is
    /// not known to be ours.
    fn drop(&mut self) {
        let _ = std::fs::remove_dir(&self.spill);
        let _ = std::fs::remove_dir(&self.held);
    }
}

/// DuckDB's connection with its folder, which goes after it.
pub(super) struct Session {
    pub(super) connection: duckdb::Connection,
    pub(super) _spill: Option<Folder>,
}

impl std::ops::Deref for Session {
    type Target = duckdb::Connection;

    fn deref(&self) -> &duckdb::Connection {
        &self.connection
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What does not fit goes to the folder, and all of it with the
    /// session.
    #[test]
    fn what_does_not_fit_is_written_there_and_removed() {
        let folder = Folder::new(Access::Writable).unwrap();
        let (held, spill) = (folder.held.clone(), folder.spill.clone());
        assert!(held.is_dir() && !spill.exists());
        let connection = duckdb::Connection::open_in_memory().unwrap();
        connection
            .execute_batch(&format!(
                "SET temp_directory = '{}'; SET memory_limit = '32MB'; SET threads = 1;
                 CREATE TEMP TABLE t AS SELECT hash(range) AS a, hash(range + 1) AS b
                 FROM range(4000000)",
                spill.display()
            ))
            .unwrap();
        let written: i64 = connection
            .query_row("SELECT count(*) FROM duckdb_temporary_files()", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert!(written > 0);
        assert!(spill.is_dir());
        drop(Session {
            connection,
            _spill: Some(folder),
        });
        assert!(!held.exists());
    }

    #[test]
    fn a_file_that_is_not_duckdbs_is_left() {
        let base = tempfile::tempdir().unwrap();
        let folder = Folder::within(base.path()).unwrap();
        let kept = folder.held.join("kept");
        std::fs::write(&kept, "").unwrap();
        drop(folder);
        assert!(kept.exists());
    }

    /// A folder anyone may rename things in, `/tmp` without its sticky bit,
    /// is not used, and nothing is left in it.
    #[cfg(unix)]
    #[test]
    fn a_folder_others_may_change_is_not_used() {
        use std::os::unix::fs::PermissionsExt as _;
        let base = tempfile::tempdir().unwrap();
        let mode = |mode| {
            std::fs::set_permissions(base.path(), std::fs::Permissions::from_mode(mode)).unwrap();
        };
        mode(0o777);
        assert!(Folder::within(base.path()).is_none());
        assert_eq!(std::fs::read_dir(base.path()).unwrap().count(), 0);
        mode(0o1777);
        assert!(Folder::within(base.path()).is_some());
        mode(0o700);
        // One whose own mode was opened is not either.
        let folder = Folder::within(base.path()).unwrap();
        std::fs::set_permissions(&folder.held, std::fs::Permissions::from_mode(0o777)).unwrap();
        assert!(!folder.stays());
        // Nor a link in its place, to a folder that would do.
        let held = folder.held.clone();
        std::fs::set_permissions(&held, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(folder.stays());
        let moved = base.path().join("moved");
        std::fs::rename(&held, &moved).unwrap();
        std::os::unix::fs::symlink(&moved, &held).unwrap();
        assert!(!folder.stays());
    }
}
