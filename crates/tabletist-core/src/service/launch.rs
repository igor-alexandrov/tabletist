//! Starting and stopping the background service from a command.
//!
//! A start runs `tabletist serve --detached` with a pipe, its standard
//! output, and nothing for the other two; on Windows it is given no handle
//! at all, and the pipe has a name (`launch/windows.rs`). The child leaves
//! the terminal's session itself, and writes one line once it serves, or
//! why it does not ([`Said`]). The line alone is not believed: the service is then asked,
//! through its key, whether it is the same run.
//!
//! The only process ever ended here is the child, through the handle this
//! program holds, and only where it did not get ready in time. An owner
//! found is asked to stop or left alone.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::time::Instant;

use super::{Found, find};
use crate::control::{self, Ask, State, Status, Told};
use crate::ownership;

#[cfg(not(windows))]
#[path = "launch/unix.rs"]
mod system;
#[cfg(windows)]
#[path = "launch/windows.rs"]
mod system;

use system::Child;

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
    let (program, dir) = (program()?, std::path::absolute(dir)?);
    // Not where the command was typed: that folder may be on a disk the
    // person wants to eject.
    let home = std::env::home_dir().filter(|home| home.is_dir());
    system::spawn(&program, &dir, home.as_deref())
}

/// The start a detached service was launched by, which waits for its line.
pub(super) struct Starter {
    /// The pipe it reads, by the token it made up for it.
    #[cfg(windows)]
    pub token: Option<String>,
}

impl Starter {
    /// Says `said`, once. Whoever launched it may be gone, which is no
    /// failure of the service's.
    pub(super) fn tell(&self, said: &Said) {
        let line = serde_json::to_string(said).unwrap_or_default();
        #[cfg(windows)]
        if let Some(token) = &self.token {
            system::tell(token, &line);
        }
        #[cfg(not(windows))]
        super::commands::put(&line);
    }
}

/// `words` as the one line a Windows program takes its arguments from, by
/// the rules its runtime reads it with: a word in double quotes, a quote in
/// it after a backslash, and the backslashes before either doubled.
#[cfg(any(windows, test))]
fn command_line(words: &[&str]) -> String {
    let mut line = String::new();
    for word in words {
        if !line.is_empty() {
            line.push(' ');
        }
        line.push('"');
        let mut slashes = 0;
        for c in word.chars() {
            match c {
                '\\' => slashes += 1,
                '"' => {
                    line.extend(std::iter::repeat_n('\\', slashes + 1));
                    slashes = 0;
                }
                _ => slashes = 0,
            }
            line.push(c);
        }
        line.extend(std::iter::repeat_n('\\', slashes));
        line.push('"');
    }
    line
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
                let said = tokio::time::timeout_at(deadline, child.said()).await;
                if let Ok(Some(Said::NotReady { .. })) = &said {
                    // On its way out: nothing of it is left once this says so.
                    if !child.gone(Duration::from_secs(3)).await {
                        child.end().await;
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
                        child.end().await;
                        return Ok(Started::NotReady {
                            code: "not_proven".into(),
                            message: "The service said it was ready, and could not be asked."
                                .into(),
                        });
                    }
                    Ok(None) => {
                        child.end().await;
                        return Ok(Started::NotReady {
                            code: "internal".into(),
                            message: "The service ended before it was ready.".into(),
                        });
                    }
                    Err(_) => {
                        child.end().await;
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
