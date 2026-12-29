//! Whether a background service could verify now what the person approved,
//! found without starting one: nothing is served, written, locked or made.
//! It is a forecast. A service looks for itself, and only that look lets
//! anything be served.
//!
//! It says what was seen and not why. A keyring that gives nothing while it
//! may ask nothing can be locked, or not know this program, or have been
//! answered for one time only: the answer is the same.

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::policy;
use crate::control::Why;
use crate::paths::AppDirs;
use crate::secrets::{Keyring, SecretError, approvals_account};

/// How long the keyring may take, as in a look of the service's.
const KEYRING: Duration = Duration::from_secs(2);
/// How long the whole may take, and a process that makes it.
const SNAPSHOT: Duration = Duration::from_secs(4);
const PROCESS: Duration = Duration::from_secs(6);

/// The longest line a process that makes the check writes.
const MAX_LINE: usize = 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "verdict", rename_all = "snake_case")]
pub enum Readiness {
    /// What was approved verifies: a service would serve it.
    Verified,
    /// A service would be refused, or pause, for this.
    Refused { why: Why, detail: Option<Detail> },
    /// The check could not be made, or could not tell.
    Unknown,
}

/// More of [`Why::ApprovalsUnverified`], where it was seen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Detail {
    /// The keyring did not give it while it may ask nothing.
    KeyringInteractionNotAllowed,
    /// The keyring failed in another way, or there is none.
    KeyringUnavailable,
    KeyringNoAnswer,
    ApprovalMissing,
    ApprovalInvalid,
    SwitchNotApproved,
}

impl Readiness {
    /// What it means, and what the person can do.
    pub fn said(self) -> &'static str {
        match self {
            Self::Verified => "it could verify what you approved",
            Self::Refused {
                detail: Some(detail),
                ..
            } => detail.said(),
            Self::Refused { why, detail: None } => why.said(),
            Self::Unknown => "whether it could verify what you approved could not be told",
        }
    }
}

impl Detail {
    /// What was seen, and what can help: never why, which is not known.
    fn said(self) -> &'static str {
        match self {
            Self::KeyringInteractionNotAllowed if cfg!(target_os = "macos") => {
                "The system keyring did not give what you approved without asking you, so it could \
                 not be checked. It may be locked, or not let Tabletist read this whenever it \
                 needs to. In Tabletist, Settings › Agents & CLI, Authorize Keychain access… has the \
                 system ask you. Then try again."
            }
            Self::KeyringInteractionNotAllowed if cfg!(target_os = "linux") => {
                "The system keyring did not give what you approved without asking you, so it could \
                 not be checked. It may be locked. Unlock it, as with Unlock keyring… in \
                 Tabletist, Settings › Agents & CLI. Then try again."
            }
            Self::KeyringInteractionNotAllowed => {
                "The system keyring did not give what you approved without asking you, so it could \
                 not be checked. Open Tabletist and review access. Then try again."
            }
            Self::KeyringUnavailable => {
                "The system keyring could not be read: it is locked, or there is none. Unlock or \
                 start it, then try again."
            }
            Self::KeyringNoAnswer => {
                "The system keyring did not answer in time. See that it runs and is unlocked, then \
                 try again."
            }
            Self::ApprovalMissing => {
                "There is no saved approval of programmatic access: it was never approved, or \
                 part of it is gone. Open Tabletist and review access."
            }
            Self::ApprovalInvalid => {
                "The saved approval of programmatic access does not match the system keyring, or \
                 could not be read. Open Tabletist and review access."
            }
            Self::SwitchNotApproved => {
                "Programmatic access is on in the settings, and its switch was not approved. \
                 Open Tabletist and review access."
            }
        }
    }

    /// Whether the keyring gave nothing, which can pass by itself.
    pub(super) fn of_keyring(self) -> bool {
        matches!(
            self,
            Self::KeyringInteractionNotAllowed | Self::KeyringUnavailable | Self::KeyringNoAnswer
        )
    }

    pub(super) fn of(error: &SecretError) -> Self {
        match error {
            SecretError::InteractionNotAllowed => Self::KeyringInteractionNotAllowed,
            SecretError::Locked | SecretError::Unavailable => Self::KeyringUnavailable,
            SecretError::TimedOut => Self::KeyringNoAnswer,
        }
    }
}

/// Which program the answer is about: a keychain judges the one that asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckedBy {
    /// This program's file as it is on disk now, which a service would run.
    OwnFile,
    /// This process. On macOS a file that was replaced since it started may
    /// get another answer.
    ThisProcess,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checked {
    #[serde(flatten)]
    pub readiness: Readiness,
    pub checked_by: CheckedBy,
}

