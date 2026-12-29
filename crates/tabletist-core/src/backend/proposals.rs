//! The one owner of proposed changes (spec §8, §9): every proposal there
//! is, in memory, and every step of its life, taken under one mutex that is
//! never held across a database's I/O.
//!
//! A program's proposal is previewed on a session of its own, opened
//! read-only for it and closed before the answer is sent; nothing waits for
//! the person. Only the person approves, in the app: no request a program
//! can send reaches [`Actor::approve`]. An approved proposal is written on
//! a writable session opened for it alone and closed when it ends, never
//! reused, one write at a time on each connection, and admitted at four
//! points (its approval, its turn, before its first change, before
//! `COMMIT`) against its connection's policy epoch, its expiry and a stop.
//!
//! What a program may be told of one is gated on the connection as it is
//! served now ([`Actor::status`]): its grant, target, environment, writable
//! state and guards as they were when it was made, and its table visible.
//! The log of calls gets an event for each step, with counts and codes
//! only.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tabletist_access::proposals::{
    By, Counts, DatabaseCode, Event, Happened, Outcome, ProposalId, Status,
};
use tabletist_access::proposed::{Impact, OutcomeTold, ProposalStatus};
use tabletist_access::{Log, Refused, code};
use tabletist_db::proposal::{self as plan, Applied, ChangePlan, Hooks};
use tabletist_db::{Connection, HostKeys, ObjectRef};
use tokio_util::sync::CancellationToken;

use super::agents::Agentable;
use super::lock;
use crate::proposals::Proposals;
use crate::proposals::review::{self, Card, Claimed, Review};
use crate::proposals::state::Step;
use crate::proposals::store::{Admission, Full, Refused as StoreRefused, Store, Submitted};

/// The longest a preview may read.
pub const PREVIEW_TIME: Duration = Duration::from_secs(30);
/// The longest a write may take, from its turn to its end (§9).
pub const WRITE_TIME: Duration = Duration::from_secs(60);
/// How long a write stopped or out of time is given to roll back once
/// its statement was cancelled, before its session is let go of.
const GRACE: Duration = Duration::from_secs(10);
/// How long a preview stopped or out of time is given to end its
/// read-only transaction once its statement was cancelled.
pub const GRACE_PREVIEW: Duration = Duration::from_secs(5);
/// How often expiry is looked at while the actor lives.
const TICK_EVERY: Duration = Duration::from_secs(1);

/// What a connection's proposals are bound to: a change of any of it is a
/// change of what may be proposed, and raises its epoch.
#[derive(Debug, Clone, PartialEq)]
pub struct Grant {
    served: Served,
    sources: tabletist_db::agent::Sources,
    proposals: Option<Proposals>,
    /// Whether its environment takes proposals (`Environment::takes_proposals`).
    takes_proposals: bool,
    /// Its effective limits: rows and the statements' time.
    limits: tabletist_db::agent::Limits,
    /// The SSH host keys trusted, where it goes through SSH.
    ssh_trust: Option<HostKeys>,
}

impl Grant {
    pub fn of(agentable: &Agentable, host_keys: &HostKeys) -> Self {
        Self {
            served: Served::of(agentable),
            sources: agentable.sources.clone(),
            proposals: agentable.proposals.clone(),
            takes_proposals: agentable.takes_proposals,
            limits: agentable.limits,
            ssh_trust: agentable.spec.ssh.as_ref().map(|_| host_keys.clone()),
        }
    }
}

/// What a proposal's status is told under (spec §10): the connection's
/// target, environment and writable state as it was made. Its guards and
/// its grant may change (the proposal is then revoked, and told so); a
/// change of these makes it another connection's, never told. Holds no
/// credential: the target is a digest.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Served {
    target: String,
    environment: Option<String>,
    writable: bool,
}

impl Served {
    fn of(agentable: &Agentable) -> Self {
        Self {
            target: target_digest(agentable),
            environment: agentable.environment.clone(),
            writable: agentable.writable,
        }
    }
}

