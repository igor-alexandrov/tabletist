//! How a background service is, as it says it itself and as a window shows
//! it: nothing here names a connection, a statement or a path. The control
//! endpoint (`control`) and a desktop's link (`link`) both carry it.

use serde::{Deserialize, Serialize};

/// What the service is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Serving,
    /// It runs and serves nothing: [`Status::why`].
    Paused,
    Stopping,
}

/// Why nothing is served.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    /// The settings turn programmatic access off.
    AccessOff,
    /// The administrator's policy does, or could not be read.
    ForbiddenByPolicy,
    /// What the person approved is not there, does not verify against the
    /// keyring, or could not be checked without asking them.
    ApprovalsUnverified,
    /// The settings or the saved connections could not be read.
    FilesUnreadable,
    /// Something was taken away and could be kept nowhere: it holds only
    /// while this service serves nothing.
    WithdrawalUnsaved,
    /// It could not listen, or could not write the log of calls.
    Unavailable,
}

impl Why {
    /// Its code, as it is on the wire and in a command's words.
    pub fn code(self) -> &'static str {
        match self {
            Self::AccessOff => "access_off",
            Self::ForbiddenByPolicy => "forbidden_by_policy",
            Self::ApprovalsUnverified => "approvals_unverified",
            Self::FilesUnreadable => "files_unreadable",
            Self::WithdrawalUnsaved => "withdrawal_unsaved",
            Self::Unavailable => "unavailable",
        }
    }

    /// What it means, and what the person can do.
    pub fn said(self) -> &'static str {
        match self {
            Self::AccessOff => {
                "Programmatic access is off. Open Tabletist and turn on Allow programmatic \
                 access in Settings › Agents & CLI."
            }
            Self::ForbiddenByPolicy => {
                "Your administrator's policy turns programmatic access off, or could not be \
                 read: ask your administrator."
            }
            Self::ApprovalsUnverified => {
                "What programs may do could not be verified against the system keyring, or was \
                 never approved. Unlock the keyring, open Tabletist and review access."
            }
            Self::FilesUnreadable => {
                "Tabletist's settings or saved connections could not be read. Open Tabletist to \
                 see why."
            }
            Self::WithdrawalUnsaved => {
                "Access was taken away and that could not be saved, so nothing is served. Unlock \
                 the keyring, and check that Tabletist's folder can be written."
            }
            Self::Unavailable => {
                "The service could not listen for programs, or could not open its log of calls."
            }
        }
    }
}

/// Why no desktop can review a proposal now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewCode {
    /// On this system the service opens no window of its own.
    NotSupported,
    /// The service was started where there is no display.
    NoDisplay,
}

/// The service, as it says it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    /// Random for each start: which run this is, and no credential.
    pub instance: String,
    pub version: String,
    pub protocol: u32,
    pub state: State,
    pub why: Option<Why>,
    /// Seconds since 1970.
    pub started_at: u64,
    pub sessions: u32,
    /// The calls running now.
    pub calls: u32,
    pub proposals_pending: u32,
    pub proposals_executing: u32,
    pub desktops: u32,
    pub review_available: bool,
    pub review_why: Option<ReviewCode>,
    pub withdrawal_unsaved: bool,
}

/// Who serves programs, as a window has it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Supervision {
    /// This window does, or would: there is no background service.
    #[default]
    Embedded,
    /// The background service that opened this window, as it last said it
    /// is: this window shows its sessions and calls, and stops them.
    Attached(Box<Status>),
    /// A background service this window has no link to: `None` where it is
    /// of another version, or did not say how it is.
    Beside(Option<Box<Status>>),
    /// The background service is gone, and nothing serves programs until
    /// the person says what should.
    Gone,
}

impl Supervision {
    /// How the service says it is, where there is one that says it.
    pub fn status(&self) -> Option<&Status> {
        match self {
            Self::Attached(status) | Self::Beside(Some(status)) => Some(status),
            Self::Embedded | Self::Beside(None) | Self::Gone => None,
        }
    }

    /// Whether this window serves programs itself, as one with no service
    /// does.
    pub fn embedded(&self) -> bool {
        match self {
            Self::Embedded => true,
            Self::Attached(_) | Self::Beside(_) | Self::Gone => false,
        }
    }

    /// Whether a service keeps the record in step with the files, so that
    /// this window does not.
    pub fn served_elsewhere(&self) -> bool {
        match self {
            Self::Attached(_) | Self::Beside(_) => true,
            Self::Embedded | Self::Gone => false,
        }
    }

    pub fn attached(&self) -> bool {
        match self {
            Self::Attached(_) => true,
            Self::Embedded | Self::Beside(_) | Self::Gone => false,
        }
    }
}
