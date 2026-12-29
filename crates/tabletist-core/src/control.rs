//! The background service's own endpoint: how `tabletist service status`,
//! `stop` and a desktop that starts ask the service about itself. It is
//! beside the one programs reach (`crate::endpoint`), with files, a key and
//! proofs of its own, so that nothing said to one is worth anything to the
//! other.
//!
//! What it takes is [`Ask`], and that is all there is: it cannot read,
//! approve, grant or publish anything, and whoever holds its key can do no
//! more than end a process they could end anyway. What it answers never
//! names a connection, a statement, a path or a database's words.
//!
//! One connection is one question. The caller sends a [`Hello`]; the
//! service answers with its proof, its version and the protocol it speaks,
//! so that another version is told before anything is asked; the caller
//! sends its own proof with the question ([`Asked`]), and is [`Told`].
//! Lines, each of at most [`MAX_LINE`] bytes, all within [`TIME`].

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::sync::{Semaphore, mpsc, oneshot};
use tokio_util::sync::CancellationToken;

use crate::backend::service::{Bound, Endpoint, Files, Place, bind};
use crate::endpoint::{self, Names, reach};
use crate::ownership::Owner;
pub use crate::supervision::{ReviewCode, State, Status, Why};

#[cfg(test)]
mod tests;

/// The control protocol's version. It has nothing to do with the one
/// programs speak (`tabletist_access::wire`).
pub const PROTOCOL: u32 = 1;

/// The control endpoint's files, beside those programs reach.
pub const NAMES: Names = Names {
    socket: "service.sock",
    key: "service.key",
    pipe: "service.pipe",
    prefix: r"\\.\pipe\tabletist-service-",
};

/// The longest line either side sends.
pub const MAX_LINE: usize = 4 * 1024;

/// How long one connection may take, from its first byte to its answer.
pub const TIME: Duration = Duration::from_secs(5);

/// How long the answer to [`Ask::ShowDesktop`] may take beyond that: it
/// comes once a window is up, or did not come up.
pub const SHOWING: Duration = Duration::from_secs(13);

/// Whether a service may run in `dir`: it left a file there to be reached
/// by. All that a start with no service pays.
pub fn may_run(dir: &Path) -> bool {
    let name = if cfg!(windows) {
        NAMES.pipe
    } else {
        NAMES.socket
    };
    std::fs::symlink_metadata(dir.join(name)).is_ok()
}

impl Ask {
    fn time(&self) -> Duration {
        match self {
            Self::Status {} | Self::Stop { .. } | Self::StopIfIdle { .. } => TIME,
            Self::ShowDesktop {} => TIME + SHOWING,
        }
    }
}

/// The most connections taken at once. The next wait in the system's queue.
const MAX_CONNECTIONS: usize = 8;

/// What the caller says first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    pub version: String,
    pub protocol: u32,
    pub challenge: String,
}

/// The service's proof that it holds the key, for the caller's challenge,
/// and what it is. Its shape is every protocol's: it is how two that do not
/// match find out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proven {
    pub version: String,
    pub protocol: u32,
    pub challenge: String,
    pub proof: String,
}

/// The caller's proof, and its question.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Asked {
    pub proof: String,
    pub ask: Ask,
}

/// Everything that can be asked. Each is written as a struct of no fields:
/// serde takes any field beside the name of a variant that has none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Ask {
    /// How the service is. Changes nothing.
    Status {},
    /// End the service, in order, where it is the run of this id
    /// ([`Status::instance`]): another that took its place since is not the
    /// one that was meant.
    Stop { instance: String },
    /// [`Self::Stop`], where that cuts nothing off: with anything under way
    /// it is [`Told::Busy`], and nothing is changed. A service from before
    /// this question cannot read it, and says so ([`Code::Unreadable`]);
    /// [`PROTOCOL`] is not raised for it, since no command can stop a
    /// service of another.
    StopIfIdle { instance: String },
    /// Bring a desktop up. It takes no argument: a caller chooses nothing
    /// of what is shown.
    ShowDesktop {},
}

/// What the service answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "told", rename_all = "snake_case")]
pub enum Told {
    Status(Status),
    /// It stops: what that ended.
    Stopping {
        instance: String,
        /// Sessions ended.
        sessions: u32,
        /// Proposals nobody had approved, which are gone.
        discarded: u32,
        /// Approved writes that were under way: how each ended is in the
        /// log of calls, and one cut off at its commit is unknown.
        executing: u32,
        /// Desktops that were attached, and stay open. Not said by a service
        /// from before [`Ask::StopIfIdle`].
        #[serde(default)]
        desktops: u32,
    },
    /// It was to stop only where nothing is under way, and goes on.
    Busy(Busy),
    Shown,
    Refused {
        code: Code,
    },
}

/// What a stop would have cut off or lost.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Busy {
    /// Calls and replays that run, or wait for their check.
    pub calls: u32,
    /// Proposals nobody has answered.
    pub pending: u32,
    /// Approved writes under way.
    pub executing: u32,
    /// Something was taken away from programs, and is kept nowhere but in
    /// this run.
    pub withdrawal_unsaved: bool,
}