/// SHA-256, in hex, of what the connection reaches and as whom: its spec
/// (no secrets), where its passwords come from, and the password command's
/// digest, which may hold one.
fn target_digest(agentable: &Agentable) -> String {
    use sha2::Digest;
    let hex = |bytes: &[u8]| -> String {
        sha2::Sha256::digest(bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    };
    let command = hex(serde_json::to_string(&agentable.password_command)
        .unwrap_or_default()
        .as_bytes());
    let whole = serde_json::json!({
        "spec": agentable.spec,
        "password": agentable.password,
        "ssh_secret": agentable.ssh_secret,
        "password_command": command,
    });
    hex(whole.to_string().as_bytes())
}

/// A proposal while its plan is held.
pub struct Held {
    pub plan: ChangePlan,
    /// The program's words, for the person.
    pub reason: String,
    pub by: By,
    /// The connection as it was served when it was made: what its write
    /// opens, once approved under the same epoch.
    pub opened_for: Agentable,
}

/// What is kept of a proposal for as long as it is told: never a value.
#[derive(Debug, Clone)]
struct Kept {
    connection: String,
    served: Served,
    table: ObjectRef,
    created: SystemTime,
    expires: SystemTime,
    rows: u64,
    /// Each operation, with its rows.
    operations: Vec<(crate::proposals::Operation, u64)>,
    /// What the program called itself, for the person.
    by: Option<Claimed>,
    /// The log of calls of the service it was submitted to: its steps go
    /// there, to its last, whatever the service does meanwhile (a write
    /// admitted to commit ends after a stop, or a restart onto another
    /// log). Let go of with its last step.
    log: Option<Log>,
}

#[derive(Default)]
struct State {
    #[cfg(any(test, feature = "testing"))]
    expiry_now: Option<Instant>,
    store: Store<Held>,
    kept: HashMap<ProposalId, Kept>,
    /// Each connection's grant as last served.
    grants: HashMap<String, Grant>,
    /// Each running write's stop.
    running: HashMap<ProposalId, CancellationToken>,
    /// The writes told to stop: admitted no further.
    stopped: HashSet<ProposalId>,
    /// Whether programmatic access is on: while it is off no connection is
    /// granted, so turning it off revokes everything not yet committing,
    /// and nothing is previewed, approved, admitted or told.
    serving: bool,
}

struct Shared {
    state: Mutex<State>,
    /// Each connection's turn: one write at a time.
    turns: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    log: Mutex<Option<Log>>,
    /// The steps on their way to their logs, written one after another in
    /// the order they happened, by a task on the runtime.
    logging: Mutex<Option<tokio::sync::mpsc::UnboundedSender<(Log, tabletist_access::Entry)>>>,
    hooks: Mutex<Hooks>,
    /// [`WRITE_TIME`], or a test's.
    write_time: Mutex<Duration>,
    /// Counted up by every step of any proposal's life: what the app's
    /// inbox is told anew on.
    changes: tokio::sync::watch::Sender<u64>,
    /// Whether expiry keeps time on a runtime already: once.
    ticking: std::sync::atomic::AtomicBool,
}

/// The proposals actor. A clone is the same actor.
#[derive(Clone)]
pub struct Actor {
    shared: Arc<Shared>,
}

impl Default for Actor {
    fn default() -> Self {
        let shared = Arc::new(Shared {
            state: Mutex::default(),
            turns: Mutex::default(),
            log: Mutex::default(),
            logging: Mutex::default(),
            hooks: Mutex::default(),
            write_time: Mutex::new(WRITE_TIME),
            changes: tokio::sync::watch::channel(0).0,
            ticking: std::sync::atomic::AtomicBool::new(false),
        });
        let actor = Self { shared };
        // Made on a runtime: it keeps time from now. Made off one, as the
        // backend's worker makes it, it does from [`Actor::keep_time`].
        if tokio::runtime::Handle::try_current().is_ok() {
            actor.keep_time();
        }
        actor
    }
}

impl Actor {
    /// Expires each proposal as its time runs out, from now on, on the
    /// runtime this is called on: once, whoever calls it again.
    pub fn keep_time(&self) {
        if self
            .shared
            .ticking
            .swap(true, std::sync::atomic::Ordering::SeqCst)
        {
            return;
        }
        tokio::spawn(ticking(Arc::downgrade(&self.shared)));
    }
}

async fn ticking(shared: Weak<Shared>) {
    loop {
        tokio::time::sleep(TICK_EVERY).await;
        let Some(shared) = shared.upgrade() else {
            return;
        };
        Actor { shared }.tick();
    }
}

fn now_ms(at: SystemTime) -> i64 {
    at.duration_since(UNIX_EPOCH).map_or(0, |since| {
        i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
    })
}

/// RFC 3339, in UTC, to the second.
fn rfc3339(at: SystemTime) -> String {
    let seconds = at.duration_since(UNIX_EPOCH).map_or(0, |since| {
        i64::try_from(since.as_secs()).unwrap_or(i64::MAX)
    });
    jiff::Timestamp::from_second(seconds)
        .map(|at| at.to_string())
        .unwrap_or_default()
}

/// The refusal a program is told for a preview's.
pub(super) fn refused_of(refused: plan::Refused) -> Refused {
    match refused {
        plan::Refused::NotGranted => Refused::new(
            code::PROPOSALS_OFF,
            "Programs may not propose this operation on this table.",
        ),
        plan::Refused::InvalidStatement(why) => Refused::new(
            code::INVALID_STATEMENT,
            format!("The statement is not one a proposal takes: {why}."),
        ),
        plan::Refused::NotAllowed(why) => Refused::new(
            code::NOT_ALLOWED,
            format!("This proposal is not one programs may make here: {why}."),
        ),
        plan::Refused::TableHidden => {
            Refused::new(code::TABLE_HIDDEN, "The table is hidden from programs.")
        }
        plan::Refused::NotSupported(why) => Refused::new(
            code::NOT_SUPPORTED,
            format!("Tabletist cannot propose this change: {why}."),
        ),
        plan::Refused::SideEffects(why) => Refused::new(
            code::SIDE_EFFECTS,
            format!("The change would do more than it says: {why}."),
        ),
        plan::Refused::MetadataNotVisible(why) => Refused::new(
            code::METADATA_NOT_VISIBLE,
            format!("Tabletist cannot see what the change would do: {why}."),
        ),
        plan::Refused::UnknownRow => Refused::new(
            code::UNKNOWN_ROW,
            "A change names a row the table does not have.",
        ),
        plan::Refused::TooManyRows => Refused::new(
            code::TOO_MANY_ROWS,
            "The proposal changes more rows than the connection's grant allows.",
        ),
        plan::Refused::TooLarge => Refused::new(
            code::TOO_LARGE,
            "The proposal holds more bytes than the connection's grant allows.",
        ),
        plan::Refused::Failed(failure) => failure_refused(failure),
    }
}

pub(super) fn failure_refused(failure: plan::Failure) -> Refused {
    match failure {
        plan::Failure::Busy => Refused::new(
            code::BUSY,
            "The table is held by other work. Propose it again in a moment.",
        ),
        plan::Failure::Timeout => Refused::new(code::TIMEOUT, "The preview took too long."),
        plan::Failure::Cancelled => Refused::new(code::CANCELLED, "The proposal was cancelled."),
        plan::Failure::Lost => Refused::new(
            code::CONNECTION_UNAVAILABLE,
            "The connection was lost while the proposal was read.",
        ),
        plan::Failure::Database(code) => Refused::new(
            code::QUERY_FAILED,
            match code.as_deref().and_then(DatabaseCode::parse) {
                Some(code) => format!("The database refused the preview ({}).", code.as_str()),
                None => "The database refused the preview.".to_owned(),
            },
        ),
        plan::Failure::UnexpectedEffect => Refused::new(
            code::QUERY_FAILED,
            "The preview read what it did not expect.",
        ),
    }
}

fn queue_full() -> Refused {
    Refused::new(
        code::QUEUE_FULL,
        "Too many proposals wait for the person, or are being read. Propose it again once some \
         are approved or rejected.",
    )
}

pub(super) fn proposals_off() -> Refused {
    Refused::new(
        code::PROPOSALS_OFF,
        "Programs may not propose changes on this connection now.",
    )
}

/// What opens an approved proposal's write session: writable, its
/// secrets read quietly, for it alone. `None` where it did not open.
pub type Opener = Box<
    dyn FnOnce(
            Agentable,
        )
            -> std::pin::Pin<Box<dyn std::future::Future<Output = Option<Connection>> + Send>>
        + Send,
>;

/// Why an approval was not taken, for the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotApproved {
    /// No such proposal, or no longer kept.
    Unknown,
    /// Approved already, finished, or the plan shown is not the one held.
    NotNow,
    Expired,
    Revoked,
    /// Too many writes are under way: it stays pending.
    Queue,
    /// The background service could not check, at that moment, what the
    /// person lets programs do: it stays pending, unless that ended it.
    Unverified,
    /// This window was not shown the review whole, so it has nothing to
    /// approve.
    NotShown,
}

