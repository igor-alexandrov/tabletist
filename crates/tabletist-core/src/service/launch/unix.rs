//! The service's process where a program is handed no descriptor but those
//! it is given: its line comes over its standard output.

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use super::{MAX_LINE, Said};

/// The service's process, by the handle this program holds.
pub(super) struct Child(tokio::process::Child);

/// Starts `program`, the service of `dir`, in `home`.
pub(super) fn spawn(program: &Path, dir: &Path, home: Option<&Path>) -> std::io::Result<Child> {
    let mut command = tokio::process::Command::new(program);
    command
        .args(["serve", "--detached", "--endpoint"])
        .arg(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        // Ended here only where that is said, never by a drop.
        .kill_on_drop(false);
    if let Some(home) = home {
        command.current_dir(home);
    }
    command.spawn().map(Child)
}

impl Child {
    /// Its line; `None` where it ended, or wrote something else.
    pub(super) async fn said(&mut self) -> Option<Said> {
        let mut stdout = self.0.stdout.take()?;
        let line = crate::endpoint::read_line(&mut stdout, MAX_LINE).await;
        serde_json::from_slice(&line.ok()??).ok()
    }

    /// Whether it ended by itself within `time`.
    pub(super) async fn gone(&mut self, time: Duration) -> bool {
        tokio::time::timeout(time, self.0.wait()).await.is_ok()
    }

    /// Ends it: asked first, which lets it put its files away, then made
    /// to. Its id cannot be another's: it has not been waited for.
    pub(super) async fn end(&mut self) {
        #[cfg(unix)]
        if let Some(id) = self.0.id()
            && let Some(id) = i32::try_from(id)
                .ok()
                .and_then(rustix::process::Pid::from_raw)
        {
            let _ = rustix::process::kill_process(id, rustix::process::Signal::TERM);
            if self.gone(Duration::from_secs(3)).await {
                return;
            }
        }
        let _ = self.0.kill().await;
    }
}
