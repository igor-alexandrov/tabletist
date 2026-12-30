//! Who serves programs in a directory: the one process that holds the lock
//! file `mcp.lock` there, which every version of Tabletist takes before it
//! listens. An embedded server holds it for as long as it listens; a
//! service holds it for its whole life, whether it is listening or paused.
//!
//! The lock goes with the process, however that ends, and is never let go,
//! broken or deleted for another: a lock found held is another's.

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::endpoint;

/// The one owner of a directory, while it lives. Dropped, the lock is let
/// go.
#[derive(Debug)]
pub struct Owner {
    dir: PathBuf,
    _locked: std::fs::File,
}

/// How long a lock found held may take to be let go before it is taken
/// for another Tabletist's. A process this app starts gets a copy of every
/// descriptor, the lock's too, until it runs its program and closes the
/// copy: for that moment a lock let go is still held. Another Tabletist
/// holds it for as long as it serves.
pub const LOCK_GRACE: Duration = Duration::from_secs(2);

impl Owner {
    /// The directory `dir`, made private, and its lock, taken. Blocks for
    /// up to [`LOCK_GRACE`] while the lock is held, so it runs off the
    /// runtime and holds nothing else meanwhile. Why it could not, for the
    /// person: [`endpoint::ANOTHER_SERVES`] where another holds it.
    pub fn take(dir: &Path) -> Result<Self, String> {
        let shown = dir.display();
        crate::util::create_private_dir(dir)
            .map_err(|error| format!("could not make the folder {shown}: {error}"))?;
        // Only its owner can change a folder's mode: one that someone else
        // made there first is refused, not used. On Windows the folder is in
        // the user's own profile, which only they may change.
        #[cfg(unix)]
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
            .map_err(|error| format!("the folder {shown} is not yours to use: {error}"))?;
        // Held for as long as this lives: a second start stops here, before
        // it can write its key over this one's. A lock a stop just let go may
        // still be held by a process being started (see `LOCK_GRACE`).
        let locked = lock_file(dir).map_err(|error| {
            format!(
                "could not open {}: {error}",
                dir.join(endpoint::LOCK).display()
            )
        })?;
        match lock_within_grace(&locked) {
            Ok(()) => Ok(Self {
                dir: dir.to_owned(),
                _locked: locked,
            }),
            Err(std::fs::TryLockError::WouldBlock) => Err(endpoint::ANOTHER_SERVES.into()),
            Err(std::fs::TryLockError::Error(error)) => Err(format!(
                "could not lock {}: {error}",
                dir.join(endpoint::LOCK).display()
            )),
        }
    }

    /// The directory it owns.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Whether another process owns `dir`: it holds the lock, past
    /// [`LOCK_GRACE`]. Asks nothing of its socket, so that its log has no
    /// line of the asking. Blocks.
    pub fn is_another(dir: &Path) -> bool {
        dir.is_dir()
            && lock_file(dir).is_ok_and(|file| {
                matches!(
                    lock_within_grace(&file),
                    Err(std::fs::TryLockError::WouldBlock)
                )
            })
    }
}

/// Whether somebody owns `dir` at this moment. Makes nothing: no folder,
/// no lock file and no wait. An owner that is starting may miss a lock this
/// holds for an instant, which [`LOCK_GRACE`] covers; two that ask at once
/// do not see each other.
pub fn is_held(dir: &Path) -> std::io::Result<bool> {
    let file = match std::fs::File::open(dir.join(endpoint::LOCK)) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error),
    };
    match file.try_lock_shared() {
        Ok(()) => Ok(false),
        Err(std::fs::TryLockError::WouldBlock) => Ok(true),
        Err(std::fs::TryLockError::Error(error)) => Err(error),
    }
}

/// The directory's lock, opened, and made where there is none.
pub(crate) fn lock_file(dir: &Path) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(dir.join(endpoint::LOCK))
}

/// Takes the lock, waiting out [`LOCK_GRACE`] while it is held. Blocks.
pub(crate) fn lock_within_grace(file: &std::fs::File) -> Result<(), std::fs::TryLockError> {
    let deadline = std::time::Instant::now() + LOCK_GRACE;
    loop {
        match file.try_lock() {
            Err(std::fs::TryLockError::WouldBlock) if std::time::Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10));
            }
            taken => return taken,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_owner_holds_a_directory_until_it_is_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path().join("run");
        // Nothing there: nobody's, and asking makes nothing.
        assert!(!Owner::is_another(&at));
        assert!(!is_held(&at).unwrap());
        assert!(!at.exists());
        let owner = Owner::take(&at).unwrap();
        assert_eq!(owner.dir(), at);
        assert!(Owner::is_another(&at));
        assert!(is_held(&at).unwrap());
        assert_eq!(
            Owner::take(&at).map(|_| ()).unwrap_err(),
            endpoint::ANOTHER_SERVES
        );
        // The lock's file stays: it is the lock that says who owns it.
        drop(owner);
        assert!(at.join(endpoint::LOCK).exists());
        // A program another test starts just now may have a copy of it for a
        // moment (see `LOCK_GRACE`).
        let deadline = std::time::Instant::now() + LOCK_GRACE;
        while is_held(&at).unwrap() {
            assert!(std::time::Instant::now() < deadline, "it is still held");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!Owner::is_another(&at));
        Owner::take(&at).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn the_directory_and_the_lock_are_private() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path().join("run");
        std::fs::create_dir(&at).unwrap();
        std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o755)).unwrap();
        let _owner = Owner::take(&at).unwrap();
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&at), 0o700);
        assert_eq!(mode(&at.join(endpoint::LOCK)), 0o600);
    }
}
