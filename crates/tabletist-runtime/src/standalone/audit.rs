//! The standalone audit log (design §11): one file a profile and a user,
//! at a fixed place the operator lays out. The folders down to the
//! profile's are root's, checked by the trusted walk; the user's own
//! folder is the operator's too, owned by that user and 0700, and the
//! process never makes it. The log's files are made by the process, 0600,
//! never over a link; one that is there must be the user's, exactly 0600
//! and its only name (no hard link: no two logs, or another SQLite file,
//! share it), and is never repaired. The rollback journal SQLite may make
//! beside the log, the same way, is checked where it is there. On Windows
//! the user's folder stays the administrators', and its access control list
//! says what the user may do there (`windows`).

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use tabletist_access::Log;

use super::trust::Trust;
use super::user::User;
#[cfg(target_os = "linux")]
use linux::{existing, identity, made_or_checked, user_folder};
#[cfg(target_os = "macos")]
use macos::{existing, identity, made_or_checked, user_folder};
#[cfg(windows)]
use windows::{existing, identity, made_or_checked, user_folder};

pub use super::place::audit as root;

/// The log's file, and the two SQLite keeps beside it in WAL.
pub const FILES: [&str; 3] = ["audit.sqlite3", "audit.sqlite3-wal", "audit.sqlite3-shm"];

/// The rollback journal SQLite makes beside the log while it is not yet
/// in WAL, with the log's owner and mode. Never made by the process;
/// checked where it is there.
pub const JOURNAL: &str = "audit.sqlite3-journal";

/// The folder of `profile`'s log for `user`, as the operator lays
/// it out.
pub fn folder(profile: &str, user: User) -> PathBuf {
    PathBuf::from(root()).join(profile).join(user.to_string())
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

/// Checks the place of `profile`'s log for `user` and the files
/// there, without making any.
pub fn check(trust: &Trust, profile: &str, user: User) -> Result<Checked, Unavailable> {
    let (folder, logical) = user_folder(trust, profile, user)?;
    for name in FILES.into_iter().chain([JOURNAL]) {
        if let Some(problem) = existing(&folder, name, user) {
            return Err(unavailable(&logical.join(name), &problem));
        }
    }
    Ok(Checked {
        real: trust.real(&logical.join(FILES[0])),
        folder: logical,
    })
}

/// Opens `profile`'s log for `user`: its files made where they
/// are not there, each checked where it is.
pub fn open(trust: &Trust, profile: &str, user: User) -> Result<Log, Unavailable> {
    let (folder, logical) = user_folder(trust, profile, user)?;
    for name in FILES {
        made_or_checked(&folder, name, user)
            .map_err(|problem| unavailable(&logical.join(name), &problem))?;
    }
    if let Some(problem) = existing(&folder, JOURNAL, user) {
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
        if let Some(problem) = existing(&folder, name, user) {
            return Err(unavailable(&logical.join(name), &problem));
        }
    }
    Ok(log)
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
