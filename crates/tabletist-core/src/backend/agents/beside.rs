//! The agents' part of a window that does not serve programs itself: one
//! the background service opened, which hears of its sessions and calls
//! over their link, or one beside a service it has no link to. The app
//! sends the commands and hears the events it always does; here is told
//! which of them the service has the answer to.
//!
//! What comes over a link is shown and no more. Nothing here gives programs
//! anything on its word.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::mpsc;

use super::super::lock;
use super::{AgentsCommand, AgentsEvent, Tell};
use crate::approvals::lowering::Lowering;
use crate::control::{self, Ask, Code, Told, Untold};
use crate::link::carried::{CardLine, FilterLine, SessionLine};
use crate::link::{self, Change, Inherited, MAX_TO_DESKTOP, MAX_TO_SERVICE, ToDesktop, ToService};
use crate::proposals::review::Card;
use crate::service::Asked;
use crate::supervision::{State, Status, Supervision};

/// What the window asks about the background service.
#[derive(Debug)]
pub enum ServiceCommand {
    /// Start one, in `dir`: this window serves programs no more.
    Start { dir: PathBuf },
    /// Stop the one there is.
    Stop { dir: PathBuf },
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
pub(super) struct Beside(Arc<Mutex<Role>>);

impl Beside {
    fn set(&self, role: Role) {
        let before = std::mem::replace(&mut *lock(&self.0), role);
        if let Role::Beside(asking) = before {
            asking.abort();
        }
    }

    fn say(&self, frame: ToService) {
        if let Role::Attached(says) = &*lock(&self.0) {
            let _ = says.send(frame);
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
            let last = attached(stream, said, &outbox).await;
            // What was shown was the service's, and is known no more.
            outbox.tell(AgentsEvent::Snapshot {
                sessions: Vec::new(),
                proposals: Vec::new(),
                calls: Vec::new(),
            });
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
            // No link carries a review or an answer to one: what a service
            // holds is told as no longer there.
            AgentsCommand::ReviewProposal(id) => {
                outbox.tell(AgentsEvent::ProposalReview { id, review: None });
                None
            }
            AgentsCommand::ApproveProposal { id, .. }
            | AgentsCommand::RejectProposal { id, .. } => {
                let answer = super::Answered::NotTaken(super::super::NotApproved::Unknown);
                outbox.tell(AgentsEvent::ProposalAnswered { id, answer });
                None
            }
            // The log's file, read as ever; and what is this window's own.
            // A replay runs on the server of whoever serves, which this
            // window is not.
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

    fn asked(&self, command: ServiceCommand, outbox: &impl Tell) {
        let (role, outbox) = (self.clone(), outbox.clone());
        match command {
            ServiceCommand::ServeHere => {
                self.set(Role::Embedded);
                outbox.tell(AgentsEvent::Service(Supervision::Embedded));
            }
            ServiceCommand::LookAgain => self.say(ToService::LookAgain {}),
            ServiceCommand::Lower(lowerings) => self.say(ToService::Lower { lowerings }),
            ServiceCommand::Shown => self.say(ToService::Shown {}),
            ServiceCommand::Start { dir } => {
                let embedded = matches!(*lock(&self.0), Role::Embedded);
                self.set(Role::Gone);
                tokio::spawn(async move {
                    match crate::service::start(&dir).await {
                        Asked::Done => role.watch(dir, &outbox),
                        Asked::Not(why) => {
                            outbox.tell(AgentsEvent::ServiceSaid(ServiceSaid::NotStarted(why)));
                            // As it was: a window that served goes on.
                            match embedded {
                                true => role.asked(ServiceCommand::ServeHere, &outbox),
                                false => role.gone(&outbox),
                            }
                        }
                    }
                });
            }
            ServiceCommand::Stop { dir } => {
                if matches!(*lock(&self.0), Role::Attached(_)) {
                    self.say(ToService::StopService {});
                    return;
                }
                tokio::spawn(async move {
                    match crate::service::stop(&dir).await {
                        Asked::Done => {
                            role.set(Role::Gone);
                            outbox.tell(AgentsEvent::Service(Supervision::Gone));
                        }
                        Asked::Not(why) => {
                            outbox.tell(AgentsEvent::ServiceSaid(ServiceSaid::NotStopped(why)));
                        }
                    }
                });
            }
            ServiceCommand::Open { dir } => {
                tokio::spawn(async move {
                    let code = match control::ask(&dir, Ask::ShowDesktop {}).await {
                        Ok(Told::Shown) => return,
                        Ok(Told::Refused { code }) => Some(code),
                        Ok(Told::Status(_) | Told::Stopping { .. }) | Err(_) => None,
                    };
                    outbox.tell(AgentsEvent::ServiceSaid(ServiceSaid::NotOpened(
                        match code {
                            Some(Code::NoDisplay) => NoWindow::NoDisplay,
                            Some(Code::TooMany) => NoWindow::TooMany,
                            Some(
                                Code::DesktopUnavailable
                                | Code::NotShown
                                | Code::Unreadable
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

/// Something the person is told about the service, once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServiceSaid {
    /// Why it did not start, in the service's words.
    NotStarted(String),
    NotStopped(String),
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
    outbox: &impl Tell,
) -> Option<State> {
    let (mut from, mut to) = tokio::io::split(stream);
    let mut heard = Heard::default();
    let hears = async {
        while let Some(frame) = link::read::<ToDesktop>(&mut from, MAX_TO_DESKTOP).await {
            if !heard.take(frame, outbox) {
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
    fn take(&mut self, frame: ToDesktop, outbox: &impl Tell) -> bool {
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
        }
    }

    fn status(&mut self, status: Box<Status>, outbox: &impl Tell) {
        self.state = Some(status.state);
        outbox.tell(AgentsEvent::Service(Supervision::Attached(status)));
    }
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
