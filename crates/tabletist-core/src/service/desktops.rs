//! The desktops the service started, and what each is told.
//!
//! A desktop is asked for with no argument at all ([`Desktops::show`]) and
//! is this very program, given one end of an unnamed pair
//! ([`crate::link`]). The service never takes one that comes by itself.
//!
//! What happens goes to one [`Hub`], which keeps how everything is now and
//! a short queue for each desktop. The service never waits for a window: one
//! that does not keep up loses its queue and is told everything anew. A
//! window that closes takes its queue with it, and nothing else.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tabletist_access::proposals::ProposalId;
use tabletist_access::{Call, Reference, Service, SessionInfo};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::{Notify, OwnedSemaphorePermit, Semaphore, mpsc, oneshot};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use crate::approvals::lowering::Lowering;
use crate::backend::replay::{Kept, NotReplayed, Unavailable};
use crate::backend::service::{Replays, Tell, read_log};
use crate::backend::{AgentsEvent, AppGateway, CallSeal, NotApproved};
use crate::control::{Code, ReviewCode, Told};
use crate::link::carried::{AnswerLine, CallLine, CardLine, ReviewLine, SessionLine};
use crate::link::{
    self, BUILD, Change, MAX_TO_DESKTOP, MAX_TO_SERVICE, PROTOCOL, Past, ToDesktop, ToService,
};
use crate::proposals::review::Card;
use crate::supervision::Status;

/// The most desktops at once.
const MOST: usize = 8;

/// How long a desktop has to show its window.
const SHOW: Duration = Duration::from_secs(10);

/// Asked again so soon after one was shown, it is that one that was meant.
const SAME: Duration = Duration::from_secs(2);

/// The most that wait for one window: a place at the control endpoint each,
/// and the others stay for whoever asks something else.
const WAITING: usize = 4;

/// How many changes wait for a desktop before it is told everything anew.
const QUEUE: usize = 256;

/// How many calls that ended are kept for the next snapshot.
const CALLS: usize = 256;

/// The most answers of any kind, a page of the log or one to a proposal, that
/// one desktop has being made and waiting for it together.
const PAGES: usize = 16;

/// The most replays one desktop has running. Fewer than [`PAGES`]: a long one
/// holds its answer's place, and what else the desktop asks has room.
const REPLAYS: usize = 8;

/// How many reviews of one desktop are known to have been sent to it. More
/// than there can be proposals pending.
const REVIEWS: usize = 256;

/// What a desktop asks that the service does in its turn, by its number.
pub(super) enum Said {
    Shown,
    /// The link is over, or never was.
    Gone,
    StopService,
    Lower(Vec<Lowering>),
    LookAgain,
}

/// What the service says to its desktops, and how everything is now.
#[derive(Clone, Default)]
pub(crate) struct Hub(Arc<Mutex<Held>>);

#[derive(Default)]
struct Held {
    /// Counts what was said. The last one is in everything below.
    seq: u64,
    status: Option<Box<Status>>,
    sessions: Vec<SessionInfo>,
    proposals: Vec<Card>,
    /// Each with its number and the desktop that was to keep it.
    calls: VecDeque<(u64, Option<u64>, Call)>,
    /// The server, while it serves: a session is stopped through it at
    /// once, whatever the service is waiting for.
    server: Option<Service<AppGateway>>,
    /// By number: the first is the oldest, and tells the person.
    links: BTreeMap<u64, Queue>,
    #[cfg(test)]
    files_told: usize,
}

struct Queue {
    waiting: VecDeque<(u64, bool, Arc<Change>)>,
    pages: VecDeque<ToDesktop>,
    /// The answers that will be among `pages`, and are being made.
    coming: usize,
    /// To be told everything: at first, and once it fell behind.
    anew: bool,
    wake: Arc<Notify>,
    /// The reviews this desktop was sent, the last [`REVIEWS`]: only these
    /// can be answered, and only by it.
    reviewed: VecDeque<Reviewed>,
    /// The proposals whose approval by it is being looked at.
    answering: HashSet<ProposalId>,
}

/// A review as it was sent: the plan it is of, and what it showed.
#[derive(PartialEq)]
struct Reviewed {
    id: ProposalId,
    digest: String,
    seal: String,
}

/// Why no window can be opened from here, where none can.
pub(super) fn cannot_open() -> Option<ReviewCode> {
    if !cfg!(unix) {
        return Some(ReviewCode::NotSupported);
    }
    super::commands::no_display().then_some(ReviewCode::NoDisplay)
}

