//! The agents' part of a window that does not serve programs itself: one
//! the background service opened, which hears of its sessions and calls
//! over their link, or one beside a service it has no link to. The app
//! sends the commands and hears the events it always does; here is told
//! which of them the service has the answer to.
//!
//! What comes over a link is shown and no more. Nothing here gives programs
//! anything on its word. A review is shown where it reads back as the
//! service sealed it, and the person's answer names that seal; an approval
//! whose answer never came is told as not known, and is not sent again.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tabletist_access::Reference;
use tabletist_access::proposals::ProposalId;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::mpsc;

use super::super::NotApproved;
use super::super::lock;
use super::replay::{Checked, NotReplayed, Unavailable};
use super::{AgentsCommand, AgentsEvent, Answered, Tell};
use crate::approvals::lowering::Lowering;
use crate::control::{self, Ask, Code, Told, Untold};
use crate::link::carried::{CardLine, FilterLine, ReviewLine, SessionLine};
use crate::link::{self, Change, Inherited, MAX_TO_DESKTOP, MAX_TO_SERVICE, ToDesktop, ToService};
use crate::paths::AppDirs;
use crate::proposals::review::{Card, Review};
use crate::secrets::Keyring;
use crate::service::Asked;
use crate::service::readiness::{self, Readiness};
use crate::supervision::{State, Status, Supervision};

/// What the window asks about the background service.
#[derive(Debug)]
pub enum ServiceCommand {
    /// Start one, in `dir`: this window serves programs no more.
    Start { dir: PathBuf },
    /// Stop the run `instance`, which the window shows; with none, the one
    /// there is.
    Stop {
        dir: PathBuf,
        instance: Option<String>,
    },
    /// Have it open a window that is attached to it.
    Open { dir: PathBuf },
    /// This window serves programs from now on. The app starts it.
    ServeHere,
    /// Something was written that says what programs may do.
    LookAgain,
    /// The person took this away here.
    Lower(Vec<Lowering>),
    /// The window's first frame is painted.
    Shown,
    /// Look whether a service could verify what was approved, whoever serves
    /// now and with nothing changed. With `asks` the person pressed for the
    /// system to ask them for the keyring first. Answered with
    /// [`AgentsEvent::Readiness`], which carries `asked`.
    Check {
        dirs: AppDirs,
        asks: bool,
        asked: u64,
    },
}

/// Where a window finds itself as it starts.
#[derive(Debug, Default)]
pub enum Beginning {
    /// It serves programs itself, where the settings say so.
    #[default]
    Embedded,
    /// The service, in this directory, opened it.
    Attached(Inherited, PathBuf),
    /// A service runs in this directory, and did not open it.
    Beside(PathBuf),
}

/// How often a service this window has no link to is asked how it is.
const ASKED_EVERY: Duration = Duration::from_secs(3);

/// Who serves programs, as the worker knows it.
#[derive(Default)]
enum Role {
    #[default]
    Embedded,
    Attached(mpsc::UnboundedSender<ToService>),
    Beside(tokio::task::AbortHandle),
    Gone,
}

#[derive(Clone, Default)]
pub(super) struct Beside(Arc<Mutex<Role>>, Arc<Mutex<Carried>>);

/// What the link carried, for as long as it lasts.
#[derive(Default)]
struct Carried {
    /// The checks and the runs of replays that were sent and not answered,
    /// by their `asked`.
    checking: HashSet<u64>,
    replaying: HashSet<u64>,
    /// The seal of each review shown, with its plan's digest.
    shown: HashMap<ProposalId, (String, String)>,
    /// The approvals sent and not answered.
    approving: HashSet<ProposalId>,
}

impl Carried {
    fn waiting(&mut self, runs: bool) -> &mut HashSet<u64> {
        match runs {
            true => &mut self.replaying,
            false => &mut self.checking,
        }
    }
}