impl Actor {
    /// The log of calls its events go to, while the service runs.
    pub fn set_log(&self, log: Option<Log>) {
        *lock(&self.shared.log) = log;
    }

    /// The pauses a test puts between a write's steps.
    #[cfg(any(test, feature = "testing"))]
    pub fn set_hooks(&self, hooks: Hooks) {
        *lock(&self.shared.hooks) = hooks;
    }

    /// A write's time, for a test that runs out of it.
    #[cfg(test)]
    pub fn set_write_time(&self, time: Duration) {
        *lock(&self.shared.write_time) = time;
    }

    /// The connection's policy epoch now.
    pub fn epoch(&self, connection: &str) -> u64 {
        lock(&self.shared.state).store.epoch(connection)
    }

    /// The connections as they are served from now on: each whose grant
    /// changed in any way, back to one it had before included, has its
    /// epoch raised, its proposals not yet committing revoked, and their
    /// writes stopped at once.
    ///
    /// Called under the gateway's policy lock, with the policy as it is now.
    pub fn set_grants(&self, connections: &[Agentable], host_keys: &HostKeys) {
        self.granted(connections, host_keys, None);
    }

    /// Programmatic access turned on or off, under the gateway's policy
    /// lock, with the policy as it is now: off, no connection is granted.
    pub fn set_serving(&self, on: bool, connections: &[Agentable], host_keys: &HostKeys) {
        self.granted(connections, host_keys, Some(on));
    }

    /// Whether a preview begun at `epoch` on `connection` may still be
    /// answered: access on, and the connection's grant unchanged since.
    pub fn still(&self, connection: &str, epoch: u64) -> bool {
        let state = lock(&self.shared.state);
        state.serving && state.store.epoch(connection) == epoch
    }

    /// Whether programmatic access is on, as the actor was last told.
    pub fn serving(&self) -> bool {
        lock(&self.shared.state).serving
    }

    fn granted(&self, connections: &[Agentable], host_keys: &HostKeys, serving: Option<bool>) {
        let now = Instant::now();
        let mut events = Vec::new();
        {
            let mut state = lock(&self.shared.state);
            if let Some(serving) = serving {
                state.serving = serving;
            }
            let served: HashMap<String, Grant> = match state.serving {
                true => connections
                    .iter()
                    .map(|agentable| (agentable.id.0.clone(), Grant::of(agentable, host_keys)))
                    .collect(),
                false => HashMap::new(),
            };
            let mut ids: HashSet<String> = state.grants.keys().cloned().collect();
            ids.extend(served.keys().cloned());
            for id in ids {
                if state.grants.get(&id) == served.get(&id) {
                    continue;
                }
                let revoked = state.store.policy_changed(&id, now);
                for proposal in revoked {
                    if let Some(stop) = state.running.get(&proposal).cloned() {
                        state.stopped.insert(proposal.clone());
                        stop.cancel();
                    }
                    events.push((proposal, Happened::Revoked, Some(Outcome::PolicyChanged)));
                }
            }
            state.grants = served;
        }
        for (id, happened, outcome) in events {
            self.event(&id, By::Desktop, happened, None, outcome);
        }
    }

    /// Leave the regular ticker and its notifications running on the runtime.
    #[cfg(any(test, feature = "testing"))]
    pub(super) fn pin_expiry(&self, now: Instant) {
        lock(&self.shared.state).expiry_now = Some(now);
    }

    /// Ends each proposal whose time ran out, and forgets those told long
    /// enough.
    pub fn tick(&self) {
        self.tick_at(Instant::now());
    }

    /// [`Actor::tick`] as at `now`.
    fn tick_at(&self, now: Instant) {
        let (expired, forgotten) = {
            let mut state = lock(&self.shared.state);
            #[cfg(any(test, feature = "testing"))]
            let now = state.expiry_now.unwrap_or(now);
            let expired = state.store.tick(now);
            let State { store, kept, .. } = &mut *state;
            let before = kept.len();
            kept.retain(|id, _| store.get(id).is_some());
            let forgotten = kept.len() < before;
            for id in &expired {
                if let Some(stop) = state.running.get(id) {
                    stop.cancel();
                }
            }
            (expired, forgotten)
        };
        // A card forgotten is a change of the inbox's, though no step of
        // a proposal's life told it.
        if forgotten {
            self.shared.changes.send_modify(|count| *count += 1);
        }
        for id in expired {
            self.event(&id, By::Desktop, Happened::Expired, None, None);
        }
    }

