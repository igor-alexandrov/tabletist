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
use crate::service::readiness::{self, Readiness};
use crate::service::{Asked, Restarted};
use crate::startup;
use crate::startup::login::{Login, Seen, Undone, inspected};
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
    /// Have the run `instance`, which the window shows, end where nothing is
    /// under way in it, and start another in its place. This window is
    /// attached to neither afterwards.
    Restart { dir: PathBuf, instance: String },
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
    /// Read whether the system starts the service at login, or have it
    /// changed first, on what the person was shown and nothing else.
    /// Answered with [`AgentsEvent::Login`], which carries `asked`.
    Login {
        dirs: AppDirs,
        login: fn(&AppDirs) -> Login,
        change: Option<(startup::Command, Seen)>,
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

/// How often a window whose service is gone looks for one that came back.
const LOOKED_EVERY: Duration = Duration::from_secs(5);

/// Who serves programs, as the worker knows it.
#[derive(Default)]
enum Role {
    #[default]
    Embedded,
    Attached(mpsc::UnboundedSender<ToService>),
    Beside(tokio::task::AbortHandle),
    /// There is none. What looks for one that comes back, but not while one
    /// is being started.
    Gone(Option<tokio::task::AbortHandle>),
}

/// The role the window has, and which one it is: what was begun in an
/// earlier role says and changes nothing in a later one.
#[derive(Default)]
struct Held {
    role: Role,
    turn: u64,
    /// The service is being restarted: a link that ends then has said
    /// nothing of whether there is a service.
    restarting: bool,
}

#[derive(Clone, Default)]
pub(super) struct Beside(Arc<Mutex<Held>>, Arc<Mutex<Carried>>);

/// What tells of the link of the role `turn`, for as long as that is the
/// window's.
#[derive(Clone)]
struct OfLink<T> {
    role: Beside,
    turn: u64,
    outbox: T,
}

impl<T: Tell> Tell for OfLink<T> {
    fn tell(&self, event: AgentsEvent) {
        match event {
            // What the service is and has. An answer to something asked over
            // the link is told whenever it comes.
            AgentsEvent::Service(_)
            | AgentsEvent::Snapshot { .. }
            | AgentsEvent::Sessions(_)
            | AgentsEvent::Proposals(_)
            | AgentsEvent::LinkOver
            | AgentsEvent::ServiceSaid(_) => {
                self.role.tell(self.turn, event, &self.outbox);
            }
            event => self.outbox.tell(event),
        }
    }
}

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
        matches!(lock(&self.0).role, Role::Embedded)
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

    /// Takes the role that `make` gives for its turn, unless the window has
    /// taken another since the turn `from`, and tells `event` with it.
    /// Whether it did.
    fn take(
        &self,
        from: Option<u64>,
        event: Option<AgentsEvent>,
        outbox: &impl Tell,
        make: impl FnOnce(u64) -> Role,
    ) -> bool {
        let mut held = lock(&self.0);
        if from.is_some_and(|from| from != held.turn) {
            return false;
        }
        held.turn += 1;
        let role = make(held.turn);
        if let Role::Beside(asking) | Role::Gone(Some(asking)) =
            std::mem::replace(&mut held.role, role)
        {
            asking.abort();
        }
        // Told while it is held, so that no two are told out of their order.
        if let Some(event) = event {
            outbox.tell(event);
        }
        true
    }

    /// Tells `event` where the window still has the role of `turn`.
    fn tell(&self, turn: u64, event: AgentsEvent, outbox: &impl Tell) {
        let held = lock(&self.0);
        if held.turn == turn {
            outbox.tell(event);
        }
    }

    fn turn(&self) -> u64 {
        lock(&self.0).turn
    }

    /// Whether `frame` is on its way.
    fn say(&self, frame: ToService) -> bool {
        match &lock(&self.0).role {
            Role::Attached(says) => says.send(frame).is_ok(),
            Role::Embedded | Role::Beside(_) | Role::Gone(_) => false,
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
                    Err(_) => self.watch(None, dir, outbox),
                }
            }
            Beginning::Beside(dir) => self.watch(None, dir, outbox),
        }
    }

    /// Serves the link at `stream`, and after it says what became of the
    /// service in `dir`.
    pub(super) fn attach<S>(&self, stream: S, dir: PathBuf, outbox: &impl Tell)
    where
        S: AsyncRead + AsyncWrite + Send + Unpin + 'static,
    {
        let (says, said) = mpsc::unbounded_channel();
        let mut turn = 0;
        self.take(None, None, outbox, |now| {
            turn = now;
            Role::Attached(says)
        });
        let role = self.clone();
        let outbox = OfLink {
            role: self.clone(),
            turn,
            outbox: outbox.clone(),
        };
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
            if role.restarts(turn) {
                return;
            }
            if last != Some(State::Stopping) && is_there(&dir).await {
                outbox.tell(AgentsEvent::ServiceSaid(ServiceSaid::LinkLost));
                role.watch(Some(turn), dir, &outbox.outbox);
            } else {
                role.gone(Some(turn), dir, &outbox.outbox);
            }
        });
    }

    /// Whether the link of `turn` ended with a restart under way, which says
    /// what there is instead: until then the window has no service.
    fn restarts(&self, turn: u64) -> bool {
        let mut held = lock(&self.0);
        let restarts = held.restarting && held.turn == turn;
        if restarts {
            held.role = Role::Gone(None);
        }
        restarts
    }

    /// Serves programs from here on.
    fn embeds(&self, from: Option<u64>, outbox: &impl Tell) {
        let event = AgentsEvent::Service(Supervision::Embedded);
        self.take(from, Some(event), outbox, |_| Role::Embedded);
    }

    /// There is no service in `dir`, unless the window has another role than
    /// that of `from`. One that comes back is found, by whoever started it.
    fn gone(&self, from: Option<u64>, dir: PathBuf, outbox: &impl Tell) {
        let (role, later) = (self.clone(), outbox.clone());
        let event = AgentsEvent::Service(Supervision::Gone);
        self.take(from, Some(event), outbox, |turn| {
            let looking = tokio::spawn(async move {
                loop {
                    tokio::time::sleep(LOOKED_EVERY).await;
                    let found = control::ask(&dir, Ask::Status {}).await;
                    if matches!(found, Ok(Told::Status(now)) if now.state != State::Stopping) {
                        role.watch(Some(turn), dir, &later);
                        return;
                    }
                }
            });
            Role::Gone(Some(looking.abort_handle()))
        });
    }

    /// Asks the service in `dir` how it is from now on, until it is gone,
    /// unless the window has another role than that of `from`. Asking changes
    /// nothing there.
    fn watch(&self, from: Option<u64>, dir: PathBuf, outbox: &impl Tell) {
        let (role, later) = (self.clone(), outbox.clone());
        self.take(from, None, outbox, |turn| {
            let asking = tokio::spawn(async move {
                let tell = |now| {
                    let event = AgentsEvent::Service(Supervision::Beside(now));
                    role.tell(turn, event, &later);
                };
                let mut last = None;
                let mut missed = 0;
                loop {
                    match control::ask(&dir, Ask::Status {}).await {
                        Ok(Told::Status(status)) => {
                            missed = 0;
                            let now = Some(Box::new(status));
                            if last.as_ref() != Some(&now) {
                                tell(now.clone());
                                last = Some(now);
                            }
                        }
                        Err(Untold::NotRunning) => {
                            missed += 1;
                            if missed > 1 {
                                role.gone(Some(turn), dir, &later);
                                return;
                            }
                        }
                        Ok(_) | Err(_) => {
                            missed = 0;
                            if last != Some(None) {
                                tell(None);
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
            Role::Beside(asking.abort_handle())
        });
    }

    /// Has the run `instance` in `dir` restarted, and says what came of it.
    /// Its guard is the service's own: nothing is stopped for this in any
    /// other way.
    fn restart(&self, dir: PathBuf, instance: String, outbox: &impl Tell) {
        let turn = {
            let mut held = lock(&self.0);
            match held.role {
                // The answer to the first is one to both.
                _ if held.restarting => return,
                // It went as this was pressed.
                Role::Embedded | Role::Gone(_) => {
                    let came = Box::new(Restarted::NotRunning);
                    outbox.tell(AgentsEvent::ServiceSaid(ServiceSaid::Restarted(came)));
                    return;
                }
                // Its link says what it still has to.
                Role::Attached(_) => {}
                // What it says while it ends is no news.
                Role::Beside(ref asking) => {
                    asking.abort();
                    held.role = Role::Gone(None);
                    held.turn += 1;
                }
            }
            held.restarting = true;
            held.turn
        };
        let (role, outbox) = (self.clone(), outbox.clone());
        tokio::spawn(async move {
            let came = crate::service::restart(&dir, Some(&instance)).await;
            // Whether it stopped first is not known.
            let came = came.unwrap_or(Restarted::NotAnswered);
            lock(&role.0).restarting = false;
            let anew = matches!(came, Restarted::Anew { .. });
            if let Restarted::NotStarted {
                message, readiness, ..
            } = came
            {
                not_started(message, readiness, &outbox);
                role.gone(Some(turn), dir, &outbox);
                return;
            }
            outbox.tell(AgentsEvent::ServiceSaid(ServiceSaid::Restarted(Box::new(
                came,
            ))));
            // A link that lasts is of the service that was left running.
            let linked = matches!(lock(&role.0).role, Role::Attached(_));
            if anew || !linked {
                role.watch(Some(turn), dir, &outbox);
            }
        });
    }

    /// Does what `command` asks where that is not the window's own server's:
    /// gives it back where it is.
    pub fn handle(&self, command: AgentsCommand, outbox: &impl Tell) -> Option<AgentsCommand> {
        if let AgentsCommand::Service(command) = command {
            self.asked(command, outbox);
            return None;
        }
        let attached = match &lock(&self.0).role {
            Role::Embedded => return Some(command),
            Role::Attached(_) => true,
            Role::Beside(_) | Role::Gone(_) => false,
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

    fn asked(&self, command: ServiceCommand, outbox: &impl Tell) {
        let (role, outbox) = (self.clone(), outbox.clone());
        match command {
            ServiceCommand::ServeHere => self.embeds(None, &outbox),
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
            // Whoever serves, and never on the interface's thread.
            ServiceCommand::Login {
                dirs,
                login,
                change,
                asked,
            } => {
                tokio::spawn(async move {
                    let result = at_login(dirs, login, change).await;
                    outbox.tell(AgentsEvent::Login { asked, result });
                });
            }
            ServiceCommand::Restart { dir, instance } => self.restart(dir, instance, &outbox),
            ServiceCommand::Start { dir } => {
                let embedded = self.embedded();
                self.take(None, None, &outbox, |_| Role::Gone(None));
                let turn = Some(self.turn());
                tokio::spawn(async move {
                    match crate::service::start(&dir).await {
                        Asked::Done => role.watch(turn, dir, &outbox),
                        Asked::Not(why, readiness) => {
                            not_started(why, readiness, &outbox);
                            // As it was: a window that served goes on.
                            match embedded {
                                true => role.embeds(turn, &outbox),
                                false => role.gone(turn, dir, &outbox),
                            }
                        }
                    }
                });
            }
            ServiceCommand::Stop { dir, instance } => {
                if matches!(lock(&self.0).role, Role::Attached(_)) {
                    self.say(ToService::StopService {});
                    return;
                }
                let turn = Some(self.turn());
                tokio::spawn(async move {
                    match crate::service::stop(&dir, instance.as_deref()).await {
                        // It may have been seen to be gone already.
                        Asked::Done => role.gone(turn, dir, &outbox),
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

/// Tells why a service did not start, and what it found where that is why.
fn not_started(why: String, readiness: Option<Readiness>, outbox: &impl Tell) {
    if let Some(readiness) = readiness {
        outbox.tell(AgentsEvent::ServiceSaid(ServiceSaid::Unready(readiness)));
    }
    outbox.tell(AgentsEvent::ServiceSaid(ServiceSaid::NotStarted(why)));
}

/// Reads whether the service starts at login, after `change` where there is
/// one: that is waited for as long as it takes, since one that is given up on
/// could still come.
async fn at_login(
    dirs: AppDirs,
    login: fn(&AppDirs) -> Login,
    change: Option<(startup::Command, Seen)>,
) -> Result<Seen, Undone> {
    let of = dirs.clone();
    let read = move || login(&of);
    let Some((command, shown)) = change else {
        return Ok(inspected(read).await);
    };
    let done = move || login(&dirs).does(command, Some(&shown));
    match tokio::task::spawn_blocking(done).await {
        Ok(done) => done.map(|done| done.now),
        // It ended without a word, maybe part of the way.
        Err(_) => Err(Undone {
            code: "startup_incomplete",
            message: String::new(),
            why: None,
            unsuitable: None,
            now: Box::new(inspected(read).await),
        }),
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
    /// What a restart came to, but where the new one did not start.
    Restarted(Box<Restarted>),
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
