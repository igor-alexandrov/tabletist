//! The service while it runs: one task that owns the directory, looks at
//! what the person approved, serves programs or pauses, and answers its
//! control endpoint. Everything it does happens in its turn here, so a stop
//! never crosses a policy, nor a policy another.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tabletist_access::Log;
use tabletist_access::proposals::Status as Step;
use tabletist_access::tracked::Consent;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio::time::Instant;

use super::desktops::{Desktops, LoggedAt, Said};
use super::policy::{Look, Policy, Reader};
use super::readiness::Detail;
use crate::approvals::lowering::Lowering;
use crate::backend::service::{Keeper, Serving, gate, tell_proposals};
use crate::backend::{AppGateway, CallSeal};
use crate::control::{self, Ask, Busy, Code, Question, State, Status, Told, Why};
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

/// How long after a pause that no file may ever end, as of a keyring that is
/// locked, the service looks again by itself; twice as long each time, up to
/// [`RECOVERS_AT_MOST`]. Quietly, as every look, and never because somebody
/// asked how it is.
const RECOVERS: Duration = Duration::from_secs(2);
const RECOVERS_AT_MOST: Duration = Duration::from_secs(30);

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
    /// Nothing may be served; and more of why, where the look knew it.
    Refused(Why, Option<Detail>),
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
///
/// `at_login`: nobody is there to read why it did not start, and the keyring
/// may open a moment later. So where a first look found no more than that
/// the keyring says nothing, it stays, paused, and `ready` is told so.
pub(super) async fn run(
    setup: Setup,
    at_login: bool,
    stop: impl Future<Output = ()>,
    ready: impl FnOnce(&Status),
) -> Ended {
    tokio::pin!(stop);
    let started = tokio::select! {
        biased;
        () = &mut stop => return Ended::Interrupted,
        started = Service::start(setup, at_login) => started,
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

/// Whether what kept `look` from serving can pass with nobody doing anything
/// here: the keyring gave nothing without asking, or something took too long.
fn may_pass(look: Option<&Look>) -> bool {
    look.is_none_or(|look| {
        look.policy == Err(Why::ApprovalsUnverified) && look.detail.is_some_and(Detail::of_keyring)
    })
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
    /// How old the last look is before a paused service looks again.
    recovers: Duration,
    unsaved: bool,
    stopping: bool,
    control: Option<control::Listening>,
    desktops: Desktops,
    /// What a person took away in a desktop, for the next look to take off
    /// the record. The look that has them takes them, once.
    lowered: Arc<Mutex<Vec<Lowering>>>,
    /// A look found a file changed, and the desktops were not told so. Set
    /// by the look itself: one that took too long is heard of all the same.
    files_changed: Arc<AtomicBool>,
}

impl Service {
    /// Takes the directory, looks, and serves. Nothing is left where it
    /// does not: the lock goes last. For `at_login` see [`run`].
    async fn start(
        setup: Setup,
        at_login: bool,
    ) -> Result<(Self, mpsc::Receiver<Question>), Ended> {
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
        let sealer = Arc::new(sealer.alone());
        let (gate, keeper) = gate();
        gateway.set_gate(gate);
        let runtime = waits()
            .map_err(|error| Ended::Failed(format!("waiting for the keyring failed: {error}")))?;
        let log_days = Arc::<AtomicU32>::default();
        let logged = LoggedAt {
            file: dirs.agents_log_file(),
            days: Arc::clone(&log_days),
            sealer: Arc::clone(&sealer),
        };
        let desktops = Desktops::new(logged, gateway.clone());
        // A look, or what it asked of the keyring, may outlive this service
        // and still write: whoever has the reader's keyring owns the folder.
        let reads = keyring.holding(Arc::clone(&owner));
        let mut service = Self {
            instance: uuid::Uuid::new_v4().simple().to_string(),
            started_at: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |since| since.as_secs()),
            owner,
            gateway,
            keeper,
            reader: Some(Reader::new(dirs.clone(), reads, runtime)),
            late: None,
            dirs,
            log: None,
            log_days,
            keep_values,
            sealer,
            policy: None,
            serving: Err(Why::ApprovalsUnverified),
            ending: tokio::task::JoinSet::new(),
            looked: Instant::now(),
            recovers: RECOVERS,
            unsaved: false,
            stopping: false,
            control: None,
            desktops,
            lowered: Arc::default(),
            files_changed: Arc::default(),
        };
        // What the files take away is off the record after this, also where
        // it refuses to start: files put back later do not bring it back.
        let look = service.look().await;
        let waits = at_login && may_pass(look.as_ref());
        match &look {
            Some(Look { policy: Ok(_), .. }) => {}
            _ if waits => {}
            Some(Look {
                policy: Err(why),
                detail,
                ..
            }) => return Err(Ended::Refused(*why, *detail)),
            // It took too long, on the keyring or on the disk.
            None => return Err(Ended::Refused(Why::ApprovalsUnverified, None)),
        }
        // The first look finds every file new, and nobody is there to hear.
        service.files_changed.store(false, Ordering::SeqCst);
        service.open_log().await.map_err(Ended::Failed)?;
        let (questions, heard) = mpsc::channel(8);
        // Before programs can reach it: whoever finds them served finds out
        // by whom.
        let control = control::listen(Arc::clone(&service.owner), questions);
        service.control = Some(control.map_err(Ended::Failed)?);
        service.consent(look.as_ref()).await;
        tokio::spawn(tell_proposals(
            service.gateway.proposals().clone(),
            service.desktops.hub.clone(),
        ));
        service.apply(look);
        service.desktops.hub.status(service.status());
        match &service.serving {
            Ok(_) => Ok((service, heard)),
            // The folder is held and how it is can be asked. Programs have
            // nothing to connect to until a look verifies.
            Err(_) if waits => Ok((service, heard)),
            Err(why) => Err(Ended::Refused(*why, None)),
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
            // Whichever is ready, by chance: calls that never stop coming do
            // not keep a stop waiting.
            tokio::select! {
                () = &mut stop => {
                    self.begin_stop();
                    break;
                }
                () = self.keeper.wanted() => self.check().await,
                _ = tick.tick() => self.tick().await,
                Some(question) = questions.recv() => {
                    if self.answer(question).await {
                        break;
                    }
                }
                Some((id, said)) = self.desktops.heard.recv() => {
                    if self.desktop_said(id, said).await {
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
            // Said as it is, and nothing looked at: whoever asks changes
            // nothing by it.
            Ask::Status {} => (Told::Status(self.status()), false),
            Ask::ShowDesktop {} if self.stopping => {
                let code = Code::Stopping;
                (Told::Refused { code }, false)
            }
            // Answered once it is up, or is not.
            Ask::ShowDesktop {} => {
                self.desktops.show(question.answer);
                return false;
            }
            Ask::Stop { instance } | Ask::StopIfIdle { instance } if instance != self.instance => {
                let code = Code::OtherInstance;
                (Told::Refused { code }, false)
            }
            Ask::Stop { .. } | Ask::StopIfIdle { .. } if self.stopping => {
                let code = Code::Stopping;
                (Told::Refused { code }, false)
            }
            Ask::Stop { .. } => (self.begin_stop(), true),
            // One step: nothing is awaited between the two, and calls are
            // let on nowhere but in this turn.
            Ask::StopIfIdle { .. } => match self.busy() {
                Some(busy) => (Told::Busy(busy), false),
                None => (self.begin_stop(), true),
            },
        };
        // Whoever asked may be gone.
        let _ = question.answer.send(told);
        stops
    }

    /// Does what a desktop asks, and says whether it was to stop.
    async fn desktop_said(&mut self, id: u64, said: Said) -> bool {
        match said {
            Said::Shown => self.desktops.came(id, true),
            Said::Gone => self.desktops.came(id, false),
            Said::StopService if self.stopping => {}
            Said::StopService => {
                self.begin_stop();
                return true;
            }
            Said::Lower(lowerings) => {
                self.lowered
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .extend(lowerings);
                if !self.stopping {
                    self.check().await;
                }
            }
            Said::LookAgain if self.stopping => {}
            Said::LookAgain => {
                self.recovers = RECOVERS;
                self.check().await;
            }
        }
        false
    }

    /// What a stop now would cut off or lose. A call is counted before it
    /// waits for its check, so one that was let on is seen here, and one that
    /// comes after this is refused by the stop that follows. Calls that a
    /// pause has told to stop already are not counted: the stop waits for
    /// their end as well.
    fn busy(&self) -> Option<Busy> {
        let now = self.status();
        let busy = Busy {
            calls: now.calls,
            pending: now.proposals_pending,
            executing: now.proposals_executing,
            withdrawal_unsaved: now.withdrawal_unsaved,
        };
        let idle = busy.calls + busy.pending + busy.executing == 0 && !busy.withdrawal_unsaved;
        (!idle).then_some(busy)
    }

    /// Everything that came is refused from here on. What that ended.
    fn begin_stop(&mut self) -> Told {
        self.stopping = true;
        let now = self.status();
        self.pause(Why::Unavailable);
        self.keeper.answer(self.keeper.begin(), false);
        self.desktops.hub.status(self.status());
        Told::Stopping {
            instance: now.instance,
            sessions: now.sessions,
            discarded: now.proposals_pending,
            executing: now.proposals_executing,
            desktops: now.desktops,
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
                Some((id, said)) = self.desktops.heard.recv() => {
                    self.desktop_said(id, said).await;
                }
            }
        }
        actor.set_log(None);
        if let Some(control) = self.control.take() {
            control.finish().await;
        }
        self.desktops.finish().await;
        drop(self.log.take());
        // The owner, last: the next service may start from here on, or once
        // a look that is late is done or this process ends. Not waited for.
        drop(self.reader.take());
        drop(self.late.take());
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
        if (open && old >= FRESH) || (self.unsaved && old >= UNSAVED) {
            self.check().await;
        } else if self.changed().await {
            self.recovers = RECOVERS;
            self.check().await;
        } else if self.may_recover() && old >= self.recovers {
            self.recovers = (self.recovers * 2).min(RECOVERS_AT_MOST);
            self.check().await;
        }
        if self.serving.is_ok() {
            self.recovers = RECOVERS;
        }
    }

    /// Whether it is paused for something that can end with no file changed.
    fn may_recover(&self) -> bool {
        match &self.serving {
            Ok(_) => false,
            Err(Why::ApprovalsUnverified | Why::FilesUnreadable | Why::Unavailable) => true,
            // The files say so, or `unsaved` has its own time.
            Err(Why::AccessOff | Why::ForbiddenByPolicy | Why::WithdrawalUnsaved) => false,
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
        self.desktops.hub.status(self.status());
        if self.files_changed.swap(false, Ordering::SeqCst) {
            self.desktops.hub.files_changed();
        }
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
        let told = &self.desktops.hub;
        match Serving::start(&self.gateway, owner, log, days, sealer, told) {
            Ok(serving) => {
                self.desktops.hub.serves(Some(serving.server().clone()));
                self.serving = Ok(serving);
            }
            Err(_) => self.pause(Why::Unavailable),
        }
    }

    /// Serves nothing from now on: programs cannot connect, each session
    /// is ended and its calls stopped, and what waits for approval is
    /// revoked.
    fn pause(&mut self, why: Why) {
        if let Ok(mut serving) = std::mem::replace(&mut self.serving, Err(why)) {
            self.desktops.hub.serves(None);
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
        let lowered = Arc::clone(&self.lowered);
        let changed = Arc::clone(&self.files_changed);
        self.read(move |reader| {
            let mut waiting = lowered.lock().unwrap_or_else(PoisonError::into_inner);
            let lowered = std::mem::take(&mut *waiting);
            drop(waiting);
            let look = reader.look(&lowered);
            changed.fetch_or(look.changed, Ordering::SeqCst);
            look
        })
        .await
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
        // The calls first: one that ends in between has left its proposal
        // among those counted after.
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
        let desktops = self.desktops.hub.attached();
        let review_why = match desktops {
            0 => super::desktops::cannot_open(),
            _ => None,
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
            desktops: count(desktops),
            review_available: review_why.is_none() && !self.stopping,
            review_why,
            withdrawal_unsaved: self.unsaved,
        }
    }
}

#[cfg(test)]
mod tests;