    /// Counts a preview on `agentable` as reading. Let go of by the guard.
    fn start_preview(
        &self,
        agentable: &Agentable,
        proposals: &Proposals,
    ) -> Result<Previewing, Refused> {
        let connection = agentable.id.0.clone();
        lock(&self.shared.state)
            .store
            .start_preview(&connection, limits_of(proposals))
            .map_err(|_| queue_full())?;
        Ok(Previewing {
            actor: self.clone(),
            connection,
        })
    }

    /// Holds a previewed proposal as pending, where its connection's
    /// epoch is still `epoch`, the one read before its preview began.
    fn hold(&self, held: Held, digest: String, epoch: u64) -> Result<ProposalStatus, Refused> {
        let Some(proposals) = held.opened_for.proposals.clone() else {
            return Err(proposals_off());
        };
        let limits = limits_of(&proposals);
        let created = SystemTime::now();
        let kept = Kept {
            connection: held.opened_for.name.clone(),
            served: Served::of(&held.opened_for),
            table: held.plan.table.clone(),
            created,
            expires: created + Duration::from_secs(u64::from(limits.expiry_secs)),
            rows: held.plan.row_count() as u64,
            operations: held
                .plan
                .counts()
                .into_iter()
                .map(|(operation, rows)| (operation_of(operation), rows as u64))
                .collect(),
            by: match &held.by {
                By::Program { agent, project, .. } => Some(Claimed {
                    agent: agent.clone(),
                    project: project.clone(),
                }),
                By::Desktop => None,
            },
            log: lock(&self.shared.log).clone(),
        };
        let by = held.by.clone();
        let connection = held.opened_for.id.0.clone();
        let bytes = plan_bytes(&held.plan);
        let id = {
            let mut state = lock(&self.shared.state);
            let id = state
                .store
                .submit(
                    Submitted {
                        connection,
                        digest,
                        bytes,
                        limits,
                        epoch,
                        plan: held,
                    },
                    Instant::now(),
                )
                .map_err(|full| match full {
                    Full::PolicyChanged => proposals_off(),
                    Full::TooLarge => Refused::new(
                        code::TOO_LARGE,
                        "The proposal holds more bytes than the connection's grant allows.",
                    ),
                    Full::Connection | Full::All | Full::Bytes | Full::Previews => queue_full(),
                })?;
            state.kept.insert(id.clone(), kept);
            self.event_in(&mut state, &id, by, Happened::Submitted, None, None);
            id
        };
        self.told(&id)
            .ok_or_else(tabletist_access::proposed::unknown_proposal)
    }

    /// Where `id` stands, as a program is told it, where `served` (the
    /// connections as programs are served them now) still serves its
    /// connection as when it was made and its table is visible.
    pub fn status(&self, id: &ProposalId, served: &[Agentable]) -> Result<ProposalStatus, Refused> {
        let unknown = tabletist_access::proposed::unknown_proposal;
        let (connection, kept) = {
            let state = lock(&self.shared.state);
            if !state.serving {
                return Err(unknown());
            }
            let entry = state.store.get(id).ok_or_else(unknown)?;
            let kept = state.kept.get(id).cloned().ok_or_else(unknown)?;
            (entry.connection.clone(), kept)
        };
        let now = served
            .iter()
            .find(|agentable| agentable.id.0 == connection)
            .ok_or_else(unknown)?;
        let table = &kept.table;
        let visible = !now.sources.hides_by_name(&table.schema, &table.name)
            // Any letters: a mask that may name it is taken to.
            && !now.sources.masked().iter().any(|column| {
                column.table.eq_ignore_ascii_case(&table.name)
                    && column
                        .schema
                        .as_ref()
                        .is_none_or(|schema| schema.eq_ignore_ascii_case(&table.schema))
            });
        // Served at Read (only such connections are in `served`), on the
        // same target, environment and writable state, its table visible.
        // A grant withdrawn or narrowed, or guards changed that leave the
        // table visible, revoke the proposal and it is told so.
        if Served::of(now) != kept.served || !visible {
            return Err(unknown());
        }
        self.told(id).ok_or_else(unknown)
    }

    /// The status as told, of a proposal kept.
    fn told(&self, id: &ProposalId) -> Option<ProposalStatus> {
        let state = lock(&self.shared.state);
        let entry = state.store.get(id)?;
        let kept = state.kept.get(id)?;
        let outcome = entry.status.finished().then(|| OutcomeTold {
            code: entry
                .outcome
                .as_ref()
                .map_or(entry.status.key(), Outcome::key)
                .to_owned(),
            rows_written: entry.rows_written,
            database_code: match &entry.outcome {
                Some(Outcome::Database(code)) => Some(code.as_str().to_owned()),
                _ => None,
            },
        });
        Some(ProposalStatus {
            proposal: id.as_str().to_owned(),
            connection: kept.connection.clone(),
            status: entry.status.key().to_owned(),
            created_at: rfc3339(kept.created),
            expires_at: rfc3339(kept.expires),
            impact: Impact {
                operation: match kept.operations.as_slice() {
                    [(operation, _)] => operation.key().to_owned(),
                    _ => "mixed".to_owned(),
                },
                rows: kept.rows,
            },
            outcome,
        })
    }

    /// The person rejected the proposal whose plan's digest they were
    /// shown.
    pub fn reject(&self, id: &ProposalId, digest: &str) -> Result<(), NotApproved> {
        {
            let mut state = lock(&self.shared.state);
            if state
                .store
                .get(id)
                .is_some_and(|entry| entry.digest != digest)
            {
                return Err(NotApproved::NotNow);
            }
            state
                .store
                .reject(id, Instant::now())
                .map_err(not_approved)?;
        }
        self.event(id, By::Desktop, Happened::Rejected, None, None);
        Ok(())
    }