/// Why a question was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Code {
    /// It is no question this service knows, or could not be read.
    Unreadable,
    /// It was asked of another run of the service than this one.
    OtherInstance,
    /// The caller did not prove it holds the key.
    NotProven,
    /// It cannot open a desktop on this system.
    DesktopUnavailable,
    /// It was started where there is no display.
    NoDisplay,
    /// As many desktops as it keeps are open, or are asked for.
    TooMany,
    /// The desktop it started did not come up.
    NotShown,
    /// It is ending, and answers nothing more.
    Stopping,
}

/// Who proves, in the proof itself: neither side's is the other's, and
/// neither is one of the endpoint programs reach.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    Service,
    Caller,
}

/// The proof that `side`, of `version` and `protocol`, holds `key`, for
/// `challenge`.
fn prove(key: &str, side: Side, challenge: &str, version: &str, protocol: u32) -> String {
    use hmac::{KeyInit, Mac};
    let mut mac = hmac::Hmac::<sha2::Sha256>::new_from_slice(key.as_bytes())
        .expect("HMAC takes a key of any length");
    let name: &[u8] = match side {
        Side::Service => b"tabletist control service\n",
        Side::Caller => b"tabletist control caller\n",
    };
    mac.update(name);
    // Each part ended, so that no two sets of them read the same.
    for part in [challenge, version, &protocol.to_string()] {
        mac.update(part.as_bytes());
        mac.update(b"\n");
    }
    mac.finalize()
        .into_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// A line of `from`, read as `T`: `None` for anything else.
async fn line<T: DeserializeOwned>(from: &mut (impl AsyncRead + Unpin)) -> Option<T> {
    let line = endpoint::read_line(from, MAX_LINE).await.ok()??;
    serde_json::from_slice(&line).ok()
}

/// Why the service was not told, or did not tell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Untold {
    /// Nothing answers.
    NotRunning,
    /// A service of another version answers: one that proved its key, and
    /// speaks another protocol.
    Incompatible { version: String, protocol: u32 },
    /// Something answered, and did not prove the key or make sense.
    NotProven,
    /// It proved its key, and broke off after.
    NoAnswer,
}

/// Asks the service in `dir`, once. Makes and removes nothing.
pub async fn ask(dir: &Path, ask: Ask) -> Result<Told, Untold> {
    ask_as(dir, ask, PROTOCOL).await
}

/// [`ask`], speaking `protocol`.
async fn ask_as(dir: &Path, ask: Ask, protocol: u32) -> Result<Told, Untold> {
    let time = ask.time();
    tokio::time::timeout(time, asking(dir, ask, protocol))
        .await
        .unwrap_or(Err(Untold::NoAnswer))
}

async fn asking(dir: &Path, ask: Ask, protocol: u32) -> Result<Told, Untold> {
    // One whose places are all taken is there: waited for within the time.
    let mut stream = reach::connect_in_turn(dir, &NAMES)
        .await
        .map_err(|_| Untold::NotRunning)?;
    let version = env!("CARGO_PKG_VERSION");
    let hello = Hello {
        version: version.to_owned(),
        protocol,
        challenge: endpoint::new_nonce(),
    };
    stream
        .write_all(&endpoint::line_of(&hello))
        .await
        .map_err(|_| Untold::NotRunning)?;
    let proven: Proven = line(&mut stream).await.ok_or(Untold::NotProven)?;
    // Read now: the key of the start that answers.
    let key = std::fs::read_to_string(dir.join(NAMES.key)).map_err(|_| Untold::NotRunning)?;
    let key = key.trim();
    let theirs = prove(
        key,
        Side::Service,
        &hello.challenge,
        &proven.version,
        proven.protocol,
    );
    if !endpoint::same_key(&proven.proof, &theirs) {
        return Err(Untold::NotProven);
    }
    if proven.protocol != protocol {
        return Err(Untold::Incompatible {
            version: proven.version,
            protocol: proven.protocol,
        });
    }
    let asked = Asked {
        proof: prove(key, Side::Caller, &proven.challenge, version, protocol),
        ask,
    };
    stream
        .write_all(&endpoint::line_of(&asked))
        .await
        .map_err(|_| Untold::NoAnswer)?;
    line(&mut stream).await.ok_or(Untold::NoAnswer)
}

/// A question that was let through, and where its answer goes.
#[derive(Debug)]
pub(crate) struct Question {
    pub ask: Ask,
    pub answer: oneshot::Sender<Told>,
}

/// The control endpoint while it listens. Dropped, its files go.
pub(crate) struct Listening {
    stop: CancellationToken,
    places: Arc<Semaphore>,
    _files: Files,
}