/// Answers what was asked of a replay where there is no link, or it ended:
/// the tab waits for one.
fn unserved(asked: u64, runs: bool) -> AgentsEvent {
    let why = Unavailable::NotServed;
    match runs {
        true => AgentsEvent::Replayed {
            asked,
            result: Err(NotReplayed::Unavailable(why)),
            // Whether it ran, and is in the log, is not known here.
            logged: true,
        },
        false => AgentsEvent::ReplayChecked {
            asked,
            checked: Checked {
                call: None,
                unavailable: Some(why),
            },
        },
    }
}

impl Beside {
    /// Whether this window serves programs itself, where they are served.
    pub fn embedded(&self) -> bool {
        matches!(*lock(&self.0), Role::Embedded)
    }

    /// Asks the service to check a call for a replay, or to run it.
    fn ask_replay(&self, asked: u64, reference: Reference, runs: bool, outbox: &impl Tell) {
        // Noted before it is sent: a link that ends in between finds it.
        lock(&self.1).waiting(runs).insert(asked);
        let sent = self.say(match runs {
            true => ToService::Replay { asked, reference },
            false => ToService::ReplayCheck { asked, reference },
        });
        if !sent && lock(&self.1).waiting(runs).remove(&asked) {
            outbox.tell(unserved(asked, runs));
        }
    }

    fn set(&self, role: Role) {
        let before = std::mem::replace(&mut *lock(&self.0), role);
        if let Role::Beside(asking) = before {
            asking.abort();
        }
    }

    /// Whether `frame` is on its way.
    fn say(&self, frame: ToService) -> bool {
        match &*lock(&self.0) {
            Role::Attached(says) => says.send(frame).is_ok(),
            Role::Embedded | Role::Beside(_) | Role::Gone => false,
        }
    }

    /// Sends the person's answer to a review that was shown here; tells at
    /// once where it cannot be.
    fn answer(&self, id: ProposalId, digest: String, approves: bool, outbox: &impl Tell) {
        let seal = lock(&self.1)
            .shown
            .get(&id)
            .filter(|(shown, _)| *shown == digest)
            .map(|(_, seal)| seal.clone());
        // Rejecting needs a review as well: the service takes no answer to
        // one it did not send.
        let Some(seal) = seal else {
            let answer = Answered::NotTaken(NotApproved::NotShown);
            outbox.tell(AgentsEvent::ProposalAnswered { id, answer });
            return;
        };
        let proposal = id.clone();
        // Noted before it is sent: a link that ends in between finds it.
        if approves {
            lock(&self.1).approving.insert(id.clone());
        }
        let sent = self.say(match approves {
            true => ToService::Approve { id, digest, seal },
            false => ToService::Reject { id, digest, seal },
        });
        if !sent && (!approves || lock(&self.1).approving.remove(&proposal)) {
            let answer = Answered::NotTaken(NotApproved::NotNow);
            outbox.tell(AgentsEvent::ProposalAnswered {
                id: proposal,
                answer,
            });
        }
    }

    /// Takes the window's place, on the runtime.
    pub fn begin(&self, beginning: Beginning, outbox: &impl Tell) {
        match beginning {
            Beginning::Embedded => {}
            Beginning::Attached(Inherited { stream }, dir) => {
                #[cfg(unix)]
                let stream = tokio::net::UnixStream::from_std(stream);
                #[cfg(not(unix))]
                let stream = std::io::Result::Ok(stream);
                match stream {
                    Ok(stream) => self.attach(stream, dir, outbox),
                    Err(_) => self.watch(dir, outbox),
                }
            }
            Beginning::Beside(dir) => self.watch(dir, outbox),
        }
    }