    /// The person approved the plan whose digest they were shown: it is
    /// written on a session opened for it alone, in its connection's turn.
    /// Answers at once; the write goes on.
    pub fn approve(&self, id: &ProposalId, digest: &str, open: Opener) -> Result<(), NotApproved> {
        let stop = CancellationToken::new();
        let held = {
            let mut state = lock(&self.shared.state);
            // Off, nothing is approved: what was pending was revoked.
            if !state.serving {
                return Err(NotApproved::NotNow);
            }
            match state.store.approve(id, digest, Instant::now()) {
                Ok(held) => {
                    state.running.insert(id.clone(), stop.clone());
                    self.event_in(&mut state, id, By::Desktop, Happened::Approved, None, None);
                    held
                }
                Err(refused) => {
                    let happened = match refused {
                        StoreRefused::Expired => Some((Happened::Expired, None)),
                        StoreRefused::Revoked => {
                            Some((Happened::Revoked, Some(Outcome::PolicyChanged)))
                        }
                        StoreRefused::Unknown
                        | StoreRefused::NotNow(_)
                        | StoreRefused::Digest
                        | StoreRefused::Queue => None,
                    };
                    drop(state);
                    if let Some((happened, outcome)) = happened {
                        self.event(id, By::Desktop, happened, None, outcome);
                    }
                    return Err(not_approved(refused));
                }
            }
        };
        let actor = self.clone();
        let id = id.clone();
        tokio::spawn(async move {
            actor.write(&id, held, stop, open).await;
        });
        Ok(())
    }

    /// Asks for a write to stop: before it is admitted to commit it rolls
    /// back; after, nothing stops it.
    pub fn stop(&self, id: &ProposalId) {
        let mut state = lock(&self.shared.state);
        let executing = state
            .store
            .get(id)
            .is_some_and(|entry| entry.status == Status::Executing);
        if executing && let Some(stop) = state.running.get(id).cloned() {
            state.stopped.insert(id.clone());
            stop.cancel();
        }
    }

    /// Whether a write may go on at `at`, under the state's mutex, held
    /// for this alone.
    fn admit(&self, id: &ProposalId, at: Admission) -> Result<(), Option<Happened>> {
        let mut state = lock(&self.shared.state);
        if state.stopped.contains(id) || !state.serving {
            return Err(None);
        }
        state
            .store
            .admit(id, at, Instant::now())
            .map_err(|refused| match refused {
                StoreRefused::Expired => Some(Happened::Expired),
                StoreRefused::Revoked => Some(Happened::Revoked),
                StoreRefused::Unknown
                | StoreRefused::NotNow(_)
                | StoreRefused::Digest
                | StoreRefused::Queue => None,
            })
    }

    async fn write(&self, id: &ProposalId, held: Arc<Held>, stop: CancellationToken, open: Opener) {
        let connection = held.opened_for.id.0.clone();
        let ended = self.written(id, &held, &stop, open).await;
        let (how, outcome, rows) = match ended {
            Ended::Done(how, outcome, rows) => (Some(how), outcome, rows),
            // Ended by an admission: its status says how already.
            Ended::NotAdmitted(happened) => {
                if let Some(happened) = happened {
                    let outcome = match happened {
                        Happened::Revoked => Some(Outcome::PolicyChanged),
                        _ => None,
                    };
                    self.event(id, By::Desktop, happened, None, outcome);
                }
                (None, None, None)
            }
        };
        let finished = how.and_then(|how| {
            let mut state = lock(&self.shared.state);
            state
                .store
                .finish(id, how, outcome.clone(), rows, Instant::now())
                .ok()
        });
        {
            let mut state = lock(&self.shared.state);
            state.store.worker_ended(&connection);
            state.running.remove(id);
            state.stopped.remove(id);
        }
        if let Some(status) = finished {
            let happened = match status {
                Status::Committed => Happened::Committed,
                Status::Stale => Happened::Stale,
                Status::Uncertain => Happened::Uncertain,
                Status::Failed
                | Status::Pending
                | Status::Executing
                | Status::Committing
                | Status::Rejected
                | Status::Expired
                | Status::Revoked => Happened::Failed,
            };
            self.event(id, By::Desktop, happened, rows, outcome);
        }
    }

