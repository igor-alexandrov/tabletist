//! Starting and stopping the background service from a command.
//!
//! A start runs `tabletist serve --detached` with a pipe for its standard
//! output and nothing for the other two. The child leaves the terminal's
//! session itself, and writes one line once it serves, or why it does not
//! ([`Said`]). The line alone is not believed: the service is then asked,
//! through its key, whether it is the same run.
//!
//! The only process ever ended here is the child, through the handle this
//! program holds, and only where it did not get ready in time. An owner
//! found is asked to stop or left alone.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::process::{Child, Command};
use tokio::time::Instant;

use super::{Found, find};
use crate::control::{self, Ask, State, Status, Told};
use crate::ownership;

/// How long a start may take, and a stop.
pub(super) const TIME: Duration = Duration::from_secs(15);

/// How long an owner may hold the lock and say nothing before a start gives
/// up on it: a service that is starting reads the keyring first.
const SILENT: Duration = Duration::from_secs(8);

/// The longest line a child writes.
const MAX_LINE: usize = 4 * 1024;

/// The child's one line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "said", rename_all = "snake_case")]
pub(super) enum Said {
    Ready { instance: String },
    NotReady { code: String, message: String },
}

/// What a start came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Started {
    Anew(Box<Status>),
    AlreadyRunning(Box<Status>),
    /// Somebody else owns the directory, who is no service to be used.
    Conflict(Found),
    /// The service said why it does not start.
    NotReady {
        code: String,
        message: String,
    },
    TimedOut,
}

/// What a stop came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Counts {
    pub sessions: u32,
    pub discarded: u32,
    pub executing: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Stopped {
    /// With what ended with it, where it said so: it can go before its
    /// answer came, or have been stopping already.
    Ended(Option<Counts>),
    NotRunning,
    /// Another run of the service than the one that was meant is there. It
    /// was not asked.
    Replaced,
    Conflict(Found),
    TimedOut,
}

/// The program a background service runs: this one, or what starts it
/// where it cannot be started itself. An AppImage's program is in a mount
/// that goes with this process, so the AppImage is started. `tabletist.com`
/// is Windows' console program; the service is the one beside it that has
/// no console.
fn program() -> std::io::Result<PathBuf> {
    let exe = std::env::current_exe()?;
    if cfg!(target_os = "linux") {
        let of = |name: &str| std::env::var_os(name).map(PathBuf::from);
        // Both are inherited by whatever an AppImage starts, a terminal
        // among them: they are ours only where this program is inside.
        if let (Some(image), Some(mount)) = (of("APPIMAGE"), of("APPDIR"))
            && image.is_file()
            && exe.starts_with(&mount)
        {
            return Ok(image);
        }
    }
    if cfg!(windows) && exe.extension().is_some_and(|ending| ending == "com") {
        let windowed = exe.with_extension("exe");
        if windowed.is_file() {
            return Ok(windowed);
        }
    }
    Ok(exe)
}

/// Starts `tabletist serve` for `dir`, with a pipe to say its line on.
fn spawn(dir: &Path) -> std::io::Result<Child> {
    let mut command = Command::new(program()?);
    command
        .args(["serve", "--detached", "--endpoint"])
        .arg(std::path::absolute(dir)?)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        // Ended here only where that is said, never by a drop.
        .kill_on_drop(false);
    // Not where the command was typed: that folder may be on a disk the
    // person wants to eject.
    if let Some(home) = std::env::home_dir().filter(|home| home.is_dir()) {
        command.current_dir(home);
    }
    #[cfg(windows)]
    {
        // No console, a group of its own, and out of the terminal's job
        // where that lets it: else it goes when the job does.
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
        let alone = DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP;
        command.creation_flags(alone | CREATE_BREAKAWAY_FROM_JOB);
        if let Ok(child) = command.spawn() {
            return Ok(child);
        }
        command.creation_flags(alone);
    }
    command.spawn()
}

/// Leaves the terminal and its session, so that neither's end is the
/// service's.
pub(super) fn detach() -> std::io::Result<()> {
    #[cfg(unix)]
    rustix::process::setsid()?;
    Ok(())
}

/// Starts the service in `dir`, or finds it running.
pub(super) async fn start(dir: &Path) -> std::io::Result<Started> {
    start_within(dir, TIME).await
}