impl Hub {
    fn held(&self) -> MutexGuard<'_, Held> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The server from now on, or none. What the one before said late is
    /// heard no more.
    pub fn serves(&self, server: Option<Service<AppGateway>>) {
        let mut held = self.held();
        held.server = server;
        held.sessions_changed();
    }

    /// How the service is now, said where it differs from the last time in
    /// more than its counts.
    pub fn status(&self, status: Status) {
        let mut held = self.held();
        let same = held.status.as_ref().is_some_and(|last| {
            (last.state, last.why, last.withdrawal_unsaved)
                == (status.state, status.why, status.withdrawal_unsaved)
        });
        let status = Box::new(status);
        held.status = Some(status.clone());
        if !same {
            held.say(Change::Status { status });
        }
    }

    pub fn files_changed(&self) {
        let mut held = self.held();
        #[cfg(test)]
        {
            held.files_told += 1;
        }
        held.say(Change::Files {});
    }

    /// How often that was said.
    #[cfg(test)]
    pub fn files_told(&self) -> usize {
        self.held().files_told
    }

    /// How many desktops are attached.
    pub fn attached(&self) -> usize {
        self.held().links.len()
    }

    /// Whether the desktop `id` is attached still.
    fn has(&self, id: u64) -> bool {
        self.held().links.contains_key(&id)
    }

    fn link(&self, id: u64) -> Arc<Notify> {
        let wake = Arc::new(Notify::new());
        wake.notify_one();
        let queue = Queue {
            waiting: VecDeque::new(),
            pages: VecDeque::new(),
            coming: 0,
            anew: true,
            wake: Arc::clone(&wake),
            reviewed: VecDeque::new(),
            answering: HashSet::new(),
        };
        self.held().links.insert(id, queue);
        wake
    }

    fn unlink(&self, id: u64) {
        self.held().links.remove(&id);
    }

    /// The next frame for the desktop `id`; `None` where there is none yet.
    /// `Err` once the link is taken away.
    fn next(&self, id: u64) -> Result<Option<ToDesktop>, ()> {
        let mut held = self.held();
        let held = &mut *held;
        let queue = held.links.get_mut(&id).ok_or(())?;
        if queue.anew {
            // Until it is known how the service is, nothing is.
            let Some(status) = held.status.clone() else {
                return Ok(None);
            };
            queue.anew = false;
            queue.waiting.clear();
            let past = |(seq, by, call): &(u64, Option<u64>, Call)| Past {
                seq: *seq,
                yours: *by == Some(id),
                call: CallLine(call.clone()),
            };
            return Ok(Some(ToDesktop::Snapshot {
                seq: held.seq,
                status,
                sessions: held.sessions.iter().cloned().map(SessionLine).collect(),
                proposals: held.proposals.iter().cloned().map(CardLine::from).collect(),
                calls: held.calls.iter().map(past).collect(),
            }));
        }
        if let Some((seq, notifies, change)) = queue.waiting.pop_front() {
            return Ok(Some(ToDesktop::Changed {
                seq,
                notifies,
                change: (*change).clone(),
            }));
        }
        Ok(queue.pages.pop_front())
    }

    /// The answer that [`Self::expects`] made room for.
    fn page(&self, id: u64, page: ToDesktop) {
        if let Some(queue) = self.held().links.get_mut(&id) {
            queue.coming = queue.coming.saturating_sub(1);
            queue.pages.push_back(page);
            queue.wake.notify_one();
        }
    }

    /// Makes room for one more answer to the desktop `id`, before anything is
    /// read for it; `false` where it does not take them as they come. Those
    /// still being made count as those that wait.
    fn expects(&self, id: u64) -> bool {
        let mut held = self.held();
        let queue = held.links.get_mut(&id);
        queue.is_some_and(|queue| {
            let room = queue.pages.len() + queue.coming < PAGES;
            queue.coming += usize::from(room);
            room
        })
    }

    /// Notes that the desktop `id` is sent this review, whatever it was
    /// sent of the proposal before.
    fn reviews(&self, id: u64, review: Reviewed) {
        if let Some(queue) = self.held().links.get_mut(&id) {
            queue.reviewed.retain(|sent| sent.id != review.id);
            queue.reviewed.push_back(review);
            if queue.reviewed.len() > REVIEWS {
                queue.reviewed.pop_front();
            }
        }
    }