    /// The write's steps: its turn, its session, the plan applied within
    /// its time, and what it came to.
    async fn written(
        &self,
        id: &ProposalId,
        held: &Held,
        stop: &CancellationToken,
        open: Opener,
    ) -> Ended {
        let turn = Arc::clone(
            lock(&self.shared.turns)
                .entry(held.opened_for.id.0.clone())
                .or_default(),
        );
        let _turn = tokio::select! {
            biased;
            () = stop.cancelled() => return self.stopped_before_commit(id, Outcome::Cancelled),
            turn = turn.lock_owned() => turn,
        };
        if let Err(happened) = self.admit(id, Admission::Start) {
            return self.not_admitted(id, happened);
        }
        let write_time = *lock(&self.shared.write_time);
        let started = tokio::time::Instant::now();
        let deadline = started + write_time;
        let opened = tokio::select! {
            biased;
            () = stop.cancelled() => return self.stopped_before_commit(id, Outcome::Cancelled),
            () = tokio::time::sleep_until(deadline) => return self.stopped_before_commit(id, Outcome::Timeout),
            opened = open(held.opened_for.clone()) => opened,
        };
        let Some(conn) = opened else {
            return Ended::Done(Step::Fail, None, None);
        };
        let cancel = conn.cancel_handle();
        let hooks = lock(&self.shared.hooks).clone();
        // Past its deadline nothing is admitted, whichever of the timer and
        // the write the select below sees first.
        let late = std::sync::atomic::AtomicBool::new(false);
        let admit = |at: plan::Admission| {
            if tokio::time::Instant::now() >= deadline {
                late.store(true, std::sync::atomic::Ordering::SeqCst);
                return false;
            }
            let at = match at {
                // Still current, as before the first change: nothing moves.
                plan::Admission::Waiting | plan::Admission::PreDml => Admission::PreDml,
                plan::Admission::Commit => Admission::Commit,
            };
            self.admit(id, at).is_ok()
        };
        let mut applying = Box::pin(plan::apply(&conn, &held.plan, &admit, &hooks));
        let mut why_stopped = None;
        // The write's own step first: where it and the timer are ready at
        // once, the commit admission's deadline decides (see `admit`).
        let applied = tokio::select! {
            biased;
            applied = &mut applying => Some(applied),
            () = stop.cancelled() => {
                why_stopped = Some(Outcome::Cancelled);
                None
            }
            () = tokio::time::sleep_until(deadline) => {
                why_stopped = Some(Outcome::Timeout);
                None
            }
        };
        let applied = match applied {
            Some(applied) => applied,
            None => {
                // Stopped or out of time: admitted no further, its
                // statement cancelled unless `COMMIT` was admitted, and
                // given its time to roll back.
                let committing = {
                    let mut state = lock(&self.shared.state);
                    let committing = state
                        .store
                        .get(id)
                        .is_some_and(|entry| entry.status == Status::Committing);
                    if !committing {
                        state.stopped.insert(id.clone());
                    }
                    committing
                };
                if !committing {
                    let _ = cancel.cancel().await;
                }
                match tokio::time::timeout(GRACE, &mut applying).await {
                    Ok(applied) => applied,
                    Err(_) => match committing {
                        true => Applied::Uncertain,
                        false => Applied::NotAdmitted,
                    },
                }
            }
        };
        drop(applying);
        // Closed, whatever it came to: never used again.
        drop(conn);
        let outcome_of = |failure: plan::Failure| match failure {
            plan::Failure::Busy => Some(Outcome::Busy),
            plan::Failure::Timeout => Some(Outcome::Timeout),
            plan::Failure::Cancelled => Some(Outcome::Cancelled),
            plan::Failure::UnexpectedEffect => Some(Outcome::UnexpectedEffect),
            plan::Failure::Database(code) => code
                .as_deref()
                .and_then(DatabaseCode::parse)
                .map(Outcome::Database),
            plan::Failure::Lost => None,
        };
        match applied {
            Applied::Committed { rows } => Ended::Done(Step::Commit, None, Some(rows)),
            Applied::Uncertain => Ended::Done(Step::LoseAnswer, Some(Outcome::NoAnswer), None),
            Applied::Stale { table } => Ended::Done(
                Step::Stale,
                Some(match table {
                    true => Outcome::TableChanged,
                    false => Outcome::RowsChanged,
                }),
                None,
            ),
            Applied::Failed(failure) => Ended::Done(
                Step::Fail,
                why_stopped.or_else(|| outcome_of(failure)),
                None,
            ),
            Applied::NotAdmitted => match why_stopped {
                Some(outcome) => Ended::Done(Step::Fail, Some(outcome), None),
                None if late.load(std::sync::atomic::Ordering::SeqCst) => {
                    Ended::Done(Step::Fail, Some(Outcome::Timeout), None)
                }
                // Expired or revoked at an admission: told already by
                // its status, or stopped by the person.
                None => {
                    let stopped = lock(&self.shared.state).stopped.contains(id);
                    match stopped {
                        true => Ended::Done(Step::Fail, Some(Outcome::Cancelled), None),
                        false => self.not_admitted(id, self.why_ended(id)),
                    }
                }
            },
        }
    }

    /// How an admission ended it, read from its status.
    fn why_ended(&self, id: &ProposalId) -> Option<Happened> {
        let state = lock(&self.shared.state);
        match state.store.get(id).map(|entry| entry.status) {
            Some(Status::Expired) => Some(Happened::Expired),
            Some(Status::Revoked) => Some(Happened::Revoked),
            _ => None,
        }
    }

    fn not_admitted(&self, id: &ProposalId, happened: Option<Happened>) -> Ended {
        match happened {
            Some(happened) => Ended::NotAdmitted(Some(happened)),
            // Stopped: failed, as cancelled, where it is still executing.
            None => match self.why_ended(id) {
                Some(_) => Ended::NotAdmitted(None),
                None => Ended::Done(Step::Fail, Some(Outcome::Cancelled), None),
            },
        }
    }

    fn stopped_before_commit(&self, id: &ProposalId, why: Outcome) -> Ended {
        match self.why_ended(id) {
            // Revoked or expired: said by whoever ended it.
            Some(_) => Ended::NotAdmitted(None),
            None => Ended::Done(Step::Fail, Some(why), None),
        }
    }

    /// Writes a step of `id`'s life to the log of calls, where the service
    /// runs: its counts and codes, never what it changes.
    fn event(
        &self,
        id: &ProposalId,
        by: By,
        happened: Happened,
        rows_written: Option<u64>,
        outcome: Option<Outcome>,
    ) {
        let mut state = lock(&self.shared.state);
        self.event_in(&mut state, id, by, happened, rows_written, outcome);
    }

