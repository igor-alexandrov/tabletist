//! The link between the background service and a desktop it started: one
//! end of an unnamed pair, which has no path, no name and no secret, and
//! which nothing but that child was ever given
//! (`docs/superpowers/specs/2026-12-25-background-service-design.md`, §4
//! and §9).
//!
//! The child finds its end as its standard input ([`inherit`]) and puts
//! the null device there before it starts a thread, so nothing that it
//! runs has the link. There is no way to connect to a link, nor to come
//! back to one: a desktop that lost its own shows so, and another is
//! opened anew.
//!
//! Frames are a length of four bytes and JSON, in order. Both sides are the
//! same build, and end the link at anything they do not know. No frame
//! grants or publishes, and none can be made to: what a desktop gives
//! programs it writes to the anchored record, as with no service.
//!
//! A proposal is answered here and nowhere else. An answer names the review
//! it is given to by two digests: the plan's, and the `seal` of the frame
//! the desktop was sent. The service takes it only for a review it sent on
//! this very link, and approves only after a check of its own.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tabletist_access::Reference;
use tabletist_access::proposals::ProposalId;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use crate::approvals::lowering::Lowering;
use crate::supervision::Status;

pub(crate) mod carried;

use carried::{
    AnswerLine, CallLine, CardLine, CheckedLine, FilterLine, PageLine, ReplayedLine, ReviewLine,
    SessionLine,
};

/// The frames' version, beside the build: neither has to do with the
/// protocols programs and commands speak.
pub(crate) const PROTOCOL: u32 = 1;

/// The build both sides must be.
pub(crate) const BUILD: &str = env!("CARGO_PKG_VERSION");

/// The one argument of a desktop the service starts. It asks for the link
/// and is none: with no link on its standard input the program ends.
pub const FLAG: &str = "--attached-to-service";

/// The largest frame a desktop takes, and the service.
pub(crate) const MAX_TO_DESKTOP: usize = 32 * 1024 * 1024;
pub(crate) const MAX_TO_SERVICE: usize = 1024 * 1024;

/// What the service says.
#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "frame", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum ToDesktop {
    /// First, before anything is asked.
    Welcome { protocol: u32, build: String },
    /// Everything as it is after change `seq`: first, and again for a
    /// desktop that fell behind.
    Snapshot {
        seq: u64,
        status: Box<Status>,
        sessions: Vec<SessionLine>,
        proposals: Vec<CardLine>,
        /// The last calls that ended, the oldest first.
        calls: Vec<Past>,
    },
    /// One change after it. `notifies`: this desktop is the one that tells
    /// the person, and keeps the history.
    Changed {
        seq: u64,
        notifies: bool,
        change: Change,
    },
    LogPage {
        asked: u64,
        page: Result<PageLine, String>,
    },
    /// The review that was asked for, with its [`seal`]; none where the
    /// proposal is not pending any more.
    Review {
        #[serde(with = "carried::id")]
        id: ProposalId,
        review: Option<Box<ReviewLine>>,
        seal: String,
    },
    /// What came of an answer.
    Answered {
        #[serde(with = "carried::id")]
        id: ProposalId,
        answer: AnswerLine,
    },
    /// Whether the call that was asked for can be replayed.
    ReplayChecked { asked: u64, checked: CheckedLine },
    /// What a replay came to, and whether the log has it.
    Replayed {
        asked: u64,
        result: ReplayedLine,
        logged: bool,
    },
}

/// SHA-256 of a review as a link carries it, in hex. The desktop makes it
/// again from what it decoded and shows, so a value that came out as
/// another cannot be approved.
pub(crate) fn seal(review: &ReviewLine) -> Option<String> {
    let bytes = serde_json::to_vec(review).ok()?;
    // With room for the rest of its frame.
    (bytes.len() <= MAX_TO_DESKTOP - 4 * 1024).then(|| crate::util::sha256(&bytes))
}

/// A call that ended before the snapshot it is in, by the change that said
/// so; `yours` where the desktop asked was the one to keep it.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Past {
    pub seq: u64,
    pub yours: bool,
    pub call: CallLine,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "change", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Change {
    Status {
        status: Box<Status>,
    },
    Sessions {
        sessions: Vec<SessionLine>,
    },
    Called {
        call: Box<CallLine>,
    },
    Proposals {
        proposals: Vec<CardLine>,
    },
    /// The settings, the connections or the record changed on disk.
    Files {},
}

/// What a desktop says.
#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "frame", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum ToService {
    /// The answer to the welcome. `sealed`: its standard input is the null
    /// device now.
    Ready {
        protocol: u32,
        build: String,
        sealed: bool,
    },
    /// Its first frame is painted.
    Shown {},
    StopSession {
        id: String,
    },
    StopService {},
    ReadLog {
        asked: u64,
        filter: FilterLine,
        before: Option<i64>,
    },
    /// The person took this away here: denied at once, whatever becomes of
    /// the files. It can say nothing that gives.
    Lower {
        lowerings: Vec<Lowering>,
    },
    /// Something was written.
    LookAgain {},
    /// The person opened a call of the log to replay it, or ran it. By its
    /// reference alone: what it is, whether it is a call this Tabletist
    /// answered and whether programs may read it now, the service finds.
    ReplayCheck {
        asked: u64,
        reference: Reference,
    },
    Replay {
        asked: u64,
        reference: Reference,
    },
    CancelReplay {
        asked: u64,
    },
    /// The person opened this proposal.
    Review {
        #[serde(with = "carried::id")]
        id: ProposalId,
    },
    /// The person approved the plan `digest` as the review `seal` shows it,
    /// or rejected it.
    Approve {
        #[serde(with = "carried::id")]
        id: ProposalId,
        digest: String,
        seal: String,
    },
    Reject {
        #[serde(with = "carried::id")]
        id: ProposalId,
        digest: String,
        seal: String,
    },
}

