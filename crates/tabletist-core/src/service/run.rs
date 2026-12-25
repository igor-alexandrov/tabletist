//! The service while it runs: one task that owns the directory, looks at
//! what the person approved, serves programs or pauses, and answers its
//! control endpoint. Everything it does happens in its turn here, so a stop
//! never crosses a policy, nor a policy another.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use tabletist_access::Log;
use tabletist_access::proposals::Status as Step;
use tabletist_access::tracked::Consent;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio::time::Instant;

use super::policy::{Look, Policy, Reader, SETTLES};
use crate::backend::AppGateway;
use crate::backend::service::{CallSeal, Keeper, Serving, gate};
use crate::control::{self, Ask, Code, Question, ReviewCode, State, Status, Told, Why};
use crate::ownership::Owner;
use crate::paths::AppDirs;
use crate::secrets::Keyring;

/// How long a look may take. One that takes longer is no answer: nothing
/// is served on it.
const LOOK: Duration = Duration::from_secs(2);

/// How often the files are compared with those last read.
const TICK: Duration = Duration::from_secs(1);

/// How old a look may be while a call or a proposal is open. A tick finds
/// it a moment short of two seconds.
const FRESH: Duration = Duration::from_millis(1_900);

/// How often a service that is paused looks again because it was asked how
/// it is.
const ASKED: Duration = Duration::from_secs(1);

/// How often what could be kept nowhere is tried again.
const UNSAVED: Duration = Duration::from_secs(5);

/// How long a stop waits for calls to end and for writes that commit.
const ENDING: Duration = Duration::from_secs(10);

/// Why the service is not there any more, or never was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Ended {
    /// Stopped in order.
    Stopped,
    /// Told to stop before it was ready.
    Interrupted,
    /// Somebody else owns the directory.
    Owned,
    /// Nothing may be served.
    Refused(Why),
    /// It could not start: why, in words for the person.
    Failed(String),
}

/// What a service is started with.
pub struct Setup {
    pub dirs: AppDirs,
    /// The directory it owns and is reached in (`AppDirs::agents_dir`).
    pub endpoint: PathBuf,
    pub keyring: Keyring,
}

/// Runs the service until it is asked to stop, or `stop` ends. `ready` is
/// told how it is once programs can reach it.
pub(super) async fn run(
    setup: Setup,
    stop: impl Future<Output = ()>,
    ready: impl FnOnce(&Status),
) -> Ended {
    tokio::pin!(stop);
    let started = tokio::select! {
        biased;
        () = &mut stop => return Ended::Interrupted,
        started = Service::start(setup) => started,
    };
    let (service, questions) = match started {
        Ok(started) => started,
        Err(ended) => return ended,
    };
    ready(&service.status());
    service.serve(questions, stop).await;
    Ended::Stopped
}

/// A runtime for the reader's waits on the keyring, which nothing ends
/// before the process does: a look the keyring never answers outlives the
/// service's own runtime, and must not find its clock gone.
fn waits() -> std::io::Result<tokio::runtime::Handle> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .thread_name("tabletist-keyring-waits")
        .build()?;
    let handle = runtime.handle().clone();
    std::mem::forget(runtime);
    Ok(handle)
}

struct Service {
    instance: String,
    started_at: u64,
    owner: Arc<Owner>,
    gateway: AppGateway,
    keeper: Keeper,
    /// The reader, but while a look is under way or never came back.
    reader: Option<Reader>,
    /// A look that took too long: the reader comes back with it.
    late: Option<JoinHandle<Reader>>,
    dirs: AppDirs,
    log: Option<Log>,
    log_days: Arc<AtomicU32>,
    /// Whether the log keeps the values given to published queries, as the
    /// last look has it.
    keep_values: Consent,
    /// What seals the log's calls, so that a window can replay them.
    sealer: Arc<CallSeal>,
    policy: Option<Box<Policy>>,
    /// The server, while it serves; else why it does not.
    serving: Result<Serving, Why>,
    /// Sessions of a server that stopped, ending.
    ending: tokio::task::JoinSet<()>,
    looked: Instant,
    /// When to look again at something about to be taken off the record.
    settles: Option<Instant>,
    unsaved: bool,
    stopping: bool,
    control: Option<control::Listening>,
}