    /// [`Actor::event`] under the state's mutex, held already: called in
    /// the step's own hold of it, the step is queued for its log before
    /// any step after it can be. Nothing waits on the disk here.
    fn event_in(
        &self,
        state: &mut State,
        id: &ProposalId,
        by: By,
        happened: Happened,
        rows_written: Option<u64>,
        outcome: Option<Outcome>,
    ) {
        self.shared.changes.send_modify(|count| *count += 1);
        let Some(entry) = state.store.get(id) else {
            return;
        };
        let connection_id = entry.connection.clone();
        let Some(kept) = state.kept.get_mut(id) else {
            return;
        };
        // Its own log, to its last step, and then no longer held: the last
        // by what this step is, not by where the proposal stands now,
        // which a step after it may have moved already.
        let last = match happened {
            Happened::Submitted | Happened::Approved => false,
            Happened::Rejected
            | Happened::Expired
            | Happened::Revoked
            | Happened::Stale
            | Happened::Failed
            | Happened::Committed
            | Happened::Uncertain => true,
        };
        let log = match last {
            true => kept.log.take(),
            false => kept.log.clone(),
        };
        let Some(log) = log else {
            return;
        };
        let (connection, counts) = (kept.connection.clone(), counts_of(&kept.operations));
        let event = Event {
            at_ms: now_ms(SystemTime::now()),
            by,
            proposal: id.clone(),
            connection_id,
            connection,
            happened,
            counts,
            rows_written,
            outcome,
        };
        self.record(log, event.entry());
    }

    /// Writes `entry` to `log` after every step told before it: one task,
    /// on the runtime, writes them in turn, so the log keeps their order.
    fn record(&self, log: Log, entry: tabletist_access::Entry) {
        let mut logging = lock(&self.shared.logging);
        if logging.as_ref().is_none_or(|sender| sender.is_closed()) {
            let Ok(runtime) = tokio::runtime::Handle::try_current() else {
                return;
            };
            let (sender, mut steps) = tokio::sync::mpsc::unbounded_channel();
            runtime.spawn(async move {
                while let Some((log, entry)) = steps.recv().await {
                    let log: Log = log;
                    if let Err(error) = log.record(entry).await {
                        log::warn!("a proposal's step could not be logged: {error}");
                    }
                }
            });
            *logging = Some(sender);
        }
        if let Some(sender) = logging.as_ref() {
            let _ = sender.send((log, entry));
        }
    }

    /// A previewed plan, held: see [`crate::backend::AppGateway`]'s
    /// `propose`.
    pub(super) fn submit(&self, held: Held, epoch: u64) -> Result<ProposalStatus, Refused> {
        let digest = digest(&held.plan);
        self.hold(held, digest, epoch)
    }

    /// The pending proposal's plan and its digest, for the person's
    /// review.
    pub fn review(&self, id: &ProposalId) -> Option<(Arc<Held>, String)> {
        let state = lock(&self.shared.state);
        let entry = state.store.get(id)?;
        Some((entry.plan.clone()?, entry.digest.clone()))
    }

    /// Told of each step of any proposal's life, from now on.
    pub fn changes(&self) -> tokio::sync::watch::Receiver<u64> {
        self.shared.changes.subscribe()
    }

    /// Every proposal kept, the newest first, as the inbox lists them:
    /// no value, no SQL.
    pub fn cards(&self) -> Vec<Card> {
        let state = lock(&self.shared.state);
        let mut cards: Vec<Card> = state
            .store
            .entries()
            .filter_map(|entry| card(entry, state.kept.get(&entry.id)?))
            .collect();
        cards.sort_by(|a, b| {
            b.created
                .cmp(&a.created)
                .then_with(|| a.id.as_str().cmp(b.id.as_str()))
        });
        cards
    }

    /// A pending proposal, whole, for the person to check: a copy, with
    /// nothing of the connection but its name, its engine, the database
    /// and role its preview read as, and its table. `None` once it is no
    /// longer pending.
    pub fn review_of(&self, id: &ProposalId) -> Option<Review> {
        let (card, held) = {
            let state = lock(&self.shared.state);
            let entry = state.store.get(id)?;
            if entry.status != Status::Pending {
                return None;
            }
            (card(entry, state.kept.get(id)?)?, entry.plan.clone()?)
        };
        Some(reviewed(card, &held))
    }

    /// Where `id` stands, for the app.
    pub fn status_now(&self, id: &ProposalId) -> Option<Status> {
        lock(&self.shared.state)
            .store
            .get(id)
            .map(|entry| entry.status)
    }
}

/// The inbox's card of a proposal kept.
fn card(entry: &crate::proposals::store::Entry<Held>, kept: &Kept) -> Option<Card> {
    Some(Card {
        id: entry.id.clone(),
        digest: entry.digest.clone(),
        connection: entry.connection.clone(),
        connection_name: kept.connection.clone(),
        environment: kept.served.environment.clone(),
        table: kept.table.clone(),
        operations: kept.operations.clone(),
        rows: kept.rows,
        status: entry.status,
        outcome: entry.outcome.clone(),
        rows_written: entry.rows_written,
        created: kept.created,
        expires: kept.expires,
        by: kept.by.clone(),
    })
}

/// The grant's word for a plan's operation.
fn operation_of(operation: plan::Operation) -> crate::proposals::Operation {
    match operation {
        plan::Operation::Insert => crate::proposals::Operation::Insert,
        plan::Operation::Update => crate::proposals::Operation::Update,
        plan::Operation::Delete => crate::proposals::Operation::Delete,
    }
}