/// What came of [`authorize`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Authorized {
    /// Whether the keyring gave the anchor to the read that could ask: not
    /// where it has none. It does not say that the person was asked, or that
    /// a service can read it now.
    pub given: bool,
    #[serde(flatten)]
    pub checked: Checked,
}

/// Makes the check, asking the person nothing.
pub async fn check(dirs: &AppDirs, keyring: &Keyring) -> Checked {
    check_within(dirs, keyring, PROCESS).await
}

/// [`check`] in no more than `time`. What did not come by then is not known.
pub async fn check_within(dirs: &AppDirs, keyring: &Keyring, time: Duration) -> Checked {
    // Only the keychain judges the program that asks. This one's own path
    // and no other is run, and never for a keyring that is not the system's:
    // the process would ask the real one.
    if cfg!(target_os = "macos")
        && keyring.is_native()
        && let Ok(program) = std::env::current_exe()
        && let Some(readiness) = own_file(&program, time.min(PROCESS)).await
    {
        return Checked {
            readiness,
            checked_by: CheckedBy::OwnFile,
        };
    }
    Checked {
        readiness: looked(dirs, keyring, time.min(SNAPSHOT), policy::printed).await,
        checked_by: CheckedBy::ThisProcess,
    }
}

/// Reads the approvals' anchor once in a way that lets the system ask the
/// person, who pressed a button for it, and then makes the check. The read
/// approves nothing: what it gave is dropped where it was read. Waits for as
/// long as the system's question is open.
pub async fn authorize(dirs: &AppDirs, keyring: &Keyring) -> Authorized {
    let account = approvals_account(&dirs.state);
    let given = keyring.ask(&account).answered().await.unwrap_or(false);
    Authorized {
        given,
        checked: check(dirs, keyring).await,
    }
}

/// `program`'s answer to `serve --check`. `None` where it did not start.
async fn own_file(program: &Path, time: Duration) -> Option<Readiness> {
    let mut child = {
        let _alone = tabletist_db::starting::alone();
        tokio::process::Command::new(program)
            .args(["serve", "--check"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .ok()?
    };
    let mut stdout = child.stdout.take()?;
    let line = crate::endpoint::read_line(&mut stdout, MAX_LINE);
    let line = tokio::time::timeout(time, line).await;
    // It has said its line, or says none: nothing of it is left behind.
    let _ = child.kill().await;
    let said = match line {
        Ok(Ok(Some(line))) => serde_json::from_slice(&line).ok(),
        Ok(Ok(None) | Err(_)) | Err(_) => None,
    };
    Some(said.unwrap_or(Readiness::Unknown))
}

/// The check, made by this process.
pub(super) async fn snapshot(dirs: &AppDirs, keyring: &Keyring) -> Readiness {
    looked(dirs, keyring, SNAPSHOT, policy::printed).await
}

/// The check in no more than `time`. `printed` describes the files that it
/// reads. Every look at the disk is off the runtime's own threads: one that
/// does not come back would hold up the clock too.
async fn looked(
    dirs: &AppDirs,
    keyring: &Keyring,
    time: Duration,
    printed: impl Fn(&AppDirs) -> Vec<policy::Print> + Clone + Send + 'static,
) -> Readiness {
    let looking = async {
        let mut found = Readiness::Unknown;
        for _ in 0..3 {
            let (of, prints) = (dirs.clone(), printed.clone());
            let before = tokio::task::spawn_blocking(move || prints(&of)).await;
            let read = keyring.read_quietly(&approvals_account(&dirs.state));
            let anchor = tokio::time::timeout(KEYRING, read.wait()).await;
            let anchor = anchor.unwrap_or(Err(SecretError::TimedOut));
            let (of, prints) = (dirs.clone(), printed.clone());
            let peeked = tokio::task::spawn_blocking(move || {
                let found = policy::peek(&of, anchor);
                (found, prints(&of))
            });
            // There is no lock: a write may have been under way, which
            // changes a file, or has the anchor name a record to come.
            let (still, peeked) = match (before, peeked.await) {
                (Ok(before), Ok((peeked, after))) => (before == after, peeked),
                (Err(_), _) | (_, Err(_)) => (false, Readiness::Unknown),
            };
            found = if still { peeked } else { Readiness::Unknown };
            let invalid = Readiness::Refused {
                why: Why::ApprovalsUnverified,
                detail: Some(Detail::ApprovalInvalid),
            };
            if still && found != invalid {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        found
    };
    let found = tokio::time::timeout(time, looking).await;
    found.unwrap_or(Readiness::Unknown)
}

#[cfg(test)]
mod tests;
