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

/// Connects to the socket `names` says, in `dir`.
#[cfg(unix)]
pub(crate) async fn connect(dir: &Path, names: &endpoint::Names) -> std::io::Result<Stream> {
    tokio::net::UnixStream::connect(dir.join(names.socket)).await
}

/// Connects to the pipe `names` says, by the name its server wrote in
/// `dir`. A name that is not one the app makes is not tried: the key would
/// go to whatever it names.
#[cfg(windows)]
pub(crate) async fn connect(dir: &Path, names: &endpoint::Names) -> std::io::Result<Stream> {
    let name = std::fs::read_to_string(dir.join(names.pipe))?;
    let name = name.trim();
    if !names.is_pipe(name) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "not a pipe of Tabletist's",
        ));
    }
    // Busy while the server makes its next instance, or has no place for
    // another: `connect_in_turn`, and `greet`, try again.
    tokio::net::windows::named_pipe::ClientOptions::new().open(name)
}

/// [`connect`], again for as long as the endpoint is busy: what is busy is
/// there. The caller sets how long that may be.
#[cfg(any(unix, windows))]
pub(crate) async fn connect_in_turn(
    dir: &Path,
    names: &endpoint::Names,
) -> std::io::Result<Stream> {
    in_turn(|| connect(dir, names), busy).await
}

#[cfg(any(unix, windows))]
async fn in_turn<T, Opening: Future<Output = std::io::Result<T>>>(
    mut open: impl FnMut() -> Opening,
    busy: impl Fn(&std::io::Error) -> bool,
) -> std::io::Result<T> {
    loop {
        match open().await {
            Err(error) if busy(&error) => tokio::time::sleep(Duration::from_millis(20)).await,
            opened => return opened,
        }
    }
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

/// Why a greeting came to nothing, and whether the app had proved it holds
/// the key before it did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotGreeted {
    pub why: Unreached,
    /// The app proved its key: it was reached, and it broke off after.
    pub proven: bool,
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
    // An MCP agent, and the relay that serves it, are Read-only sessions.
    greet_telling(dir, client, None, reach_time)
        .await
        .map_err(|not| not.why)
}