    /// Serves the link at `stream`, and after it says what became of the
    /// service in `dir`.
    pub(super) fn attach<S>(&self, stream: S, dir: PathBuf, outbox: &impl Tell)
    where
        S: AsyncRead + AsyncWrite + Send + Unpin + 'static,
    {
        let (says, said) = mpsc::unbounded_channel();
        self.set(Role::Attached(says));
        let (role, outbox) = (self.clone(), outbox.clone());
        tokio::spawn(async move {
            let last = attached(stream, said, &role.1, &outbox).await;
            // What was shown was the service's, and is known no more.
            let carried = std::mem::take(&mut *lock(&role.1));
            for asked in carried.checking {
                outbox.tell(unserved(asked, false));
            }
            for asked in carried.replaying {
                outbox.tell(unserved(asked, true));
            }
            for id in carried.approving {
                let answer = Answered::Unknown;
                outbox.tell(AgentsEvent::ProposalAnswered { id, answer });
            }
            outbox.tell(AgentsEvent::LinkOver);
            if last != Some(State::Stopping) && is_there(&dir).await {
                outbox.tell(AgentsEvent::ServiceSaid(ServiceSaid::LinkLost));
                role.watch(dir, &outbox);
            } else {
                role.gone(&outbox);
            }
        });
    }

    fn gone(&self, outbox: &impl Tell) {
        *lock(&self.0) = Role::Gone;
        outbox.tell(AgentsEvent::Service(Supervision::Gone));
    }

    /// Asks the service in `dir` how it is from now on, until it is gone.
    /// Asking changes nothing there.
    fn watch(&self, dir: PathBuf, outbox: &impl Tell) {
        let (role, outbox) = (self.clone(), outbox.clone());
        // Held until the role is set: it ends the role by itself.
        let mut set = lock(&self.0);
        let asking = tokio::spawn(async move {
            let mut last = None;
            let mut missed = 0;
            loop {
                match control::ask(&dir, Ask::Status {}).await {
                    Ok(Told::Status(status)) => {
                        missed = 0;
                        let now = Some(Box::new(status));
                        if last.as_ref() != Some(&now) {
                            outbox.tell(AgentsEvent::Service(Supervision::Beside(now.clone())));
                            last = Some(now);
                        }
                    }
                    Err(Untold::NotRunning) => {
                        missed += 1;
                        if missed > 1 {
                            role.gone(&outbox);
                            return;
                        }
                    }
                    Ok(_) | Err(_) => {
                        missed = 0;
                        if last != Some(None) {
                            outbox.tell(AgentsEvent::Service(Supervision::Beside(None)));
                            last = Some(None);
                        }
                    }
                }
                tokio::time::sleep(match missed {
                    0 => ASKED_EVERY,
                    _ => Duration::from_millis(300),
                })
                .await;
            }
        });
        *set = Role::Beside(asking.abort_handle());
    }

    /// Does what `command` asks where that is not the window's own server's:
    /// gives it back where it is.
    pub fn handle(&self, command: AgentsCommand, outbox: &impl Tell) -> Option<AgentsCommand> {
        if let AgentsCommand::Service(command) = command {
            self.asked(command, outbox);
            return None;
        }
        let attached = match &*lock(&self.0) {
            Role::Embedded => return Some(command),
            Role::Attached(_) => true,
            Role::Beside(_) | Role::Gone => false,
        };
        match command {
            // The service reads the files and the record for itself.
            AgentsCommand::Policy { .. }
            | AgentsCommand::LogDays(_)
            | AgentsCommand::KeepValues(_)
            | AgentsCommand::Start { .. }
            | AgentsCommand::Stop => None,
            AgentsCommand::StopSession(id) => {
                self.say(ToService::StopSession { id });
                None
            }
            AgentsCommand::ReadLog {
                filter,
                before,
                asked,
                ..
            } if attached => {
                self.say(ToService::ReadLog {
                    asked,
                    filter: FilterLine(filter),
                    before,
                });
                None
            }
            // Only a link carries a review or an answer to one.
            AgentsCommand::ReviewProposal(id) => {
                if !self.say(ToService::Review { id: id.clone() }) {
                    outbox.tell(AgentsEvent::ProposalReview { id, review: None });
                }
                None
            }
            AgentsCommand::ApproveProposal { id, digest } => {
                self.answer(id, digest, true, outbox);
                None
            }
            AgentsCommand::RejectProposal { id, digest } => {
                self.answer(id, digest, false, outbox);
                None
            }
            #[cfg(any(test, feature = "testing"))]
            command @ AgentsCommand::PinProposalExpiry(_) => Some(command),
            // The service has the server a replay runs on, and what programs
            // may read now. With no link to it, the call is shown from the
            // log, and why it cannot be run here.
            AgentsCommand::ReplayCheck {
                reference, asked, ..
            } if attached => {
                self.ask_replay(asked, reference, false, outbox);
                None
            }
            AgentsCommand::Replay {
                reference, asked, ..
            } if attached => {
                self.ask_replay(asked, reference, true, outbox);
                None
            }
            AgentsCommand::CancelReplay { asked } if attached => {
                self.say(ToService::CancelReplay { asked });
                None
            }
            // The log's file, read as ever; and what is this window's own.
            command @ (AgentsCommand::ReadLog { .. }
            | AgentsCommand::ReadInvestigations { .. }
            | AgentsCommand::ReplayCheck { .. }
            | AgentsCommand::Replay { .. }
            | AgentsCommand::CancelReplay { .. }
            | AgentsCommand::Notify { .. }
            | AgentsCommand::TestCli { .. }
            | AgentsCommand::Service(_)) => Some(command),
        }
    }