/// Writes one frame.
pub(crate) async fn write<T: Serialize>(
    to: &mut (impl AsyncWrite + Unpin),
    frame: &T,
    most: usize,
) -> std::io::Result<()> {
    let body = serde_json::to_vec(frame).map_err(std::io::Error::other)?;
    let length = u32::try_from(body.len())
        .ok()
        .filter(|_| body.len() <= most)
        .ok_or_else(|| std::io::Error::other("the frame is too long"))?;
    to.write_all(&length.to_be_bytes()).await?;
    to.write_all(&body).await?;
    to.flush().await
}

/// Reads one frame: `None` where the other side is gone, or said anything
/// that is no frame. The link is over either way.
pub(crate) async fn read<T: DeserializeOwned>(
    from: &mut (impl AsyncRead + Unpin),
    most: usize,
) -> Option<T> {
    let mut length = [0; 4];
    from.read_exact(&mut length).await.ok()?;
    let length = usize::try_from(u32::from_be_bytes(length)).ok()?;
    if length > most {
        return None;
    }
    // Read as it comes: a length alone takes no memory.
    let mut body = Vec::new();
    let read = from.take(length as u64).read_to_end(&mut body).await.ok()?;
    if read != length {
        return None;
    }
    serde_json::from_slice(&body).ok()
}

/// A desktop's end of its link, taken from its standard input.
pub struct Inherited {
    #[cfg(unix)]
    pub(crate) stream: std::os::unix::net::UnixStream,
    /// No link is made here, so there is never one to take.
    #[cfg(not(unix))]
    pub(crate) stream: tokio::io::DuplexStream,
}

impl std::fmt::Debug for Inherited {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Inherited").finish_non_exhaustive()
    }
}

/// Takes the link this process was started with, for a program run with
/// [`FLAG`]. To be called before any thread is started and any other
/// program run. `None` where the standard input is no such link, or what is
/// at its other end is not this build of the service: there is nothing to
/// attach to, and the program ends.
///
/// Whoever runs this program with a pair of their own gets this far. What
/// they have then is a window showing what they say, over the files of the
/// person it runs as, and no more than that: nothing said on a link gives
/// programs anything, in the window or in a service, and an approval given
/// in that window goes to them and to no service.
#[cfg(unix)]
pub fn inherit() -> Option<Inherited> {
    use std::io::{Read, Write};
    use std::os::fd::AsFd;
    let time = Some(std::time::Duration::from_secs(5));
    let stream = {
        let stdin = std::io::stdin();
        // Closed when another program is run, from its first moment.
        let copy = rustix::io::fcntl_dupfd_cloexec(stdin.as_fd(), 3).ok()?;
        std::os::unix::net::UnixStream::from(copy)
    };
    // A pair has no name at either end. Anything else, a terminal, a file
    // or a socket somebody connected, is left as it is.
    let unnamed = |address: std::io::Result<std::os::unix::net::SocketAddr>| {
        address.is_ok_and(|address| address.is_unnamed())
    };
    if !unnamed(stream.local_addr()) || !unnamed(stream.peer_addr()) {
        return None;
    }
    let null = std::fs::File::open("/dev/null").ok()?;
    rustix::stdio::dup2_stdin(&null).ok()?;
    drop(null);
    let sealed = sealed();
    stream.set_nonblocking(false).ok()?;
    stream.set_read_timeout(time).ok()?;
    stream.set_write_timeout(time).ok()?;
    let mut length = [0; 4];
    (&stream).read_exact(&mut length).ok()?;
    let length = usize::try_from(u32::from_be_bytes(length)).ok()?;
    if length > 4 * 1024 {
        return None;
    }
    let mut body = vec![0; length];
    (&stream).read_exact(&mut body).ok()?;
    let ToDesktop::Welcome { protocol, build } = serde_json::from_slice(&body).ok()? else {
        return None;
    };
    if protocol != PROTOCOL || build != BUILD || !sealed {
        return None;
    }
    let ready = serde_json::to_vec(&ToService::Ready {
        protocol: PROTOCOL,
        build: BUILD.to_owned(),
        sealed,
    })
    .ok()?;
    let length = u32::try_from(ready.len()).ok()?;
    (&stream).write_all(&length.to_be_bytes()).ok()?;
    (&stream).write_all(&ready).ok()?;
    stream.set_read_timeout(None).ok()?;
    stream.set_write_timeout(None).ok()?;
    stream.set_nonblocking(true).ok()?;
    Some(Inherited { stream })
}

/// Whether the standard input is the null device.
#[cfg(unix)]
fn sealed() -> bool {
    let stdin = std::io::stdin();
    match (rustix::fs::fstat(&stdin), rustix::fs::stat("/dev/null")) {
        (Ok(here), Ok(null)) => here.st_rdev == null.st_rdev && here.st_ino == null.st_ino,
        _ => false,
    }
}

/// No safe way is known here to take a link out of the standard handles, so
/// that what a desktop runs does not have it: none is made.
#[cfg(not(unix))]
pub fn inherit() -> Option<Inherited> {
    None
}

#[cfg(test)]
mod tests;