    /// Whether the desktop `id` was sent exactly this review.
    fn was_sent(&self, id: u64, review: &Reviewed) -> bool {
        let held = self.held();
        held.links
            .get(&id)
            .is_some_and(|queue| queue.reviewed.contains(review))
    }

    /// Begins to answer an approval of the desktop `id`; `false` where one
    /// of the same proposal is not answered yet.
    fn answers(&self, id: u64, proposal: &ProposalId) -> bool {
        let mut held = self.held();
        held.links
            .get_mut(&id)
            .is_some_and(|queue| queue.answering.insert(proposal.clone()))
    }

    fn answered(&self, id: u64, proposal: ProposalId, answer: AnswerLine) {
        if let Some(queue) = self.held().links.get_mut(&id) {
            queue.answering.remove(&proposal);
        }
        let frame = ToDesktop::Answered {
            id: proposal,
            answer,
        };
        self.page(id, frame);
    }

    fn stop_session(&self, id: &str) {
        let server = self.held().server.clone();
        if server.is_some_and(|server| server.stop_session(id)) {
            log::info!("a session of an agent was stopped");
        }
    }
}

impl Held {
    /// The sessions the server has, read while nobody else can say others.
    fn sessions_changed(&mut self) {
        let open = self.server.as_ref().map(Service::open_sessions);
        self.sessions = open.unwrap_or_default();
        let sessions = self.sessions.iter().cloned().map(SessionLine).collect();
        self.say(Change::Sessions { sessions });
    }

    fn say(&mut self, change: Change) {
        self.seq += 1;
        let change = Arc::new(change);
        for (index, queue) in self.links.values_mut().enumerate() {
            if queue.waiting.len() >= QUEUE {
                queue.waiting.clear();
                queue.anew = true;
            }
            if !queue.anew {
                queue
                    .waiting
                    .push_back((self.seq, index == 0, Arc::clone(&change)));
            }
            queue.wake.notify_one();
        }
    }
}

impl Tell for Hub {
    fn tell(&self, event: AgentsEvent) {
        let mut held = self.held();
        match event {
            // As they are now, and not as they were when this was sent: it
            // may be from before the server was taken, or of the one before.
            AgentsEvent::Sessions(open) if held.server.is_none() && !open.is_empty() => {}
            AgentsEvent::Sessions(_) => held.sessions_changed(),
            AgentsEvent::Called(call) => {
                let by = held.links.keys().next().copied();
                held.say(Change::Called {
                    call: Box::new(CallLine(call.clone())),
                });
                let seq = held.seq;
                held.calls.push_back((seq, by, call));
                if held.calls.len() > CALLS {
                    held.calls.pop_front();
                }
            }
            AgentsEvent::Proposals(cards) => {
                held.proposals.clone_from(&cards);
                held.say(Change::Proposals {
                    proposals: cards.into_iter().map(CardLine::from).collect(),
                });
            }
            // A service has no other, and what holds a proposal's rows is
            // not told to everybody.
            AgentsEvent::Started { .. }
            | AgentsEvent::Failed(_)
            | AgentsEvent::Stopped
            | AgentsEvent::LogRead { .. }
            | AgentsEvent::InvestigationsRead { .. }
            | AgentsEvent::ReplayChecked { .. }
            | AgentsEvent::Replayed { .. }
            | AgentsEvent::Reviewed
            | AgentsEvent::CliTested { .. }
            | AgentsEvent::ProposalReview { .. }
            | AgentsEvent::ProposalAnswered { .. }
            | AgentsEvent::Service(_)
            | AgentsEvent::Snapshot { .. }
            | AgentsEvent::Quiet(_)
            | AgentsEvent::LinkOver
            | AgentsEvent::Readiness { .. }
            | AgentsEvent::Login { .. }
            | AgentsEvent::ServiceSaid(_) => {}
        }
    }
}

/// A desktop on its way up, and who waits for it.
struct Showing {
    id: u64,
    waiting: Vec<oneshot::Sender<Told>>,
}

/// The log of the service's calls, as a replay needs it.
#[derive(Clone)]
pub(super) struct LoggedAt {
    pub file: std::path::PathBuf,
    /// How long it keeps a call, as the policy says now.
    pub days: Arc<AtomicU32>,
    pub sealer: Arc<CallSeal>,
}