async fn start_within(dir: &Path, time: Duration) -> std::io::Result<Started> {
    let begun = Instant::now();
    let deadline = begun + time;
    loop {
        match find(dir).await? {
            Found::Background(status) => match status.state {
                State::Serving | State::Paused => return Ok(Started::AlreadyRunning(status)),
                // Its place is free in a moment.
                State::Stopping => {}
            },
            Found::Inaccessible if begun.elapsed() < SILENT => {}
            other @ (Found::Incompatible { .. } | Found::Embedded { .. } | Found::Inaccessible) => {
                return Ok(Started::Conflict(other));
            }
            Found::Stopped => {
                let mut child = spawn(dir)?;
                let said = tokio::time::timeout_at(deadline, said(&mut child)).await;
                if let Ok(Some(Said::NotReady { .. })) = &said {
                    // On its way out: nothing of it is left once this says so.
                    let gone = tokio::time::timeout(Duration::from_secs(3), child.wait()).await;
                    if gone.is_err() {
                        end(&mut child).await;
                    }
                }
                match said {
                    // Another start was first: it is found the next time.
                    Ok(Some(Said::NotReady { code, .. })) if code == super::commands::OWNED => {}
                    Ok(Some(Said::NotReady { code, message })) => {
                        return Ok(Started::NotReady { code, message });
                    }
                    Ok(Some(Said::Ready { instance })) => {
                        if let Ok(Told::Status(status)) = control::ask(dir, Ask::Status {}).await
                            && status.instance == instance
                        {
                            return Ok(Started::Anew(Box::new(status)));
                        }
                        // Ready, and not there: stopped by somebody since,
                        // or not what it said.
                        end(&mut child).await;
                        return Ok(Started::NotReady {
                            code: "not_proven".into(),
                            message: "The service said it was ready, and could not be asked."
                                .into(),
                        });
                    }
                    Ok(None) => {
                        end(&mut child).await;
                        return Ok(Started::NotReady {
                            code: "internal".into(),
                            message: "The service ended before it was ready.".into(),
                        });
                    }
                    Err(_) => {
                        end(&mut child).await;
                        return Ok(Started::TimedOut);
                    }
                }
            }
        }
        if Instant::now() >= deadline {
            return Ok(Started::TimedOut);
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// The child's line; `None` where it ended, or wrote something else.
async fn said(child: &mut Child) -> Option<Said> {
    let mut stdout = child.stdout.take()?;
    let line = crate::endpoint::read_line(&mut stdout, MAX_LINE).await;
    serde_json::from_slice(&line.ok()??).ok()
}

/// Ends the child this program started and still holds: asked first, which
/// lets it put its files away, then made to. Its id cannot be another's:
/// the child has not been waited for.
async fn end(child: &mut Child) {
    #[cfg(unix)]
    if let Some(id) = child.id()
        && let Some(id) = i32::try_from(id)
            .ok()
            .and_then(rustix::process::Pid::from_raw)
    {
        let _ = rustix::process::kill_process(id, rustix::process::Signal::TERM);
        if tokio::time::timeout(Duration::from_secs(3), child.wait())
            .await
            .is_ok()
        {
            return;
        }
    }
    let _ = child.kill().await;
}

/// Asks the service in `dir` to stop, and waits until it let the directory
/// go. Ends nothing itself. `meant`: the run whoever asks was shown; with
/// none it is the one found now. Another that takes its place on the way is
/// not stopped: the question names the run, and the service refuses it.
pub(super) async fn stop(dir: &Path, meant: Option<&str>) -> std::io::Result<Stopped> {
    stop_within(dir, meant, TIME).await
}

async fn stop_within(dir: &Path, meant: Option<&str>, time: Duration) -> std::io::Result<Stopped> {
    let deadline = Instant::now() + time;
    let mut counts = None;
    let mut stopping: Option<String> = None;
    loop {
        match (find(dir).await?, &stopping) {
            // Another one, started since: ours is over.
            (Found::Background(status), Some(ours)) if status.instance != *ours => break,
            (Found::Background(status), None)
                if meant.is_some_and(|meant| status.instance != meant) =>
            {
                return Ok(Stopped::Replaced);
            }
            (Found::Background(status), _) => {
                let instance = status.instance.clone();
                if status.state != State::Stopping
                    && let Ok(Told::Stopping {
                        sessions,
                        discarded,
                        executing,
                        ..
                    }) = control::ask(dir, Ask::Stop { instance }).await
                {
                    counts = Some(Counts {
                        sessions,
                        discarded,
                        executing,
                    });
                }
                stopping = Some(status.instance.clone());
            }
            (Found::Stopped, Some(_)) => break,
            (Found::Stopped, None) => return Ok(Stopped::NotRunning),
            // It lets its endpoint go a moment before the lock.
            (Found::Inaccessible, Some(_)) => {}
            // A window, or a service of another version, took the
            // directory since.
            (Found::Incompatible { .. } | Found::Embedded { .. }, Some(_)) => break,
            (
                other @ (Found::Incompatible { .. } | Found::Embedded { .. } | Found::Inaccessible),
                None,
            ) => return Ok(Stopped::Conflict(other)),
        }
        if Instant::now() >= deadline {
            return Ok(Stopped::TimedOut);
        }
        // Asked of the lock, not of the service, and not for long: another
        // owner may have it by now.
        for _ in 0..20 {
            if !ownership::is_held(dir)? {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }
    Ok(Stopped::Ended(counts))
}

#[cfg(test)]
mod tests;