/// [`greet`], and whether the app proved its key before a failure.
/// `revision` is the command line's (`wire::REVISION`) where it says one:
/// a session of revision 3 or more is told of published queries.
#[cfg(any(unix, windows))]
pub async fn greet_telling(
    dir: &Path,
    client: Option<endpoint::Client>,
    revision: Option<u32>,
    reach_time: Duration,
) -> Result<(Stream, endpoint::Answer), NotGreeted> {
    use tokio::io::AsyncWriteExt;
    let before = |why| NotGreeted { why, proven: false };
    let after = |why| NotGreeted { why, proven: true };
    let deadline = tokio::time::Instant::now() + reach_time;
    let mut stream = loop {
        match connect(dir, &endpoint::DATA).await {
            Ok(stream) => break stream,
            Err(_) if tokio::time::Instant::now() < deadline => {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            Err(error) if busy(&error) => return Err(before(Unreached::Busy)),
            Err(_) => return Err(before(Unreached::NotRunning)),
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
        .map_err(|_| before(Unreached::NotRunning))?;
    let (proof, theirs) = match answer(&mut stream).await {
        Some(endpoint::Answer::Prove { proof, challenge }) => (proof, challenge),
        // Not proven yet: only the app's own words for it reach the agent.
        Some(endpoint::Answer::Refused(said)) => {
            let said = endpoint::refused_before_proof(said);
            return Err(before(match said.as_str() {
                NOT_RUNNING => Unreached::NotRunning,
                endpoint::NOT_PROVEN => Unreached::NotProven,
                _ => Unreached::Refused(said),
            }));
        }
        Some(endpoint::Answer::Ok | endpoint::Answer::Cli { .. }) | None => {
            return Err(before(Unreached::NoAnswer));
        }
    };
    // Read now, the key of the start that answers. What cannot prove it
    // holds it is told nothing: not the relay's proof, nor the agent's
    // first request.
    let key = std::fs::read_to_string(dir.join(endpoint::KEY))
        .map_err(|_| before(Unreached::NotRunning))?;
    let key = key.trim();
    if !endpoint::same_key(&proof, &endpoint::prove(key, Side::App, &challenge)) {
        return Err(before(Unreached::NotProven));
    }
    let reply = endpoint::Reply {
        proof: endpoint::prove(key, Side::Relay, &theirs),
        cwd: std::env::current_dir()
            .ok()
            .map(|cwd| cwd.to_string_lossy().into_owned()),
        client,
        revision,
    };
    stream
        .write_all(&endpoint::line_of(&reply))
        .await
        .map_err(|_| after(Unreached::NotRunning))?;
    match answer(&mut stream).await {
        Some(endpoint::Answer::Refused(said)) => Err(after(Unreached::Refused(said))),
        Some(endpoint::Answer::Prove { .. }) | None => Err(after(Unreached::NoAnswer)),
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

/// What tests elsewhere play the app with.
#[cfg(test)]
pub(crate) mod testing {
    use super::*;

    /// An app at the endpoint in `dir` that hangs up, for tests: once it has
    /// proved the key and read the reply (`proves`), or right after the hello.
    #[cfg(any(unix, windows))]
    pub(crate) async fn app_that_hangs_up(dir: &Path, proves: bool) -> tokio::task::JoinHandle<()> {
        use tokio::io::AsyncWriteExt;
        std::fs::create_dir_all(dir).unwrap();
        let key = endpoint::new_key();
        std::fs::write(dir.join(endpoint::KEY), &key).unwrap();
        #[cfg(unix)]
        let listener = tokio::net::UnixListener::bind(dir.join(endpoint::SOCKET)).unwrap();
        #[cfg(windows)]
        let pipe = {
            let name = endpoint::new_pipe();
            std::fs::write(dir.join(endpoint::PIPE), &name).unwrap();
            tokio::net::windows::named_pipe::ServerOptions::new()
                .create(&name)
                .unwrap()
        };
        tokio::spawn(async move {
            #[cfg(unix)]
            let (mut stream, _) = listener.accept().await.unwrap();
            #[cfg(windows)]
            let mut stream = {
                pipe.connect().await.unwrap();
                pipe
            };
            let hello = endpoint::read_line(&mut stream, endpoint::MAX_LINE)
                .await
                .unwrap()
                .unwrap();
            if !proves {
                return;
            }
            let hello: endpoint::Hello = serde_json::from_slice(&hello).unwrap();
            let prove = endpoint::Answer::Prove {
                proof: endpoint::prove(&key, Side::App, &hello.challenge),
                challenge: endpoint::new_nonce(),
            };
            stream.write_all(&endpoint::line_of(&prove)).await.unwrap();
            // The reply, with the command line's proof: then nothing.
            let _ = endpoint::read_line(&mut stream, endpoint::MAX_LINE).await;
        })
    }

    /// An app at the endpoint in `dir` that greets a command line as an
    /// app of `revision` does. It ends with the revision the command line
    /// said in its reply, and whether it then sent a request. It says no
    /// feature, as an app from before there were any.
    #[cfg(unix)]
    pub(crate) async fn app_of_revision(
        dir: &Path,
        revision: u32,
    ) -> tokio::task::JoinHandle<(Option<u32>, bool)> {
        let app = app_with_features(dir, revision, &[]).await;
        tokio::spawn(async move {
            let (said, sent) = app.await.unwrap();
            (said, sent.is_some())
        })
    }

    /// [`app_of_revision`], of an app that says `features`. It ends with
    /// the line the command line sent it, where it sent one.
    #[cfg(unix)]
    pub(crate) async fn app_with_features(
        dir: &Path,
        revision: u32,
        features: &[&str],
    ) -> tokio::task::JoinHandle<(Option<u32>, Option<Vec<u8>>)> {
        let features = features.iter().map(|name| (*name).to_owned()).collect();
        use tokio::io::AsyncWriteExt;
        std::fs::create_dir_all(dir).unwrap();
        let key = endpoint::new_key();
        std::fs::write(dir.join(endpoint::KEY), &key).unwrap();
        let listener = tokio::net::UnixListener::bind(dir.join(endpoint::SOCKET)).unwrap();
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let hello = endpoint::read_line(&mut stream, endpoint::MAX_LINE)
                .await
                .unwrap()
                .unwrap();
            let hello: endpoint::Hello = serde_json::from_slice(&hello).unwrap();
            let prove = endpoint::Answer::Prove {
                proof: endpoint::prove(&key, Side::App, &hello.challenge),
                challenge: endpoint::new_nonce(),
            };
            stream.write_all(&endpoint::line_of(&prove)).await.unwrap();
            let reply = endpoint::read_line(&mut stream, endpoint::MAX_LINE)
                .await
                .unwrap()
                .unwrap();
            let reply: serde_json::Value = serde_json::from_slice(&reply).unwrap();
            let said = reply["revision"].as_u64().map(|said| said as u32);
            let cli = endpoint::Answer::Cli {
                protocol: tabletist_access::wire::PROTOCOL,
                revision,
                features,
            };
            stream.write_all(&endpoint::line_of(&cli)).await.unwrap();
            let sent = tokio::time::timeout(
                Duration::from_millis(500),
                endpoint::read_line(&mut stream, endpoint::MAX_LINE),
            )
            .await;
            (said, sent.ok().and_then(Result::ok).flatten())
        })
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

    #[cfg(any(unix, windows))]
    #[tokio::test(start_paused = true)]
    async fn a_busy_endpoint_is_tried_until_it_has_a_place_and_no_other() {
        use std::io::{Error, ErrorKind};
        let taken = |error: &Error| error.kind() == ErrorKind::ResourceBusy;
        let left = std::cell::Cell::new(3);
        let open = || async {
            match left.replace(left.get() - 1) {
                0 => Ok("in"),
                _ => Err(Error::from(ErrorKind::ResourceBusy)),
            }
        };
        assert_eq!(in_turn(open, taken).await.unwrap(), "in");
        // One that is not there is not waited for.
        let tries = std::cell::Cell::new(0);
        let gone = || async {
            tries.set(tries.get() + 1);
            Err::<(), _>(Error::from(ErrorKind::NotFound))
        };
        let error = in_turn(gone, taken).await.unwrap_err();
        assert_eq!((error.kind(), tries.get()), (ErrorKind::NotFound, 1));
        // Nor is one that stays busy, for longer than the caller has.
        let full = || async { Err::<(), _>(Error::from(ErrorKind::ResourceBusy)) };
        let time = Duration::from_secs(5);
        let waited = tokio::time::timeout(time, in_turn(full, taken)).await;
        assert!(waited.is_err());
    }

    #[cfg(any(unix, windows))]
    #[tokio::test]
    async fn a_greeting_says_whether_the_app_proved_its_key_before_it_hung_up() {
        for proves in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let at = dir.path().join("run");
            let app = testing::app_that_hangs_up(&at, proves).await;
            let not = greet_telling(
                &at,
                Some(endpoint::Client::Cli),
                Some(tabletist_access::wire::REVISION),
                Duration::from_secs(2),
            )
            .await
            .err()
            .unwrap();
            assert_eq!(
                not,
                NotGreeted {
                    why: Unreached::NoAnswer,
                    proven: proves,
                }
            );
            app.await.unwrap();
        }
    }
}