/// The desktops, as the service's own task keeps them.
pub(super) struct Desktops {
    pub hub: Hub,
    /// What they say, by their numbers.
    pub heard: mpsc::Receiver<(u64, Said)>,
    says: mpsc::Sender<(u64, Said)>,
    log: LoggedAt,
    gateway: AppGateway,
    places: Arc<Semaphore>,
    showing: Option<Showing>,
    /// The last that came up, and when.
    shown: Option<(u64, Instant)>,
    last: u64,
    program: Program,
    /// The links that are being served.
    attended: tokio::task::JoinSet<()>,
}

impl Desktops {
    pub fn new(log: LoggedAt, gateway: AppGateway) -> Self {
        let (says, heard) = mpsc::channel(64);
        Self {
            hub: Hub::default(),
            heard,
            says,
            log,
            gateway,
            places: Arc::new(Semaphore::new(MOST)),
            showing: None,
            shown: None,
            last: 0,
            program: Program::here(),
            attended: tokio::task::JoinSet::new(),
        }
    }

    /// Starts a desktop, or waits with the others for the one that is
    /// starting. `answer` is told once its window is up, or why there is
    /// none.
    pub fn show(&mut self, answer: oneshot::Sender<Told>) {
        let refuse = |answer: oneshot::Sender<Told>, code| {
            let _ = answer.send(Told::Refused { code });
        };
        if let Some(showing) = &mut self.showing {
            // Those who asked and went away make room.
            showing.waiting.retain(|waiting| !waiting.is_closed());
            match showing.waiting.len() < WAITING {
                true => showing.waiting.push(answer),
                false => refuse(answer, Code::TooMany),
            }
            return;
        }
        let same = |(id, at): (u64, Instant)| at.elapsed() < SAME && self.hub.has(id);
        if self.shown.is_some_and(same) {
            let _ = answer.send(Told::Shown);
            return;
        }
        if super::commands::no_display() {
            refuse(answer, Code::NoDisplay);
            return;
        }
        let Ok(place) = Arc::clone(&self.places).try_acquire_owned() else {
            refuse(answer, Code::TooMany);
            return;
        };
        let (child, stream) = match self.program.spawn() {
            Ok(started) => started,
            Err(code) => {
                refuse(answer, code);
                return;
            }
        };
        self.last += 1;
        let id = self.last;
        self.showing = Some(Showing {
            id,
            waiting: vec![answer],
        });
        let link = Link {
            id,
            hub: self.hub.clone(),
            says: self.says.clone(),
            log: self.log.clone(),
            gateway: self.gateway.clone(),
        };
        // Those that ended in the meantime.
        while self.attended.try_join_next().is_some() {}
        self.attended.spawn(attend(link, child, stream, place));
    }

    /// The desktop `id` is up, or gone: whoever waits for it is told.
    pub fn came(&mut self, id: u64, up: bool) {
        let Some(showing) = self.showing.take_if(|showing| showing.id == id) else {
            return;
        };
        if up {
            self.shown = Some((id, Instant::now()));
        }
        for waiting in showing.waiting {
            let told = match up {
                true => Told::Shown,
                false => Told::Refused {
                    code: Code::NotShown,
                },
            };
            let _ = waiting.send(told);
        }
    }