    /// Serves programs from here on.
    fn embeds(&self, outbox: &impl Tell) {
        self.set(Role::Embedded);
        outbox.tell(AgentsEvent::Service(Supervision::Embedded));
    }

    fn asked(&self, command: ServiceCommand, outbox: &impl Tell) {
        let (role, outbox) = (self.clone(), outbox.clone());
        match command {
            ServiceCommand::ServeHere => self.embeds(&outbox),
            // Said to nobody where there is no link.
            ServiceCommand::LookAgain => {
                self.say(ToService::LookAgain {});
            }
            ServiceCommand::Lower(lowerings) => {
                self.say(ToService::Lower { lowerings });
            }
            ServiceCommand::Shown => {
                self.say(ToService::Shown {});
            }
            // The agents' own, who have the keyring ([`check`]).
            ServiceCommand::Check { .. } => {}
            ServiceCommand::Start { dir } => {
                let embedded = matches!(*lock(&self.0), Role::Embedded);
                self.set(Role::Gone);
                tokio::spawn(async move {
                    match crate::service::start(&dir).await {
                        Asked::Done => role.watch(dir, &outbox),
                        Asked::Not(why, readiness) => {
                            if let Some(readiness) = readiness {
                                outbox.tell(AgentsEvent::ServiceSaid(ServiceSaid::Unready(
                                    readiness,
                                )));
                            }
                            outbox.tell(AgentsEvent::ServiceSaid(ServiceSaid::NotStarted(why)));
                            // As it was: a window that served goes on.
                            match embedded {
                                true => role.embeds(&outbox),
                                false => role.gone(&outbox),
                            }
                        }
                    }
                });
            }
            ServiceCommand::Stop { dir, instance } => {
                if matches!(*lock(&self.0), Role::Attached(_)) {
                    self.say(ToService::StopService {});
                    return;
                }
                tokio::spawn(async move {
                    match crate::service::stop(&dir, instance.as_deref()).await {
                        Asked::Done => {
                            role.set(Role::Gone);
                            outbox.tell(AgentsEvent::Service(Supervision::Gone));
                        }
                        Asked::Not(why, _) => {
                            outbox.tell(AgentsEvent::ServiceSaid(ServiceSaid::NotStopped(why)));
                        }
                    }
                });
            }
            ServiceCommand::Open { dir } => {
                tokio::spawn(async move {
                    let code = match control::ask(&dir, Ask::ShowDesktop {}).await {
                        Ok(Told::Shown) => {
                            outbox.tell(AgentsEvent::ServiceSaid(ServiceSaid::Opened));
                            return;
                        }
                        Ok(Told::Refused { code }) => Some(code),
                        Ok(Told::Status(_) | Told::Stopping { .. } | Told::Busy(_)) | Err(_) => {
                            None
                        }
                    };
                    outbox.tell(AgentsEvent::ServiceSaid(ServiceSaid::NotOpened(
                        match code {
                            Some(Code::NoDisplay) => NoWindow::NoDisplay,
                            Some(Code::TooMany) => NoWindow::TooMany,
                            Some(
                                Code::DesktopUnavailable
                                | Code::NotShown
                                | Code::Unreadable
                                | Code::OtherInstance
                                | Code::NotProven
                                | Code::Stopping,
                            )
                            | None => NoWindow::Failed,
                        },
                    )));
                });
            }
        }
    }
}

