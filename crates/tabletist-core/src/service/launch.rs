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

use super::readiness::Readiness;
use super::{Found, STARTING, find, find_within};
use crate::control::{self, Ask, Busy, Code, State, Status, Told, Untold};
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
    Ready {
        instance: String,
    },
    NotReady {
        code: String,
        message: String,
        /// What the service found of the approvals, where that refused it.
        readiness: Option<Readiness>,
    },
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
        readiness: Option<Readiness>,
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
    start_within(dir, TIME, false).await
}

/// `replaces`: this start is the second half of a restart. A service that is
/// there by then is somebody else's, also where it stops: its end is not
/// waited for, and none is started after it.
async fn start_within(dir: &Path, time: Duration, replaces: bool) -> std::io::Result<Started> {
    let begun = Instant::now();
    let deadline = begun + time;
    // Another had the place when a service was started here.
    let mut owned = false;
    // The directory was found free before a restart's start: whoever says
    // nothing there is not waited for, since their end would look the same.
    let grace = if replaces { Duration::ZERO } else { STARTING };
    loop {
        match find_within(dir, grace).await? {
            Found::Background(status) => match status.state {
                State::Serving | State::Paused => return Ok(Started::AlreadyRunning(status)),
                State::Stopping if replaces => return Ok(Started::AlreadyRunning(status)),
                // Its place is free in a moment.
                State::Stopping => {}
            },
            Found::Inaccessible if !replaces && begun.elapsed() < SILENT => {}
            other @ (Found::Incompatible { .. } | Found::Embedded { .. } | Found::Inaccessible) => {
                return Ok(Started::Conflict(other));
            }
            Found::Stopped if replaces && owned => {
                return Ok(Started::NotReady {
                    code: super::commands::OWNED.into(),
                    message: String::new(),
                    readiness: None,
                });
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
                    Ok(Some(Said::NotReady { code, .. })) if code == super::commands::OWNED => {
                        owned = true;
                    }
                    Ok(Some(Said::NotReady {
                        code,
                        message,
                        readiness,
                    })) => {
                        return Ok(Started::NotReady {
                            code,
                            message,
                            readiness,
                        });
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
                            readiness: None,
                        });
                    }
                    Ok(None) => {
                        child.end().await;
                        return Ok(Started::NotReady {
                            code: "internal".into(),
                            message: "The service ended before it was ready.".into(),
                            readiness: None,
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

/// What a restart ended that was no work: sessions with no call, and windows
/// that were attached, which stay open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Left {
    pub sessions: u32,
    pub desktops: u32,
}

/// What a restart came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Restarted {
    Anew {
        status: Box<Status>,
        left: Left,
    },
    // Nothing was stopped.
    NotRunning,
    Busy(Busy),
    /// It cannot tell whether it is idle: a service from before the question.
    TooOld {
        version: String,
    },
    /// The folder's owner is no service to be restarted.
    Conflict(Found),
    /// Its answer did not come, or made no sense: it may have stopped, for
    /// this or for somebody else. None was started.
    NotAnswered,
    /// Somebody else was stopping it: whether another is to follow is
    /// theirs to say, and none was started.
    EndedElsewhere,
    /// Another run is there than the one that was meant, or took its place
    /// before a new one could.
    Replaced,
    // The old one was stopped.
    /// It still has the folder. None was started.
    StillEnding,
    /// There is no service now: why, in the code and words of a start.
    NotStarted {
        code: String,
        message: String,
        readiness: Option<Readiness>,
    },
}

/// Ends the service in `dir` where nothing is under way in it, and starts
/// another as `start` does, from this process's session and program. It is
/// never told to stop in any other way. `meant` as for `stop`.
pub async fn restart(dir: &Path, meant: Option<&str>) -> std::io::Result<Restarted> {
    let (run, left) = match stop_idle(dir, meant).await? {
        Ok(stopped) => stopped,
        Err(why) => return Ok(why),
    };
    if let Some(owner) = after(&run, TIME, || find(dir)).await? {
        return Ok(owner.map_or(Restarted::StillEnding, |owner| came(owner, left)));
    }
    Ok(came(start_within(dir, TIME, true).await?, left))
}

/// Waits until `look` finds nobody where `run` was. Else whoever has the
/// place, as a start that finds them says it, from the one look that found
/// them: by the next they may be gone, and none is started after them.
/// `Some(None)`: `run` still has it after `time`.
async fn after<F: Future<Output = std::io::Result<Found>>>(
    run: &str,
    time: Duration,
    mut look: impl FnMut() -> F,
) -> std::io::Result<Option<Option<Started>>> {
    let deadline = Instant::now() + time;
    loop {
        match look().await? {
            Found::Background(status) if status.instance == run => {}
            // It lets its endpoint go a moment before the lock.
            Found::Inaccessible => {}
            // Whether it serves or stops is for who started it, or stops it.
            Found::Background(status) => return Ok(Some(Some(Started::AlreadyRunning(status)))),
            other @ (Found::Embedded { .. } | Found::Incompatible { .. }) => {
                return Ok(Some(Some(Started::Conflict(other))));
            }
            Found::Stopped => return Ok(None),
        }
        if Instant::now() >= deadline {
            return Ok(Some(None));
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// What a restart came to whose old service stopped, and `left` that, by how
/// the start after it went.
fn came(started: Started, left: Left) -> Restarted {
    match started {
        Started::Anew(status) => Restarted::Anew { status, left },
        Started::AlreadyRunning(_) => Restarted::Replaced,
        // Another had the place before the new one, and is gone again.
        Started::NotReady { code, .. } if code == super::commands::OWNED => Restarted::Replaced,
        Started::NotReady {
            code,
            message,
            readiness,
        } => Restarted::NotStarted {
            code,
            message,
            readiness,
        },
        other => match super::commands::began(other) {
            Err(why) => Restarted::NotStarted {
                code: why.code,
                message: why.message,
                readiness: None,
            },
            Ok((_, status)) => Restarted::Anew { status, left },
        },
    }
}

/// Has the service in `dir` stop where it is idle: the run that said it does,
/// and what it left. `Err`: why none is known to have stopped for this. Only
/// that run's own word counts. One that is gone, or stops, with its answer
/// lost may have been stopped by somebody who wants it stopped.
async fn stop_idle(
    dir: &Path,
    meant: Option<&str>,
) -> std::io::Result<Result<(String, Left), Restarted>> {
    let deadline = Instant::now() + TIME;
    // The one run this is about, from when it was first seen: one that comes
    // after it is not restarted again.
    let mut run = meant.map(str::to_owned);
    let mut seen = false;
    loop {
        match find(dir).await? {
            Found::Background(status) => {
                let instance = run.get_or_insert_with(|| status.instance.clone()).clone();
                if status.instance != instance {
                    return Ok(Err(Restarted::Replaced));
                }
                seen = true;
                let ask = Ask::StopIfIdle {
                    instance: instance.clone(),
                };
                let refused = match control::ask(dir, ask).await {
                    Ok(Told::Stopping {
                        instance: stops,
                        sessions,
                        desktops,
                        ..
                    }) if stops == instance => {
                        return Ok(Ok((instance, Left { sessions, desktops })));
                    }
                    Ok(Told::Busy(busy)) => Restarted::Busy(busy),
                    Ok(Told::Refused { code }) => match code {
                        Code::Unreadable => Restarted::TooOld {
                            version: status.version,
                        },
                        Code::OtherInstance => Restarted::Replaced,
                        Code::Stopping => Restarted::EndedElsewhere,
                        Code::NotProven
                        | Code::DesktopUnavailable
                        | Code::NoDisplay
                        | Code::TooMany
                        | Code::NotShown => Restarted::NotAnswered,
                    },
                    Ok(Told::Stopping { .. } | Told::Status(_) | Told::Shown)
                    | Err(Untold::NoAnswer) => Restarted::NotAnswered,
                    // Never asked: what is there is looked at again.
                    Err(Untold::NotRunning | Untold::NotProven | Untold::Incompatible { .. })
                        if Instant::now() < deadline =>
                    {
                        tokio::time::sleep(Duration::from_millis(50)).await;
                        continue;
                    }
                    Err(_) => Restarted::NotAnswered,
                };
                return Ok(Err(refused));
            }
            Found::Stopped if seen => return Ok(Err(Restarted::EndedElsewhere)),
            Found::Stopped => return Ok(Err(Restarted::NotRunning)),
            // On its way out, or slow to answer: which of them shows.
            Found::Inaccessible if seen => {
                if Instant::now() >= deadline {
                    return Ok(Err(Restarted::NotAnswered));
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            other => return Ok(Err(Restarted::Conflict(other))),
        }
    }
}

#[cfg(test)]
mod tests;