/// The person's copy of `held`'s plan.
fn reviewed(card: Card, held: &Held) -> Review {
    let plan = &held.plan;
    let seen = plan.seen();
    // Updated and deleted rows as read, then inserted rows, as the plan's
    // changes run.
    let rows: Vec<review::Row> = plan
        .rows
        .iter()
        .zip(&plan.after)
        .zip(&plan.changes)
        .map(|((before, after), change)| review::Row {
            operation: operation_of(change.operation()),
            before: Some(before.clone()),
            after: after.clone(),
        })
        .chain(plan.inserted.iter().map(|row| review::Row {
            operation: crate::proposals::Operation::Insert,
            before: None,
            after: Some(row.clone()),
        }))
        .collect();
    let columns = plan
        .columns
        .iter()
        .enumerate()
        .map(|(at, column)| review::Column {
            name: column.name.clone(),
            key: plan.key.contains(&column.name),
            changed: rows.iter().any(|row| {
                row.before.as_ref().and_then(|cells| cells.get(at))
                    != row.after.as_ref().and_then(|cells| cells.get(at))
            }),
        })
        .collect();
    let pairs = |pairs: &[(String, plan::Scalar)]| {
        pairs
            .iter()
            .map(|(column, scalar)| (column.clone(), scalar.value()))
            .collect()
    };
    let sent = plan
        .changes
        .iter()
        .map(|change| match change {
            plan::Change::Update { key, set } => review::Sent::Update {
                key: pairs(key),
                set: pairs(set),
            },
            plan::Change::Delete { key } => review::Sent::Delete { key: pairs(key) },
            plan::Change::Insert { values } => review::Sent::Insert {
                values: pairs(values),
            },
        })
        .collect();
    let sql = match &plan.source {
        plan::Source::Changes => None,
        plan::Source::Sql {
            text,
            params,
            columns,
        } => Some(review::AsSent {
            text: text.clone(),
            params: params
                .iter()
                .zip(columns)
                .map(|(value, columns)| (value.value(), columns.clone()))
                .collect(),
        }),
    };
    let statements = &plan.statements;
    let of = |step: review::Step, sql: &tabletist_db::Sql| review::Statement {
        step,
        text: sql.text.clone(),
        params: sql.params.clone(),
    };
    let mut ordered: Vec<review::Statement> = statements
        .begin
        .iter()
        .map(|text| review::Statement {
            step: review::Step::Begin,
            text: text.clone(),
            params: Vec::new(),
        })
        .collect();
    ordered.extend(
        statements
            .lock
            .iter()
            .map(|sql| of(review::Step::Lock, sql)),
    );
    ordered.extend(
        statements
            .pins
            .iter()
            .map(|sql| of(review::Step::Check, sql)),
    );
    ordered.extend(
        statements
            .size
            .iter()
            .map(|sql| of(review::Step::Check, sql)),
    );
    ordered.extend(
        statements
            .reread
            .iter()
            .map(|sql| of(review::Step::Reread, sql)),
    );
    ordered.extend(
        statements
            .absent
            .iter()
            .map(|sql| of(review::Step::Absent, sql)),
    );
    ordered.extend(
        statements
            .changes
            .iter()
            .map(|sql| of(review::Step::Write, sql)),
    );
    ordered.extend(
        statements
            .readback
            .iter()
            .map(|sql| of(review::Step::ReadBack, sql)),
    );
    Review {
        target: review::Target {
            engine: seen.engine.to_owned(),
            database: seen.database,
            role: seen.role,
            table: plan.table.clone(),
        },
        card,
        reason: held.reason.clone(),
        columns,
        rows,
        sent,
        sql,
        placeholders: match plan.dialect {
            tabletist_db::Dialect::Postgres => review::Placeholders::Numbered,
            tabletist_db::Dialect::MySql
            | tabletist_db::Dialect::Sqlite
            | tabletist_db::Dialect::BigQuery
            | tabletist_db::Dialect::DuckDb
            | tabletist_db::Dialect::ClickHouse => review::Placeholders::Positional,
        },
        statements: ordered,
    }
}

/// What a write came to.
enum Ended {
    /// Ended by a write's own step.
    Done(Step, Option<Outcome>, Option<u64>),
    /// Ended by an admission: how, where it is to be said.
    NotAdmitted(Option<Happened>),
}

fn not_approved(refused: StoreRefused) -> NotApproved {
    match refused {
        StoreRefused::Unknown => NotApproved::Unknown,
        StoreRefused::NotNow(_) | StoreRefused::Digest => NotApproved::NotNow,
        StoreRefused::Expired => NotApproved::Expired,
        StoreRefused::Revoked => NotApproved::Revoked,
        StoreRefused::Queue => NotApproved::Queue,
    }
}

fn limits_of(proposals: &Proposals) -> crate::proposals::Limits {
    proposals.limits
}

/// The bytes a plan holds, as the store counts them.
fn plan_bytes(plan: &ChangePlan) -> usize {
    serde_json::to_vec(&plan.canonical()).map_or(usize::MAX, |bytes| bytes.len())
}

/// The plan's digest: SHA-256 of its canonical JSON, in hex.
pub fn digest(plan: &ChangePlan) -> String {
    use sha2::Digest;
    let bytes = serde_json::to_vec(&plan.canonical()).unwrap_or_default();
    sha2::Sha256::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// A preview counted as reading, until dropped.
pub(super) struct Previewing {
    actor: Actor,
    connection: String,
}

impl Drop for Previewing {
    fn drop(&mut self) {
        lock(&self.actor.shared.state)
            .store
            .end_preview(&self.connection);
    }
}

impl Actor {
    /// See [`Actor::start_preview`].
    pub(super) fn previewing(
        &self,
        agentable: &Agentable,
        proposals: &Proposals,
    ) -> Result<Previewing, Refused> {
        self.start_preview(agentable, proposals)
    }
}

/// The rows of each kind a proposal changes, as its log events say them.
fn counts_of(operations: &[(crate::proposals::Operation, u64)]) -> Counts {
    let mut counts = Counts::default();
    for &(operation, rows) in operations {
        let rows = u32::try_from(rows).unwrap_or(u32::MAX);
        let kind = match operation {
            crate::proposals::Operation::Insert => &mut counts.insert,
            crate::proposals::Operation::Update => &mut counts.update,
            crate::proposals::Operation::Delete => &mut counts.delete,
        };
        *kind = kind.saturating_add(rows);
    }
    counts
}

#[cfg(test)]
pub(crate) mod tests;