/// Makes the check of a [`ServiceCommand::Check`], and tells what it found.
/// Neither who serves nor this window's server hears of it.
pub(super) fn check(
    (dirs, keyring): (AppDirs, Keyring),
    asks: bool,
    asked: u64,
    outbox: &impl Tell,
) {
    let outbox = outbox.clone();
    tokio::spawn(async move {
        let (given, checked) = match asks {
            true => {
                let found = readiness::authorize(&dirs, &keyring).await;
                (Some(found.given), found.checked)
            }
            false => (None, readiness::check(&dirs, &keyring).await),
        };
        outbox.tell(AgentsEvent::Readiness {
            asked,
            given,
            checked,
        });
    });
}

/// Something the person is told about the service, once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServiceSaid {
    /// What the service that did not start found of the approvals: said just
    /// before [`Self::NotStarted`], where that is why.
    Unready(Readiness),
    /// Why it did not start, in the service's words.
    NotStarted(String),
    NotStopped(String),
    /// The window that was asked for is up.
    Opened,
    NotOpened(NoWindow),
    /// It is there, and this window's link to it is not.
    LinkLost,
    /// The settings, the connections or the record changed on disk.
    FilesChanged,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoWindow {
    /// The service was started where there is no display.
    NoDisplay,
    TooMany,
    Failed,
}

async fn is_there(dir: &Path) -> bool {
    match control::ask(dir, Ask::Status {}).await {
        Ok(Told::Status(status)) => status.state != State::Stopping,
        Ok(_) => false,
        Err(Untold::Incompatible { .. } | Untold::NoAnswer | Untold::NotProven) => true,
        Err(Untold::NotRunning) => false,
    }
}

/// Serves a link until it ends: tells `outbox` what the service says, and
/// the service what the window does. How the service last said it was.
async fn attached<S: AsyncRead + AsyncWrite + Unpin>(
    stream: S,
    mut said: mpsc::UnboundedReceiver<ToService>,
    carried: &Mutex<Carried>,
    outbox: &impl Tell,
) -> Option<State> {
    let (mut from, mut to) = tokio::io::split(stream);
    let mut heard = Heard::default();
    let hears = async {
        while let Some(frame) = link::read::<ToDesktop>(&mut from, MAX_TO_DESKTOP).await {
            if !heard.take(frame, carried, outbox) {
                return;
            }
        }
    };
    let says = async {
        while let Some(frame) = said.recv().await {
            if link::write(&mut to, &frame, MAX_TO_SERVICE).await.is_err() {
                // The other side is gone: what it said last is read yet.
                break;
            }
        }
        std::future::pending::<()>().await;
    };
    tokio::select! {
        () = hears => {}
        () = says => {}
    }
    heard.state
}

/// What came over the link so far.
#[derive(Default)]
struct Heard {
    /// The last change that is known; `None` before the first snapshot.
    seq: Option<u64>,
    state: Option<State>,
}