impl Listening {
    /// Takes nobody more, and waits a moment for the answers on their way
    /// to be sent: the one to whoever asked for the stop among them.
    pub async fn finish(self) {
        self.stop.cancel();
        let all = u32::try_from(MAX_CONNECTIONS).unwrap_or(u32::MAX);
        let sent = self.places.acquire_many(all);
        let _ = tokio::time::timeout(Duration::from_secs(1), sent).await;
    }
}

impl Drop for Listening {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

/// Listens in `owner`'s directory: each question that comes with the key is
/// sent to `questions`.
pub(crate) fn listen(
    owner: Arc<Owner>,
    questions: mpsc::Sender<Question>,
) -> Result<Listening, String> {
    let Bound {
        files,
        key,
        endpoint,
    } = bind(owner, &NAMES)?;
    let stop = CancellationToken::new();
    let places = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    let taken = Arc::clone(&places);
    tokio::spawn(accept(endpoint, key.into(), questions, taken, stop.clone()));
    Ok(Listening {
        stop,
        places,
        _files: files,
    })
}

async fn accept(
    mut endpoint: Place,
    key: Arc<str>,
    questions: mpsc::Sender<Question>,
    places: Arc<Semaphore>,
    stop: CancellationToken,
) {
    loop {
        // A place before the connection is taken.
        let next = async {
            let place = Arc::clone(&places).acquire_owned().await.ok()?;
            Some((place, endpoint.next().await))
        };
        let (place, stream) = tokio::select! {
            biased;
            () = stop.cancelled() => return,
            next = next => match next {
                Some((place, Ok(stream))) => (place, stream),
                Some((_, Err(error))) => {
                    log::warn!("the service could not take a control connection: {error}");
                    // Out of descriptors, most likely: not again at once.
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    continue;
                }
                None => return,
            },
        };
        let (key, questions) = (Arc::clone(&key), questions.clone());
        tokio::spawn(async move {
            let _place = place;
            serve(stream, &key, &questions, PROTOCOL).await;
        });
    }
}

/// Answers one connection, as a service of `protocol`.
async fn serve<S: AsyncRead + AsyncWrite + Unpin>(
    mut stream: S,
    key: &str,
    questions: &mpsc::Sender<Question>,
    protocol: u32,
) {
    // Who is slow to ask is let go; what was asked has its own time.
    let heard = tokio::time::timeout(TIME, heard(&mut stream, key, protocol)).await;
    let told = match heard {
        Err(_) | Ok(None) => return,
        Ok(Some(Err(refused))) => refused,
        Ok(Some(Ok(ask))) => {
            let time = ask.time();
            match tokio::time::timeout(time, told(ask, questions)).await {
                Ok(told) => told,
                Err(_) => return,
            }
        }
    };
    let said = async {
        let _ = stream.write_all(&endpoint::line_of(&told)).await;
        let _ = stream.shutdown().await;
    };
    let _ = tokio::time::timeout(TIME, said).await;
}

/// Greets the caller and reads its question: `None` where it went away.
async fn heard<S: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut S,
    key: &str,
    protocol: u32,
) -> Option<Result<Ask, Told>> {
    // Its version decides nothing: the one that differs says so itself.
    let hello = line::<Hello>(stream).await?;
    let version = env!("CARGO_PKG_VERSION");
    let proven = Proven {
        version: version.to_owned(),
        protocol,
        challenge: endpoint::new_nonce(),
        proof: prove(key, Side::Service, &hello.challenge, version, protocol),
    };
    stream.write_all(&endpoint::line_of(&proven)).await.ok()?;
    match endpoint::read_line(stream, MAX_LINE).await {
        // It read the version, and went away: nothing was asked.
        Ok(None) => None,
        Ok(Some(line)) => Some(asked(&line, &hello, &proven, key)),
        Err(_) => Some(Err(refused(Code::Unreadable))),
    }
}

fn refused(code: Code) -> Told {
    Told::Refused { code }
}

/// The question in `line`, where it comes with the proof.
fn asked(line: &[u8], hello: &Hello, proven: &Proven, key: &str) -> Result<Ask, Told> {
    // The proof first: what holds no key is told nothing of the question.
    #[derive(Deserialize)]
    struct Proof {
        proof: String,
    }
    let ours = prove(
        key,
        Side::Caller,
        &proven.challenge,
        &hello.version,
        hello.protocol,
    );
    let proved = serde_json::from_slice::<Proof>(line)
        .is_ok_and(|given| endpoint::same_key(&given.proof, &ours));
    if !proved {
        return Err(refused(Code::NotProven));
    }
    match serde_json::from_slice::<Asked>(line) {
        Ok(asked) => Ok(asked.ask),
        Err(_) => Err(refused(Code::Unreadable)),
    }
}

async fn told(ask: Ask, questions: &mpsc::Sender<Question>) -> Told {
    let (answer, told) = oneshot::channel();
    if questions.send(Question { ask, answer }).await.is_err() {
        return refused(Code::Stopping);
    }
    told.await.unwrap_or(refused(Code::Stopping))
}