impl Service {
    /// Takes the directory, looks, and serves. Nothing is left where it
    /// does not: the lock goes last.
    async fn start(setup: Setup) -> Result<(Self, mpsc::Receiver<Question>), Ended> {
        let Setup {
            dirs,
            endpoint,
            keyring,
        } = setup;
        let taken = tokio::task::spawn_blocking(move || Owner::take(&endpoint)).await;
        let owner = match taken {
            Ok(Ok(owner)) => Arc::new(owner),
            Ok(Err(why)) if why == crate::endpoint::ANOTHER_SERVES => return Err(Ended::Owned),
            Ok(Err(why)) => return Err(Ended::Failed(why)),
            Err(_) => return Err(Ended::Failed("taking the folder's lock failed".into())),
        };
        let gateway = AppGateway::new(keyring.clone());
        let keep_values = Consent::default();
        let log_file = dirs.agents_log_file();
        // Named by the log's folder, as a window's seal is.
        let state = log_file.parent().unwrap_or(&log_file);
        let sealer = CallSeal::new(keyring.clone(), state, keep_values.clone());
        let (gate, keeper) = gate();
        gateway.set_gate(gate);
        let runtime = waits()
            .map_err(|error| Ended::Failed(format!("waiting for the keyring failed: {error}")))?;
        let mut service = Self {
            instance: uuid::Uuid::new_v4().simple().to_string(),
            started_at: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |since| since.as_secs()),
            owner,
            gateway,
            keeper,
            reader: Some(Reader::new(dirs.clone(), keyring, runtime)),
            late: None,
            dirs,
            log: None,
            log_days: Arc::default(),
            keep_values,
            sealer: Arc::new(sealer),
            policy: None,
            serving: Err(Why::ApprovalsUnverified),
            ending: tokio::task::JoinSet::new(),
            looked: Instant::now(),
            settles: None,
            unsaved: false,
            stopping: false,
            control: None,
        };
        let mut look = service.look().await;
        // What the files take away is written before anything is decided,
        // also where that is a refusal to start: files put back later do
        // not bring it back. Files that keep changing are not waited for.
        for _ in 0..5 {
            if !look.as_ref().is_some_and(|look| look.settling) {
                break;
            }
            tokio::time::sleep(SETTLES).await;
            look = service.look().await;
        }
        match &look {
            Some(Look { policy: Ok(_), .. }) => {}
            Some(Look {
                policy: Err(why), ..
            }) => return Err(Ended::Refused(*why)),
            None => return Err(Ended::Refused(Why::ApprovalsUnverified)),
        }
        service.open_log().await.map_err(Ended::Failed)?;
        let (questions, heard) = mpsc::channel(8);
        // Before programs can reach it: whoever finds them served finds out
        // by whom.
        let control = control::listen(Arc::clone(&service.owner), questions);
        service.control = Some(control.map_err(Ended::Failed)?);
        service.consent(look.as_ref()).await;
        service.apply(look);
        match &service.serving {
            Ok(_) => Ok((service, heard)),
            Err(why) => Err(Ended::Refused(*why)),
        }
    }

    async fn open_log(&mut self) -> Result<(), String> {
        let file = self.dirs.agents_log_file();
        let opened = tokio::task::spawn_blocking(move || Log::open(&file)).await;
        match opened {
            Ok(Ok(opened)) => {
                self.log = Some(opened.log);
                Ok(())
            }
            // Its words name a file of the person's, and are theirs alone.
            Ok(Err(_)) | Err(_) => Err("the log of agents' calls could not be opened".into()),
        }
    }

    /// Serves until it is asked to stop, then ends in order.
    async fn serve(
        mut self,
        mut questions: mpsc::Receiver<Question>,
        mut stop: std::pin::Pin<&mut impl Future<Output = ()>>,
    ) {
        let mut tick = tokio::time::interval(TICK);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            let settles = self.settles;
            let settled = async {
                match settles {
                    Some(at) => tokio::time::sleep_until(at).await,
                    None => std::future::pending().await,
                }
            };
            // Whichever is ready, by chance: calls that never stop coming do
            // not keep a stop waiting.
            tokio::select! {
                () = &mut stop => {
                    self.begin_stop();
                    break;
                }
                () = self.keeper.wanted() => self.check().await,
                () = settled => self.check().await,
                _ = tick.tick() => self.tick().await,
                Some(question) = questions.recv() => {
                    if self.answer(question).await {
                        break;
                    }
                }
            }
        }
        self.end(questions).await;
    }

    /// Answers one question, and says whether it was to stop.
    async fn answer(&mut self, question: Question) -> bool {
        let (told, stops) = match question.ask {
            Ask::Status {} => {
                // The keyring may be unlocked since, which changes no file.
                if self.serving.is_err() && !self.stopping && self.looked.elapsed() >= ASKED {
                    self.check().await;
                }
                (Told::Status(self.status()), false)
            }
            Ask::ShowDesktop {} => {
                let code = Code::ReviewUnavailable;
                (Told::Refused { code }, false)
            }
            Ask::Stop {} if self.stopping => {
                let code = Code::Stopping;
                (Told::Refused { code }, false)
            }
            Ask::Stop {} => (self.begin_stop(), true),
        };
        // Whoever asked may be gone.
        let _ = question.answer.send(told);
        stops
    }

    /// Everything that came is refused from here on. What that ended.
    fn begin_stop(&mut self) -> Told {
        self.stopping = true;
        let now = self.status();
        self.pause(Why::Unavailable);
        self.keeper.answer(self.keeper.begin(), false);
        Told::Stopping {
            instance: now.instance,
            sessions: now.sessions,
            discarded: now.proposals_pending,
            executing: now.proposals_executing,
        }
    }

    /// Waits for what is ending, while it goes on saying how it is, then
    /// lets its files go, and the directory last.
    async fn end(mut self, mut questions: mpsc::Receiver<Question>) {
        let deadline = Instant::now() + ENDING;
        let actor = self.gateway.proposals().clone();
        let mut changes = actor.changes();
        loop {
            let ending = !self.ending.is_empty();
            let writing = self.proposals().1 > 0;
            if !ending && !writing {
                break;
            }
            tokio::select! {
                () = tokio::time::sleep_until(deadline) => break,
                _ = self.ending.join_next(), if ending => {}
                _ = changes.changed(), if writing => {}
                // One that came as its session was ending is not left
                // waiting for a look.
                () = self.keeper.wanted() => {
                    self.keeper.answer(self.keeper.begin(), false);
                }
                Some(question) = questions.recv() => {
                    self.answer(question).await;
                }
            }
        }
        actor.set_log(None);
        if let Some(control) = self.control.take() {
            control.finish().await;
        }
        drop(self.log.take());
        // The owner, last: the next service may start from here on.
        drop(self.owner);
    }

    async fn tick(&mut self) {
        let old = self.looked.elapsed();
        let (pending, executing) = self.proposals();
        let open = self
            .serving
            .as_ref()
            .is_ok_and(|serving| serving.server().calls_running() > 0)
            || pending + executing > 0;
        if (open && old >= FRESH) || (self.unsaved && old >= UNSAVED) || self.changed().await {
            self.check().await;
        }
    }

    /// Looks, does what that says, and lets the calls that came before on,
    /// or refuses them.
    async fn check(&mut self) {
        let turn = self.keeper.begin();
        let look = self.look().await;
        self.consent(look.as_ref()).await;
        self.apply(look);
        self.keeper.answer(turn, self.serving.is_ok());
    }

    /// Lets the log keep published queries' values, or no longer, before
    /// anything else of `look` is served: once this is done, none is kept by
    /// the consent from before. It waits for a commit under way and for
    /// nothing else. Where nothing is served, nothing is kept.
    async fn consent(&self, look: Option<&Look>) {
        let keep = look
            .and_then(|look| look.policy.as_ref().ok())
            .is_some_and(|policy| policy.keep_values);
        self.keep_values.set(keep).await;
    }

    /// Serves what `look` says, or pauses.
    fn apply(&mut self, look: Option<Look>) {
        self.looked = Instant::now();
        // The keyring or the disk did not answer in time.
        let Some(look) = look else {
            self.pause(Why::ApprovalsUnverified);
            return;
        };
        self.settles = look.settling.then(|| Instant::now() + SETTLES);
        self.unsaved = look.unsaved;
        let policy = match look.policy {
            Ok(policy) => policy,
            Err(why) => {
                self.pause(why);
                return;
            }
        };
        // The same again ends no call and makes no new descriptions.
        if self.policy.as_ref() != Some(&policy) {
            self.log_days.store(policy.log_days, Ordering::SeqCst);
            // First: a grant of keys taken away waits for nothing else.
            self.gateway
                .set_redis(policy.redis.clone(), &policy.host_keys);
            self.gateway.set_policies_noted(
                policy.readable.clone(),
                policy.offered.clone(),
                policy.host_keys.clone(),
                policy.notes.clone(),
            );
            self.policy = Some(policy);
        }
        if self.serving.is_ok() {
            return;
        }
        let Some(log) = &self.log else {
            self.pause(Why::Unavailable);
            return;
        };
        let owner = Arc::clone(&self.owner);
        let (days, sealer) = (Arc::clone(&self.log_days), Arc::clone(&self.sealer));
        match Serving::start(&self.gateway, owner, log, days, sealer) {
            Ok(serving) => self.serving = Ok(serving),
            Err(_) => self.pause(Why::Unavailable),
        }
    }

    /// Serves nothing from now on: programs cannot connect, each session
    /// is ended and its calls stopped, and what waits for approval is
    /// revoked.
    fn pause(&mut self, why: Why) {
        if let Ok(mut serving) = std::mem::replace(&mut self.serving, Err(why)) {
            serving.stop();
            self.ending.spawn(async move { serving.ended().await });
        }
        // Those that ended in the meantime.
        while self.ending.try_join_next().is_some() {}
        if self.policy.take().is_some() {
            self.gateway.set_redis(Vec::new(), &Default::default());
            self.gateway
                .set_policies(Vec::new(), Vec::new(), Default::default());
        }
    }

    /// What `reader` finds with `work`, within [`LOOK`]. `None` where it
    /// took longer, or one before it still does: the keyring does one thing
    /// at a time, and looks do not queue up behind it.
    async fn read<T: Send + 'static>(
        &mut self,
        work: impl FnOnce(&mut Reader) -> T + Send + 'static,
    ) -> Option<T> {
        if let Some(late) = self.late.take_if(|late| late.is_finished()) {
            self.reader = late.await.ok();
        }
        let mut reader = self.reader.take()?;
        let (found, finds) = tokio::sync::oneshot::channel();
        let job = tokio::task::spawn_blocking(move || {
            let _ = found.send(work(&mut reader));
            reader
        });
        let found = tokio::time::timeout(LOOK, finds).await;
        match found {
            Ok(found) => {
                self.reader = job.await.ok();
                found.ok()
            }
            Err(_) => {
                self.late = Some(job);
                None
            }
        }
    }

    async fn look(&mut self) -> Option<Look> {
        self.read(Reader::look).await
    }

    /// Whether a file changed, or cannot be told to be the same.
    async fn changed(&mut self) -> bool {
        // Already paused on a look that does not come back: only its end
        // says more.
        if self.late.as_ref().is_some_and(|late| !late.is_finished()) {
            return false;
        }
        self.read(|reader| reader.changed()).await.unwrap_or(true)
    }

    /// The proposals nobody has answered, and those being written.
    fn proposals(&self) -> (u32, u32) {
        let mut counts = (0, 0);
        for card in self.gateway.proposals().cards() {
            match card.status {
                Step::Pending => counts.0 += 1,
                Step::Executing | Step::Committing => counts.1 += 1,
                Step::Committed
                | Step::Rejected
                | Step::Expired
                | Step::Revoked
                | Step::Stale
                | Step::Failed
                | Step::Uncertain => {}
            }
        }
        counts
    }

    fn status(&self) -> Status {
        let count = |many: usize| u32::try_from(many).unwrap_or(u32::MAX);
        let (sessions, calls) = self.serving.as_ref().map_or((0, 0), |serving| {
            let server = serving.server();
            (
                count(server.open_sessions().len()),
                count(server.calls_running()),
            )
        });
        let (proposals_pending, proposals_executing) = self.proposals();
        let (state, why) = match &self.serving {
            _ if self.stopping => (State::Stopping, None),
            Ok(_) => (State::Serving, None),
            Err(why) => (State::Paused, Some(*why)),
        };
        Status {
            instance: self.instance.clone(),
            version: env!("CARGO_PKG_VERSION").to_owned(),
            protocol: control::PROTOCOL,
            state,
            why,
            started_at: self.started_at,
            sessions,
            calls,
            proposals_pending,
            proposals_executing,
            desktops: 0,
            review_available: false,
            review_why: Some(ReviewCode::NotSupported),
            withdrawal_unsaved: self.unsaved,
        }
    }
}