impl Heard {
    /// Tells what `frame` says. `false` where it has no place here, which
    /// ends the link.
    fn take(&mut self, frame: ToDesktop, carried: &Mutex<Carried>, outbox: &impl Tell) -> bool {
        match frame {
            // Said once, before the window was.
            ToDesktop::Welcome { .. } => false,
            ToDesktop::Snapshot {
                seq,
                status,
                sessions,
                proposals,
                calls,
            } => {
                let known = self.seq.replace(seq);
                self.status(status, outbox);
                outbox.tell(AgentsEvent::Snapshot {
                    sessions: opened(sessions),
                    proposals: cards(proposals),
                    // Those heard of already are not said again; and none is
                    // kept twice, nor told of late, but one this window was
                    // to keep and did not hear of in time.
                    calls: calls
                        .into_iter()
                        .filter(|past| known.is_none_or(|known| past.seq > known))
                        .map(|past| (past.call.0, past.yours && known.is_some()))
                        .collect(),
                });
                if known.is_some() {
                    outbox.tell(AgentsEvent::ServiceSaid(ServiceSaid::FilesChanged));
                }
                true
            }
            ToDesktop::Changed {
                seq,
                notifies,
                change,
            } => {
                match self.seq {
                    None => return false,
                    Some(known) if seq <= known => return true,
                    Some(_) => self.seq = Some(seq),
                }
                let event = match change {
                    Change::Status { status } => {
                        self.status(status, outbox);
                        return true;
                    }
                    Change::Files {} => {
                        outbox.tell(AgentsEvent::ServiceSaid(ServiceSaid::FilesChanged));
                        return true;
                    }
                    Change::Sessions { sessions } => AgentsEvent::Sessions(opened(sessions)),
                    Change::Called { call } => AgentsEvent::Called(call.0),
                    Change::Proposals { proposals } => AgentsEvent::Proposals(cards(proposals)),
                };
                outbox.tell(match notifies {
                    true => event,
                    false => AgentsEvent::Quiet(Box::new(event)),
                });
                true
            }
            ToDesktop::LogPage { asked, page } => {
                outbox.tell(AgentsEvent::LogRead {
                    asked,
                    page: page.map(Into::into),
                });
                true
            }
            ToDesktop::Review { id, review, seal } => {
                let whole = review.map(|line| read_back(*line, &id, &seal));
                if let Some(Some(review)) = &whole {
                    let digest = review.card.digest.clone();
                    lock(carried).shown.insert(id.clone(), (digest, seal));
                }
                // One that reads back as another is none to approve.
                let review = whole.flatten().map(Box::new);
                outbox.tell(AgentsEvent::ProposalReview { id, review });
                true
            }
            ToDesktop::Answered { id, answer } => {
                lock(carried).approving.remove(&id);
                let answer = answer.into();
                outbox.tell(AgentsEvent::ProposalAnswered { id, answer });
                true
            }
            ToDesktop::ReplayChecked { asked, checked } => {
                lock(carried).checking.remove(&asked);
                let checked = checked.into();
                outbox.tell(AgentsEvent::ReplayChecked { asked, checked });
                true
            }
            ToDesktop::Replayed {
                asked,
                result,
                logged,
            } => {
                lock(carried).replaying.remove(&asked);
                outbox.tell(AgentsEvent::Replayed {
                    asked,
                    result: result.into(),
                    logged,
                });
                true
            }
        }
    }

    fn status(&mut self, status: Box<Status>, outbox: &impl Tell) {
        self.state = Some(status.state);
        outbox.tell(AgentsEvent::Service(Supervision::Attached(status)));
    }
}

/// The review `line` holds, where what the window will show says what the
/// service sent, of the proposal that was asked for.
fn read_back(line: ReviewLine, id: &ProposalId, seal: &str) -> Option<Review> {
    let review = Review::from(line);
    let again = link::seal(&ReviewLine::from(review.clone()))?;
    (again == seal && review.card.id == *id).then_some(review)
}

fn opened(lines: Vec<SessionLine>) -> Vec<tabletist_access::SessionInfo> {
    lines.into_iter().map(|line| line.0).collect()
}

fn cards(lines: Vec<CardLine>) -> Vec<Card> {
    lines.into_iter().map(Card::from).collect()
}

#[cfg(test)]
#[cfg(unix)]
mod tests;
