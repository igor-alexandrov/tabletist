//! The background service: what programs are served by with no window open
//! (`docs/superpowers/specs/2026-12-25-background-service-design.md`).
//!
//! `tabletist serve` runs it in the foreground (`run`); `tabletist
//! service start` starts one of its own (`launch`). It owns the agents'
//! directory for its whole life, as a window owns it while it serves
//! ([`crate::ownership`]), reads what the person approved and never gives
//! any more (`policy`), and is asked about itself through an endpoint of
//! its own ([`crate::control`]). Nothing starts it but a person's command.
//!
//! [`find`] says who owns the directory, for the commands and for
//! `tabletist doctor`.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tabletist_access::wire::{Request, Response};

use crate::backend::Beginning;
use crate::cli::Outcome;
use crate::control::{self, Ask, Status, Told, Untold};
use crate::ownership;

mod commands;
mod desktops;
mod launch;
mod policy;
pub mod readiness;
mod run;

pub use commands::{main, start, stop};
pub use launch::{Left, Restarted, restart};
pub use run::Setup;

/// What came of asking for a service to start or to stop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Asked {
    Done,
    /// Why not, in the words the command says it in, and what the service
    /// that was to start found of the approvals where that is why.
    Not(String, Option<readiness::Readiness>),
}

/// Who owns the agents' directory, and serves programs or would.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    /// The background service, of this protocol: as it says it is.
    Background(Box<Status>),
    /// A background service this program cannot ask.
    Incompatible { version: String, protocol: u32 },
    /// A window that serves programs itself, and its version where it said
    /// it.
    Embedded { version: Option<String> },
    /// Something holds the directory's lock, and does not say what it is.
    Inaccessible,
    /// Nobody.
    Stopped,
}

impl Found {
    /// Its word in a command's answer and in the doctor's report.
    pub fn state(&self) -> &'static str {
        match self {
            Self::Background(_) => "background",
            Self::Incompatible { .. } => "incompatible",
            Self::Embedded { .. } => "embedded",
            Self::Inaccessible => "inaccessible",
            Self::Stopped => "stopped",
        }
    }

    pub fn version(&self) -> Option<&str> {
        match self {
            Self::Background(status) => Some(&status.version),
            Self::Incompatible { version, .. } => Some(version),
            Self::Embedded { version } => version.as_deref(),
            Self::Inaccessible | Self::Stopped => None,
        }
    }
}

/// The owner of the directory, as `tabletist service status` and `tabletist
/// doctor` report it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Owned {
    /// `background`, `embedded`, `stopped`, `inaccessible` or
    /// `incompatible`.
    pub state: String,
    /// The owner's version, where it said it.
    pub version: Option<String>,
    /// The background service as it says it is.
    pub service: Option<Status>,
}

impl From<Found> for Owned {
    fn from(found: Found) -> Self {
        Self {
            state: found.state().to_owned(),
            version: found.version().map(str::to_owned),
            service: match found {
                Found::Background(status) => Some(*status),
                Found::Incompatible { .. }
                | Found::Embedded { .. }
                | Found::Inaccessible
                | Found::Stopped => None,
            },
        }
    }
}

/// How long an owner that says nothing is asked again: one that starts
/// holds the lock before it answers.
const STARTING: Duration = ownership::LOCK_GRACE;

/// Who owns `dir`. Makes and removes nothing there, opens no database, and
/// asks nothing but the two endpoints in it.
pub async fn find(dir: &Path) -> std::io::Result<Found> {
    find_within(dir, STARTING).await
}

/// The same, asking an owner that says nothing again for as long as `grace`.
/// With none it is asked once, and is `Inaccessible` though it lets the
/// directory go right after.
async fn find_within(dir: &Path, grace: Duration) -> std::io::Result<Found> {
    let deadline = tokio::time::Instant::now() + grace;
    loop {
        if let Some(service) = background(dir).await {
            return Ok(service);
        }
        if !ownership::is_held(dir)? {
            return Ok(Found::Stopped);
        }
        let embedded = match crate::cli::ask_at(dir, &Request::Status).await {
            Outcome::Answered(response) => match *response {
                Response::Status { version, .. } => Some(Some(version)),
                _ => Some(None),
            },
            // It proved the key of the endpoint programs reach.
            Outcome::Broke(_) => Some(None),
            Outcome::Failed(_) | Outcome::Interrupted => None,
        };
        // A service that came up between the two answers there as well.
        if let Some(service) = background(dir).await {
            return Ok(service);
        }
        if let Some(version) = embedded {
            return Ok(Found::Embedded { version });
        }
        if tokio::time::Instant::now() >= deadline {
            return Ok(Found::Inaccessible);
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// The background service in `dir`, where one answers.
async fn background(dir: &Path) -> Option<Found> {
    match control::ask(dir, Ask::Status {}).await {
        Ok(Told::Status(status)) => Some(Found::Background(Box::new(status))),
        Err(Untold::Incompatible { version, protocol }) => {
            Some(Found::Incompatible { version, protocol })
        }
        // It says it stops, or broke off: asked again while the lock is
        // held.
        Ok(Told::Stopping { .. } | Told::Busy(_) | Told::Shown | Told::Refused { .. })
        | Err(Untold::NotRunning | Untold::NotProven | Untold::NoAnswer) => None,
    }
}

/// Where the window of a start opens.
#[derive(Debug)]
pub enum Opening {
    /// The service opened it: this program is done.
    There,
    Here(Beginning),
}

/// Asks the service of `dir`, where there is one, to open the window a start
/// is for; `plain`: it asks for nothing else. Where the service cannot, the
/// window opens here, beside it. With no service nothing is asked and
/// nothing waits.
pub fn opening(dir: PathBuf, plain: bool) -> Opening {
    if !control::may_run(&dir) {
        return Opening::Here(Beginning::Embedded);
    }
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return Opening::Here(Beginning::Beside(dir));
    };
    runtime.block_on(async {
        match control::ask(&dir, Ask::Status {}).await {
            // Its files were left by one that is gone.
            Err(Untold::NotRunning) => return Opening::Here(Beginning::Embedded),
            // Of this build: a window of another is not the one started.
            Ok(Told::Status(status)) if plain && status.version == env!("CARGO_PKG_VERSION") => {
                if let Ok(Told::Shown) = control::ask(&dir, Ask::ShowDesktop {}).await {
                    return Opening::There;
                }
            }
            Ok(_) | Err(_) => {}
        }
        Opening::Here(Beginning::Beside(dir))
    })
}
