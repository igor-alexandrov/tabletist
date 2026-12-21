//! Reaching the running app's endpoint (`super`): connecting to its socket
//! or pipe, proving the key both ways and reading its answer. The command
//! line and `tabletist mcp`'s relay both start here, and neither needs
//! the other: the relay can go without the command line losing anything.

use std::path::Path;
use std::time::Duration;

use super::{NOT_RUNNING, Side};
use crate::endpoint;

/// The app's socket.
#[cfg(unix)]
pub type Stream = tokio::net::UnixStream;

/// The app's pipe.
#[cfg(windows)]
pub type Stream = tokio::net::windows::named_pipe::NamedPipeClient;

/// Connects to the app's socket in `dir`.
#[cfg(unix)]
async fn connect(dir: &Path) -> std::io::Result<Stream> {
    tokio::net::UnixStream::connect(dir.join(endpoint::SOCKET)).await
}

/// Connects to the app's pipe, by the name its server wrote in `dir`. A
/// name that is not one the app makes is not tried: the key would go to
/// whatever it names.
#[cfg(windows)]
async fn connect(dir: &Path) -> std::io::Result<Stream> {
    let name = std::fs::read_to_string(dir.join(endpoint::PIPE))?;
    let name = name.trim();
    if !endpoint::is_pipe(name) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "not a pipe of Tabletist's",
        ));
    }
    // Busy while the server makes its next instance: tried again.
    tokio::net::windows::named_pipe::ClientOptions::new().open(name)
}

/// Why the app could not be reached, or would not take the connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unreached {
    /// Nothing listens: the app is not running, or agents are off in it.
    NotRunning,
    /// The pipe is there and stays busy (Windows).
    Busy,
    /// What answered did not prove it holds the key, and was told nothing.
    NotProven,
    /// The app said nothing the relay could read.
    NoAnswer,
    /// The app's own words for why not.
    Refused(String),
}

impl Unreached {
    /// What the relay tells the agent.
    pub fn said(self) -> String {
        match self {
            Self::NotRunning => NOT_RUNNING.to_owned(),
            Self::Busy => endpoint::BUSY.to_owned(),
            Self::NotProven => endpoint::NOT_PROVEN.to_owned(),
            Self::NoAnswer => NO_ANSWER.to_owned(),
            Self::Refused(said) => said,
        }
    }
}

/// Connects to the endpoint in `dir`, trying for `reach_time` while the
/// app may be starting, proves the key both ways, says which protocol
/// follows (`client`, which MCP leaves out), and reads the app's last
/// answer to it: what to do with it is the caller's.
#[cfg(any(unix, windows))]
pub async fn greet(
    dir: &Path,
    client: Option<endpoint::Client>,
    reach_time: Duration,
) -> Result<(Stream, endpoint::Answer), Unreached> {
    use tokio::io::AsyncWriteExt;
    let deadline = tokio::time::Instant::now() + reach_time;
    let mut stream = loop {
        match connect(dir).await {
            Ok(stream) => break stream,
            Err(_) if tokio::time::Instant::now() < deadline => {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            Err(error) if busy(&error) => return Err(Unreached::Busy),
            Err(_) => return Err(Unreached::NotRunning),
        }
    };
    let challenge = endpoint::new_nonce();
    let hello = endpoint::Hello {
        version: env!("CARGO_PKG_VERSION").to_owned(),
        challenge: challenge.clone(),
    };
    stream
        .write_all(&endpoint::line_of(&hello))
        .await
        .map_err(|_| Unreached::NotRunning)?;
    let (proof, theirs) = match answer(&mut stream).await {
        Some(endpoint::Answer::Prove { proof, challenge }) => (proof, challenge),
        // Not proven yet: only the app's own words for it reach the agent.
        Some(endpoint::Answer::Refused(said)) => {
            let said = endpoint::refused_before_proof(said);
            return Err(match said.as_str() {
                NOT_RUNNING => Unreached::NotRunning,
                endpoint::NOT_PROVEN => Unreached::NotProven,
                _ => Unreached::Refused(said),
            });
        }
        Some(endpoint::Answer::Ok | endpoint::Answer::Cli { .. }) | None => {
            return Err(Unreached::NoAnswer);
        }
    };
    // Read now, the key of the start that answers. What cannot prove it
    // holds it is told nothing: not the relay's proof, nor the agent's
    // first request.
    let key =
        std::fs::read_to_string(dir.join(endpoint::KEY)).map_err(|_| Unreached::NotRunning)?;
    let key = key.trim();
    if !endpoint::same_key(&proof, &endpoint::prove(key, Side::App, &challenge)) {
        return Err(Unreached::NotProven);
    }
    let reply = endpoint::Reply {
        proof: endpoint::prove(key, Side::Relay, &theirs),
        cwd: std::env::current_dir()
            .ok()
            .map(|cwd| cwd.to_string_lossy().into_owned()),
        client,
    };
    stream
        .write_all(&endpoint::line_of(&reply))
        .await
        .map_err(|_| Unreached::NotRunning)?;
    match answer(&mut stream).await {
        Some(endpoint::Answer::Refused(said)) => Err(Unreached::Refused(said)),
        Some(endpoint::Answer::Prove { .. }) | None => Err(Unreached::NoAnswer),
        Some(last @ (endpoint::Answer::Ok | endpoint::Answer::Cli { .. })) => Ok((stream, last)),
    }
}

/// Whether `error` is a pipe that is there and has no instance free: the
/// app runs, and greets as many as it does at once (`ERROR_PIPE_BUSY`).
#[cfg(any(unix, windows))]
fn busy(error: &std::io::Error) -> bool {
    const ERROR_PIPE_BUSY: i32 = 231;
    cfg!(windows) && error.raw_os_error() == Some(ERROR_PIPE_BUSY)
}

/// What the relay says when the app says nothing it can read.
#[cfg(any(unix, windows))]
pub(crate) const NO_ANSWER: &str = "Tabletist did not answer the relay.";

/// The app's next line, within its time.
#[cfg(any(unix, windows))]
async fn answer(stream: &mut Stream) -> Option<endpoint::Answer> {
    let read = tokio::time::timeout(
        endpoint::LINE_TIME,
        endpoint::read_line(stream, endpoint::MAX_LINE),
    )
    .await;
    match read {
        Ok(Ok(Some(line))) => serde_json::from_slice(&line).ok(),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(any(unix, windows))]
    #[test]
    fn a_pipe_that_stays_busy_is_said_to_be_busy_not_gone() {
        let busy_pipe = std::io::Error::from_raw_os_error(231);
        assert_eq!(busy(&busy_pipe), cfg!(windows));
        let gone = std::io::Error::from(std::io::ErrorKind::NotFound);
        assert!(!busy(&gone));
    }
}