    /// Lets the links go, once each desktop was told what was said last, or
    /// a moment is over. The desktops themselves stay.
    pub async fn finish(mut self) {
        let told = async {
            loop {
                let waits = self.hub.held().links.values().any(|queue| {
                    queue.anew || !queue.waiting.is_empty() || !queue.pages.is_empty()
                });
                if !waits {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        let _ = tokio::time::timeout(Duration::from_secs(1), told).await;
        // The frame that was taken last is on its way.
        tokio::time::sleep(Duration::from_millis(20)).await;
        self.attended.abort_all();
    }
}

/// The program desktops are started from: the very one the service runs.
struct Program {
    #[cfg(all(unix, not(target_os = "linux")))]
    here: Option<Image>,
}

#[cfg(unix)]
type Stream = tokio::net::UnixStream;
/// No link is made on other systems, so there is none to hold.
#[cfg(not(unix))]
type Stream = tokio::io::DuplexStream;

impl Program {
    fn here() -> Self {
        Self {
            #[cfg(all(unix, not(target_os = "linux")))]
            here: std::env::current_exe().ok().and_then(Image::of),
        }
    }

    /// The running image itself, also where another file took its place
    /// since.
    #[cfg(target_os = "linux")]
    fn path(&self) -> Option<std::path::PathBuf> {
        Some("/proc/self/exe".into())
    }

    /// The file it was started from, while it is still that file.
    #[cfg(all(unix, not(target_os = "linux")))]
    fn path(&self) -> Option<std::path::PathBuf> {
        self.here.as_ref()?.unchanged()
    }

    /// Starts one, with one end of a new pair as its standard input. It has
    /// the service's own environment and one argument, and nobody who asked
    /// for it chose either. It is of a group of its own: what ends a
    /// service in a terminal does not end the windows.
    #[cfg(unix)]
    fn spawn(&self) -> Result<(tokio::process::Child, Stream), Code> {
        use std::os::unix::process::CommandExt;
        use std::process::{Command, Stdio};
        let path = self.path().ok_or(Code::DesktopUnavailable)?;
        // Where a pair is not closed-on-exec from its first moment, no
        // other program is started before it is.
        let _alone = tabletist_db::starting::alone();
        let pair = std::os::unix::net::UnixStream::pair();
        let (ours, theirs) = pair.map_err(|_| Code::DesktopUnavailable)?;
        let mut command = Command::new(path);
        command
            .arg0("tabletist")
            .arg(link::FLAG)
            .stdin(Stdio::from(std::os::fd::OwnedFd::from(theirs)))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0);
        let mut command = tokio::process::Command::from(command);
        // A window outlives the service that opened it.
        command.kill_on_drop(false);
        let started = ours
            .set_nonblocking(true)
            .and_then(|()| Ok((command.spawn()?, Stream::from_std(ours)?)));
        // With it goes this side's copy of the child's end.
        drop(command);
        started.map_err(|error| {
            log::error!("a desktop could not be started: {:?}", error.kind());
            Code::DesktopUnavailable
        })
    }

    #[cfg(not(unix))]
    fn spawn(&self) -> Result<(tokio::process::Child, Stream), Code> {
        Err(Code::DesktopUnavailable)
    }
}

/// A program by its file, and which file that was.
#[cfg(all(unix, any(test, not(target_os = "linux"))))]
struct Image {
    path: std::path::PathBuf,
    file: [u64; 5],
}

#[cfg(all(unix, any(test, not(target_os = "linux"))))]
impl Image {
    fn of(path: std::path::PathBuf) -> Option<Self> {
        let file = Self::identity(&path)?;
        Some(Self { path, file })
    }

    /// Its path, while the same file in the same state is there.
    fn unchanged(&self) -> Option<std::path::PathBuf> {
        (Self::identity(&self.path) == Some(self.file)).then(|| self.path.clone())
    }

    fn identity(path: &std::path::Path) -> Option<[u64; 5]> {
        use std::os::unix::fs::MetadataExt;
        let found = std::fs::metadata(path).ok()?;
        let (time, part) = (found.mtime(), found.mtime_nsec());
        Some([
            found.dev(),
            found.ino(),
            found.size(),
            time.unsigned_abs(),
            part.unsigned_abs(),
        ])
    }
}

/// One desktop's link, as the tasks that serve it know it.
#[derive(Clone)]
struct Link {
    id: u64,
    hub: Hub,
    says: mpsc::Sender<(u64, Said)>,
    log: LoggedAt,
    gateway: AppGateway,
}

/// The replays one desktop has running, by the number it gave each. The end
/// of the link cancels them: nobody is there to see what they answer.
#[derive(Clone, Default)]
struct Replaying {
    over: CancellationToken,
    running: Arc<Mutex<HashMap<u64, CancellationToken>>>,
}

impl Replaying {
    fn held(&self) -> MutexGuard<'_, HashMap<u64, CancellationToken>> {
        self.running.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn cancel(&self, asked: u64) {
        if let Some(cancel) = self.held().get(&asked) {
            cancel.cancel();
        }
    }
}

impl Link {
    /// What replays the log's calls: the server that serves programs, with
    /// what they may read now. A desktop gives it nothing but a reference.
    fn replays(&self) -> Replays {
        let hub = self.hub.clone();
        Replays {
            kept: Kept {
                log: self.log.file.clone(),
                days: self.log.days.load(Ordering::SeqCst),
            },
            seal: Arc::clone(&self.log.sealer),
            gateway: self.gateway.clone(),
            serves: Arc::new(move || hub.held().server.clone()),
            unserved: Unavailable::NotServed,
        }
    }

    fn check_replay(&self, asked: u64, reference: Reference) {
        let link = self.clone();
        tokio::spawn(async move {
            let checked = link.replays().check(&reference).await.into();
            link.hub
                .page(link.id, ToDesktop::ReplayChecked { asked, checked });
        });
    }

    fn replay(&self, asked: u64, reference: Reference, replaying: &Replaying) {
        let (link, replaying) = (self.clone(), replaying.clone());
        let cancel = replaying.over.child_token();
        {
            let mut running = replaying.held();
            if running.len() >= REPLAYS {
                let why = format!(
                    "{REPLAYS} replays are running in this window. Wait for one to end, or cancel one."
                );
                let result = Err(NotReplayed::Refused(why)).into();
                let logged = true;
                self.hub.page(
                    self.id,
                    ToDesktop::Replayed {
                        asked,
                        result,
                        logged,
                    },
                );
                return;
            }
            running.insert(asked, cancel.clone());
        }
        tokio::spawn(async move {
            // Boxed: a call's future is deep.
            let (result, logged) = Box::pin(link.replays().run(&reference, &cancel)).await;
            replaying.held().remove(&asked);
            let result = result.into();
            let frame = ToDesktop::Replayed {
                asked,
                result,
                logged,
            };
            link.hub.page(link.id, frame);
        });
    }

    /// Sends the review of `proposal`, and notes what was sent.
    fn review(&self, proposal: ProposalId) {
        let review = self.gateway.proposals().review_of(&proposal);
        let sent = review.and_then(|review| {
            let digest = review.card.digest.clone();
            let line = ReviewLine::from(review);
            let seal = link::seal(&line)?;
            Some((Box::new(line), digest, seal))
        });
        let (review, seal) = match sent {
            Some((line, digest, seal)) => {
                let review = Reviewed {
                    id: proposal.clone(),
                    digest,
                    seal: seal.clone(),
                };
                self.hub.reviews(self.id, review);
                (Some(line), seal)
            }
            None => (None, String::new()),
        };
        let id = proposal;
        self.hub
            .page(self.id, ToDesktop::Review { id, review, seal });
    }

    /// Approves `review`, which this desktop was sent, on a task of its own:
    /// what a whole frame asked for goes on where the window closes. The
    /// check it passes first, the one step that takes a proposal, and the
    /// admissions of its write are the service's.
    fn approve(&self, review: Reviewed) {
        if !self.hub.answers(self.id, &review.id) {
            let answer = AnswerLine::NotTaken(NotApproved::NotNow);
            let id = review.id;
            self.hub.page(self.id, ToDesktop::Answered { id, answer });
            return;
        }
        let link = self.clone();
        tokio::spawn(async move {
            let approved = link
                .gateway
                .approve_checked(&review.id, &review.digest)
                .await;
            let answer = match approved {
                Ok(()) => AnswerLine::Approved,
                Err(why) => AnswerLine::NotTaken(why),
            };
            link.hub.answered(link.id, review.id, answer);
        });
    }

    fn reject(&self, review: Reviewed) {
        let answer = match self.gateway.proposals().reject(&review.id, &review.digest) {
            Ok(()) => AnswerLine::Rejected,
            Err(why) => AnswerLine::NotTaken(why),
        };
        let id = review.id;
        self.hub.page(self.id, ToDesktop::Answered { id, answer });
    }
}

/// Serves a desktop from its start to the end of its link, then waits for
/// the process: its place is free only once it is gone. One that did not
/// show a window in time is ended, through the handle held here.
async fn attend(
    link: Link,
    mut child: tokio::process::Child,
    stream: Stream,
    place: OwnedSemaphorePermit,
) {
    let shown = serve(&link, stream, SHOW).await;
    let _ = link.says.send((link.id, Said::Gone)).await;
    if !shown {
        let gone = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
        if gone.is_err() {
            let _ = child.kill().await;
        }
    }
    let _ = child.wait().await;
    drop(place);
}

/// Greets the desktop at `stream` and serves its link until it ends. Whether
/// it showed a window, which it has `time` for.
async fn serve<S: AsyncRead + AsyncWrite + Unpin>(
    link: &Link,
    mut stream: S,
    time: Duration,
) -> bool {
    let deadline = Instant::now() + time;
    let greeted = async {
        let welcome = ToDesktop::Welcome {
            protocol: PROTOCOL,
            build: BUILD.to_owned(),
        };
        let sent = link::write(&mut stream, &welcome, MAX_TO_DESKTOP).await;
        sent.ok()?;
        match link::read(&mut stream, MAX_TO_SERVICE).await? {
            ToService::Ready {
                protocol,
                build,
                sealed,
            } => (protocol == PROTOCOL && build == BUILD && sealed).then_some(()),
            ToService::Shown {}
            | ToService::StopSession { .. }
            | ToService::StopService {}
            | ToService::ReadLog { .. }
            | ToService::Lower { .. }
            | ToService::LookAgain {}
            | ToService::Review { .. }
            | ToService::Approve { .. }
            | ToService::Reject { .. }
            | ToService::ReplayCheck { .. }
            | ToService::Replay { .. }
            | ToService::CancelReplay { .. } => None,
        }
    };
    if !matches!(
        tokio::time::timeout_at(deadline, greeted).await,
        Ok(Some(()))
    ) {
        return false;
    }
    let wake = link.hub.link(link.id);
    let (mut from, mut to) = tokio::io::split(stream);
    let says = async {
        loop {
            match link.hub.next(link.id) {
                Ok(Some(frame)) => {
                    if link::write(&mut to, &frame, MAX_TO_DESKTOP).await.is_err() {
                        return;
                    }
                }
                Ok(None) => wake.notified().await,
                Err(()) => return,
            }
        }
    };
    let (up, mut is_up) = tokio::sync::watch::channel(false);
    let replaying = Replaying::default();
    let _over = replaying.over.clone().drop_guard();
    let hears = async {
        while let Some(frame) = link::read(&mut from, MAX_TO_SERVICE).await {
            // Each of these gets one answer, which there must be room for: a
            // desktop that asks and does not read is let go.
            let answered = matches!(
                frame,
                ToService::ReadLog { .. }
                    | ToService::Review { .. }
                    | ToService::Approve { .. }
                    | ToService::Reject { .. }
                    | ToService::ReplayCheck { .. }
                    | ToService::Replay { .. }
            );
            if answered && !link.hub.expects(link.id) {
                return;
            }
            let said = match frame {
                // Said once, and before all else.
                ToService::Ready { .. } => return,
                ToService::Shown {} => {
                    up.send_replace(true);
                    Said::Shown
                }
                ToService::StopSession { id } => {
                    link.hub.stop_session(&id);
                    continue;
                }
                ToService::ReadLog {
                    asked,
                    filter,
                    before,
                } => {
                    let link = link.clone();
                    tokio::spawn(async move {
                        let read = read_log(link.log.file, filter.0, before).await;
                        let frame = ToDesktop::LogPage {
                            asked,
                            page: read.map(Into::into),
                        };
                        link.hub.page(link.id, frame);
                    });
                    continue;
                }
                ToService::ReplayCheck { asked, reference } => {
                    link.check_replay(asked, reference);
                    continue;
                }
                ToService::Replay { asked, reference } => {
                    link.replay(asked, reference, &replaying);
                    continue;
                }
                ToService::CancelReplay { asked } => {
                    replaying.cancel(asked);
                    continue;
                }
                ToService::Review { id } => {
                    link.review(id);
                    continue;
                }
                // An answer to a review this desktop was not sent, or that
                // showed something else, is no window's of this service.
                ToService::Approve { id, digest, seal } => {
                    let review = Reviewed { id, digest, seal };
                    if !link.hub.was_sent(link.id, &review) {
                        return;
                    }
                    link.approve(review);
                    continue;
                }
                ToService::Reject { id, digest, seal } => {
                    let review = Reviewed { id, digest, seal };
                    if !link.hub.was_sent(link.id, &review) {
                        return;
                    }
                    link.reject(review);
                    continue;
                }
                ToService::StopService {} => Said::StopService,
                ToService::Lower { lowerings } => Said::Lower(lowerings),
                ToService::LookAgain {} => Said::LookAgain,
            };
            if link.says.send((link.id, said)).await.is_err() {
                return;
            }
        }
    };
    let late = async {
        let came = is_up.wait_for(|up| *up);
        if tokio::time::timeout_at(deadline, came).await.is_ok() {
            std::future::pending::<()>().await;
        }
    };
    tokio::select! {
        () = says => {}
        () = hears => {}
        () = late => {}
    }
    link.hub.unlink(link.id);
    *up.borrow()
}

#[cfg(test)]
mod tests;
