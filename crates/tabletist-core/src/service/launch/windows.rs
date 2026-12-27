//! The service's process on Windows, which inherits nothing.
//!
//! `std` and tokio start every process with the handles this one may hand
//! on, and offer no way not to. A service started so keeps whatever the
//! command itself was given: the pipe a script reads `tabletist service
//! start` through is then open for as long as the service runs, and the
//! script waits for its end. So the service is made here with inheritance
//! off, which leaves it no standard output either: its one line comes over
//! a pipe with a random name, made for that one start.
//!
//! The line is believed no more than on the other systems: whoever finds
//! the pipe first can make a start fail, and nothing else. The service
//! itself is asked through its key.

use std::io::Write;
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;
use std::time::Duration;

use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};
use tokio::time::Instant;
use winsafe::co::{CREATE, WAIT};
use winsafe::guard::CloseHandlePiGuard;

use super::{MAX_LINE, Said, command_line};

/// How often the process is asked whether it ended.
const TICK: Duration = Duration::from_millis(25);

/// The pipe of the start that made up `token`. One it cannot have made is
/// none: the name comes as an argument, and nothing else is written to.
fn pipe(token: &str) -> Option<String> {
    let made = token.len() == 64 && token.bytes().all(|byte| byte.is_ascii_hexdigit());
    made.then(|| format!(r"\\.\pipe\tabletist-start-{token}"))
}

/// Writes the service's one line to the start that gave it `token`. A start
/// that is gone is no failure of the service's.
pub(super) fn tell(token: &str, line: &str) {
    /// The start learns who writes, and cannot act as them.
    const SECURITY_IDENTIFICATION: u32 = 0x0001_0000;
    let Some(pipe) = pipe(token) else { return };
    let opened = std::fs::OpenOptions::new()
        .write(true)
        .security_qos_flags(SECURITY_IDENTIFICATION)
        .open(pipe);
    if let Ok(mut pipe) = opened {
        let _ = pipe.write_all(format!("{line}\n").as_bytes());
    }
}

/// The service's process, by the handle this program holds.
pub(super) struct Child {
    process: CloseHandlePiGuard,
    line: NamedPipeServer,
}

/// Starts `program`, the service of `dir`, in `home`.
pub(super) fn spawn(program: &Path, dir: &Path, home: Option<&Path>) -> std::io::Result<Child> {
    let token = crate::endpoint::new_key();
    let name = pipe(&token).ok_or(std::io::ErrorKind::InvalidInput)?;
    let line = ServerOptions::new()
        .first_pipe_instance(true)
        .max_instances(1)
        .create(name)?;
    // The call takes text: a path that is not Unicode is refused.
    let text = |path: &Path| match path.to_str() {
        Some(path) => Ok(path.to_owned()),
        None => Err(std::io::Error::from(std::io::ErrorKind::InvalidInput)),
    };
    let (program, dir) = (text(program)?, text(dir)?);
    let home = home.map(text).transpose()?;
    let words = [
        program.as_str(),
        "serve",
        "--detached",
        "--line",
        &token,
        "--endpoint",
        &dir,
    ];
    let start = |flags: CREATE| {
        winsafe::CreateProcess(
            Some(&program),
            Some(&command_line(&words)),
            None,
            None,
            // Nothing of this process's.
            false,
            flags,
            // This process's own variables. Only so: a list would be freed
            // before the call reads it (`winsafe` 0.0.29).
            &[],
            home.as_deref(),
            &mut winsafe::STARTUPINFO::default(),
        )
    };
    // No console, a group of its own, and out of the terminal's job where
    // that lets it: else it goes when the job does.
    let alone = CREATE::DETACHED_PROCESS | CREATE::NEW_PROCESS_GROUP;
    let process = start(alone | CREATE::BREAKAWAY_FROM_JOB)
        .or_else(|_| start(alone))
        .map_err(|error| std::io::Error::from_raw_os_error(error.raw().cast_signed()))?;
    Ok(Child { process, line })
}

impl Child {
    /// Its line; `None` where it ended, or wrote something else.
    pub(super) async fn said(&mut self) -> Option<Said> {
        while tokio::time::timeout(TICK, self.line.connect())
            .await
            .is_err()
        {
            // Its last act may have been its line.
            if self.ended()
                && tokio::time::timeout(TICK, self.line.connect())
                    .await
                    .is_err()
            {
                return None;
            }
        }
        let line = crate::endpoint::read_line(&mut self.line, MAX_LINE).await;
        serde_json::from_slice(&line.ok()??).ok()
    }

    fn ended(&self) -> bool {
        matches!(
            self.process.hProcess.WaitForSingleObject(Some(0)),
            Ok(WAIT::OBJECT_0)
        )
    }

    /// Whether it ended by itself within `time`.
    pub(super) async fn gone(&mut self, time: Duration) -> bool {
        let deadline = Instant::now() + time;
        while !self.ended() {
            if Instant::now() >= deadline {
                return false;
            }
            tokio::time::sleep(TICK).await;
        }
        true
    }

    /// Ends it. Its id is no other's: the handle is held.
    pub(super) async fn end(&mut self) {
        let _ = self.process.hProcess.TerminateProcess(1);
        self.gone(Duration::from_secs(3)).await;
    }
}
