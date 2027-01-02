//! The MCP server in the app: the connections agents may use, and the
//! gateway through which the server reaches them.
//!
//! The gateway keeps sessions of its own, one for each connection an agent
//! has used: a tab's session runs its own commands one at a time, and an
//! agent's ten-second query must not stall the grid behind it. Every one
//! is read-only at the database, whatever the connection's own box says.

use std::collections::HashMap;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::AtomicU32;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tabletist_access::keys::{KeysAnswer, KeysAsk, RedisListed};
use tabletist_access::{Failure, Gateway, Listed, Log, Schemas, Session};
use tabletist_db::agent::{Answer, Hidden, Limits, Read, Sources};
use tabletist_db::files::Attach;
use tabletist_db::{
    Access, CancelHandle, ColumnEntry, ConnectSpec, Connection, Driver, Error, HostKeys,
    ObjectInfo, ObjectRef, Secrets, StopFlag, Structure,
};
use tokio::sync::OwnedMutexGuard;
use tokio_util::sync::CancellationToken;

use super::attach::{AttachSaved, AttachTo};
use super::keys::{Keys, RedisServed};
use super::{Outbox, lock};
use crate::connections::{AgentAccess, ConnectionId, PasswordMode, SavedConnection};
use crate::env::Platform;
use crate::model::SecretKind;
#[cfg(any(unix, windows))]
use crate::ownership::Owner;
use crate::secrets::{Keyring, password_account, ssh_account};

#[cfg(any(unix, windows))]
pub mod beside;
#[cfg(any(unix, windows))]
pub(crate) mod gate;
#[cfg(any(unix, windows))]
pub(crate) mod listen;
#[cfg(target_os = "linux")]
pub(super) mod notify;
pub mod replay;
pub(super) mod seal;
#[cfg(any(unix, windows))]
pub(crate) mod serving;
pub mod test_cli;

pub use test_cli::CliTested;

/// A connection agents may use, as the server is given it: what opens it,
/// and what an agent calls it. Its password is not here: the gateway reads
/// it from the keyring when it opens the connection, as a tab does.
#[derive(Debug, Clone, PartialEq)]
pub struct Agentable {
    pub id: ConnectionId,
    /// What an agent calls it: its name and its environment, with a number
    /// after it where another connection would be called the same.
    pub name: String,
    /// Its environment's word ("production"), where it has one.
    pub environment: Option<String>,
    pub spec: ConnectSpec,
    pub password: PasswordMode,
    pub ssh_secret: PasswordMode,
    /// The command that prints the password, for `PasswordMode::Command`.
    pub password_command: Vec<String>,
    pub limits: Limits,
    /// What agents may not read of it, and the columns whose values they
    /// get masked: the person's, and each matching rule's of the
    /// administrator's policy.
    pub sources: Sources,
    /// A Files connection's: the saved connections its agents' session
    /// attaches, those whose own setting lets agents read them whole (see
    /// [`reaching`]). Empty for any other connection.
    pub attach: Vec<AttachTo>,
    /// What programs may propose on it now: what its files ask and the
    /// approvals record grants, both. `None` from [`agentable`]: the app
    /// gives it.
    pub proposals: Option<crate::proposals::Proposals>,
    /// Whether the person may write to it: not read-only by its own
    /// setting nor the administrator's. `false` from [`agentable`].
    pub writable: bool,
    /// Whether its environment takes proposals, as [`agentable`] reads it
    /// from the saved connection: checked here, in the backend, whatever
    /// `proposals` the app gives.
    pub takes_proposals: bool,
    /// The digest of what it reaches and as whom
    /// ([`crate::connections::target`]), every attachment it names among
    /// it. `None` where that is not known whole: its calls are then not
    /// kept to be replayed.
    pub target: Option<String>,
}

/// A connection programs may run published queries on, as the app gives
/// it to the gateway: at Published or Read, as it is served now, with the
/// publications in force on it.
#[derive(Debug, Clone, PartialEq)]
pub struct Offering {
    /// What opens it for programs, with what they may not read and every
    /// attachment they reach.
    pub agentable: Agentable,
    pub level: tabletist_access::Level,
    pub operations: Vec<Operation>,
}

/// One publication in force.
#[derive(Debug, Clone, PartialEq)]
pub struct Operation {
    pub approved: tabletist_access::Approved,
    /// The names of the attachments its preview ran with: a run attaches
    /// these, of those reached now, and never one more.
    pub attached: Vec<String>,
}

impl Offering {
    /// What a run of `publication` opens: the connection with only the
    /// attachments the publication was approved with, within its limits.
    /// `None` where it is not offered here.
    pub fn for_operation(&self, publication: &str) -> Option<Agentable> {
        let operation = self
            .operations
            .iter()
            .find(|operation| operation.approved.publication == publication)?;
        let mut agentable = self.agentable.clone();
        agentable
            .attach
            .retain(|to| operation.attached.contains(&to.name));
        agentable.limits = Limits {
            rows: agentable.limits.rows.min(operation.approved.limits.rows),
            timeout: agentable
                .limits
                .timeout
                .min(operation.approved.limits.timeout),
        };
        Some(agentable)
    }
}

/// The connections of `saved` that programs may run published queries
/// on: Published and Read, in its order, called as [`agentable`] calls
/// them. Their sources are the person's: the caller adds the
/// administrator's.
pub fn offering(saved: &[SavedConnection]) -> Vec<Agentable> {
    let names = agent_names(saved);
    let mut forced: Vec<SavedConnection> = saved.to_vec();
    for each in &mut forced {
        each.agents.access = match each.agents.access.offers() {
            true => AgentAccess::Read,
            false => AgentAccess::Off,
        };
    }
    let mut offered = agentable(&forced);
    // The names of all of `saved`, as programs call them: forcing a level
    // changes none.
    for each in &mut offered {
        if let Some(at) = saved.iter().position(|saved| saved.id == each.id) {
            each.name = names[at].clone();
        }
    }
    offered
}

/// Why agents don't reach a saved connection a Files connection
/// attaches: its agents' session is opened without it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeftOut {
    /// Its own agent access is Off, or the administrator's policy holds
    /// it Off.
    Off,
    /// It hides tables or masks columns, by the person's settings or a
    /// rule's: an attached database is read with no such check.
    Guards,
}

/// The connections of `saved` that agents may use, in its order. One that
/// is Off is left out: to an agent it does not exist.
///
/// An agent calls a connection by its name and its environment. Where two
/// saved connections would be called the same, Off or not, each is called
/// that with the start of its id after it. So a name means one database for
/// as long as the connections called the same are the same ones: turning
/// one Off, or on, changes no name. When one of them is added or removed
/// the names of the others change with it, the bare name among them, and
/// an agent learns the new ones from `list_connections`.
pub fn agentable(saved: &[SavedConnection]) -> Vec<Agentable> {
    let all = saved;
    saved
        .iter()
        .zip(agent_names(saved))
        // Read only: a connection that offers programs its published
        // queries and no more is never served for SQL or discovery
        // ([`offering`] lists it).
        .filter(|(saved, _)| saved.agents.access.reads())
        // Agents get no Redis connection in this version, whatever its
        // table says: one is never opened for them (it has no SQL).
        .filter(|(saved, _)| saved.spec.driver.agent_support().is_some())
        // Nor one that takes a password from 1Password, itself or through
        // what it attaches: no program may have it asked.
        .filter(|(saved, _)| !crate::connections::uses_onepassword(saved, all))
        .map(|(saved, name)| Agentable {
            id: saved.id.clone(),
            name,
            environment: saved.environment.named(Platform::Native),
            spec: crate::connections::target::bound(&saved.spec),
            password: saved.password,
            ssh_secret: saved.ssh_secret,
            password_command: saved.password_command.clone(),
            limits: Limits {
                rows: saved.agents.rows,
                timeout: Duration::from_secs(u64::from(saved.agents.timeout_secs)),
            },
            sources: Sources::person(saved.agents.tables.clone(), saved.agents.masked.clone()),
            attach: Vec::new(),
            proposals: None,
            writable: false,
            takes_proposals: saved.environment.takes_proposals(),
            target: target_digest(saved, all),
        })
        .collect()
}

/// The digest of what `saved` reaches among `all`, where that is known
/// whole.
fn target_digest(saved: &SavedConnection, all: &[SavedConnection]) -> Option<String> {
    let target = crate::connections::target::target(saved, all).ok()?;
    if !target.resolved() {
        return None;
    }
    let written = serde_json::to_string(&target).ok()?;
    Some(crate::util::sha256(written.as_bytes()))
}

/// How agents reach each of a Files connection's `attach`: the name SQL
/// calls it by, and what its agents' session attaches for it, or why that
/// leaves it out. `connections` are those agents may use ([`agentable`],
/// with the administrator's sources); `saved` is every saved connection.
///
/// One that can't be attached at all is not among them: deleted, of a
/// type that can't be attached, or one the Join section says can't be
/// ticked. The person's own open fails on it, and says why.
pub fn reaching(
    attach: &[Attach],
    connections: &[Agentable],
    saved: &[SavedConnection],
) -> Vec<(String, Result<AttachTo, LeftOut>)> {
    let joinable = crate::connections::join::joinable(saved);
    attach
        .iter()
        .filter_map(|each| {
            let id = ConnectionId(each.connection.clone());
            let row = joinable
                .iter()
                .find(|row| row.id == id && row.blocked.is_none())?;
            let reached = match connections.iter().find(|agentable| agentable.id == id) {
                None => Err(LeftOut::Off),
                Some(agentable) if agentable.sources.guards_anything() => Err(LeftOut::Guards),
                Some(agentable) => Ok(AttachTo {
                    name: each.name.clone(),
                    saved: Some(AttachSaved {
                        id,
                        environment: row.environment,
                        spec: agentable.spec.clone(),
                        password: agentable.password,
                        ssh_secret: agentable.ssh_secret,
                        password_command: agentable.password_command.clone(),
                        // Never offered: a program's open refuses the mode.
                        onepassword: None,
                    }),
                }),
            };
            Some((each.name.clone(), reached))
        })
        .collect()
}

/// Gives each Files connection among `connections` what its agents'
/// session attaches, by [`reaching`], and caps that session by the least
/// rows per answer and statement timeout of its own and of each one it
/// attaches: an agent reads no more of a connection through a Files
/// connection than it could directly, the administrator's caps included.
pub fn reach_attachments(connections: &mut [Agentable], saved: &[SavedConnection]) {
    let reachable = connections.to_vec();
    reach_attachments_within(connections, &reachable, saved);
}

/// [`reach_attachments`] for `connections` that attach of `reachable`
/// only: those programs may read whole ([`agentable`], Read), never one
/// that is Published, which [`reaching`] calls Off.
pub fn reach_attachments_within(
    connections: &mut [Agentable],
    reachable: &[Agentable],
    saved: &[SavedConnection],
) {
    let reached: Vec<(Vec<AttachTo>, Limits)> = connections
        .iter()
        .map(|files| match files.spec.driver {
            Driver::Files => {
                let attach: Vec<AttachTo> = reaching(&files.spec.attach, reachable, saved)
                    .into_iter()
                    .filter_map(|(_, reached)| reached.ok())
                    .collect();
                let limits = attach
                    .iter()
                    .filter_map(|to| {
                        let id = &to.saved.as_ref()?.id;
                        reachable.iter().find(|each| each.id == *id)
                    })
                    .fold(files.limits, |least, each| Limits {
                        rows: least.rows.min(each.limits.rows),
                        timeout: least.timeout.min(each.limits.timeout),
                    });
                (attach, limits)
            }
            Driver::Sqlite
            | Driver::Postgres
            | Driver::MySql
            | Driver::BigQuery
            | Driver::Redis
            | Driver::ClickHouse => (Vec::new(), files.limits),
        })
        .collect();
    for (files, (attach, limits)) in connections.iter_mut().zip(reached) {
        files.attach = attach;
        files.limits = limits;
    }
}

/// What an agent calls each of `saved`, in its order, Off or not, by the
/// rule [`agentable`] says.
pub fn agent_names(saved: &[SavedConnection]) -> Vec<String> {
    let called = |saved: &SavedConnection| match saved.environment.named(Platform::Native) {
        Some(environment) => format!("{} · {environment}", saved.name),
        None => saved.name.clone(),
    };
    let mut times: HashMap<String, usize> = HashMap::new();
    for saved in saved {
        *times.entry(called(saved)).or_default() += 1;
    }
    let shared = |saved: &SavedConnection| times[&called(saved)] > 1;
    let short: Vec<String> = saved
        .iter()
        .map(|saved| match shared(saved) {
            true => format!("{} ({})", called(saved), short_id(&saved.id, 8)),
            false => called(saved),
        })
        .collect();
    // A short id can make a name another connection already has: those
    // take their whole id.
    let names: Vec<String> = saved
        .iter()
        .enumerate()
        .map(|(index, saved)| {
            let taken = short
                .iter()
                .enumerate()
                .any(|(other, name)| other != index && *name == short[index]);
            match taken && shared(saved) {
                true => format!("{} ({})", called(saved), saved.id.0),
                false => short[index].clone(),
            }
        })
        .collect();
    names
}

/// The first `length` letters and digits of an id.
fn short_id(id: &ConnectionId, length: usize) -> String {
    id.0.chars()
        .filter(char::is_ascii_alphanumeric)
        .take(length)
        .collect()
}

/// What the backend is told of the server.
#[derive(Debug)]
pub enum AgentsCommand {
    /// Set the time the regular expiry task sees for this test's backend.
    #[cfg(any(test, feature = "testing"))]
    PinProposalExpiry(Instant),
    /// The connections agents may use, and the SSH host keys the user
    /// trusts. Sent whenever either changes. Kept while the server is off.
    Policy {
        connections: Vec<Agentable>,
        /// What programs may run published queries on ([`Offering`]).
        offered: Vec<Offering>,
        host_keys: HostKeys,
        /// The person's descriptions shared with programs, by the id of a
        /// connection among `connections` ([`tabletist_access::notes`]).
        notes: NotesById,
        /// The Redis connections programs may read keys of.
        redis: Vec<RedisServed>,
    },
    /// Starts the server, with its log at `log`, which keeps calls for
    /// `log_days` days, listening in `endpoint` for `tabletist mcp`
    /// (`AppDirs::agents_dir`). Without one nothing reaches it, which the
    /// tests of the gateway want. Answered with [`AgentsEvent::Started`] or
    /// [`AgentsEvent::Failed`].
    Start {
        log: PathBuf,
        log_days: u32,
        endpoint: Option<PathBuf>,
    },
    /// The log keeps calls for these days from now on.
    LogDays(u32),
    /// Whether the log may keep the values of a published run whose caller
    /// asked for its reference, encrypted ([`seal::CallSeal`]). Off until
    /// this says otherwise.
    KeepValues(bool),
    /// Stops one session, by its id: its calls answer that the server
    /// stopped them, and its agent is let go. Nothing where it is gone.
    StopSession(String),
    /// Reads a page of the log at `log`, whether the server runs or not:
    /// the calls that pass `filter`, from before the call `before` names.
    /// Answered with [`AgentsEvent::LogRead`], `asked` with it.
    ReadLog {
        log: PathBuf,
        filter: tabletist_access::LogFilter,
        before: Option<i64>,
        asked: u64,
    },
    /// Reads the investigations of the log at `log`, on `connection` or on
    /// every one, [`LOG_GROUPS`] at most. Answered with
    /// [`AgentsEvent::InvestigationsRead`], `asked` with it.
    ReadInvestigations {
        log: PathBuf,
        connection: Option<String>,
        asked: u64,
    },
    /// Whether the call of `reference` can be replayed now, by the log
    /// and by what programs are served: no database is opened. Answered
    /// with [`AgentsEvent::ReplayChecked`], `asked` with it.
    ReplayCheck {
        kept: replay::Kept,
        reference: tabletist_access::Reference,
        asked: u64,
    },
    /// Runs the call of `reference` again, for the person who pressed Run:
    /// as programs may read now, and held to where it was answered. The
    /// window sends the reference alone. Answered with
    /// [`AgentsEvent::Replayed`], `asked` with it.
    Replay {
        kept: replay::Kept,
        reference: tabletist_access::Reference,
        asked: u64,
    },
    /// Cancels the [`AgentsCommand::Replay`] that `asked`, at its
    /// database. Nothing where it has ended.
    CancelReplay { asked: u64 },
    /// Tells the person an agent connected, where the desktop takes a
    /// notification (Linux). Its Review is [`AgentsEvent::Reviewed`].
    Notify { summary: String, body: String },
    /// The person opened the review of a pending proposal. Answered with
    /// [`AgentsEvent::ProposalReview`].
    ReviewProposal(tabletist_access::proposals::ProposalId),
    /// The person approved, in the app, the plan of `id` whose digest
    /// they were shown. No request a program sends becomes this. Answered
    /// with [`AgentsEvent::ProposalAnswered`].
    ApproveProposal {
        id: tabletist_access::proposals::ProposalId,
        digest: String,
    },
    /// The person rejected the proposal whose plan's digest they were
    /// shown. Answered with [`AgentsEvent::ProposalAnswered`].
    RejectProposal {
        id: tabletist_access::proposals::ProposalId,
        digest: String,
    },
    /// Stops it: every session ends, and the connections are closed.
    /// Answered with [`AgentsEvent::Stopped`].
    Stop,
    /// Runs the command line's doctor as an agent would, asking the app
    /// at `endpoint` where it is given; `on` is whether the app's switch
    /// is. Answered with [`AgentsEvent::CliTested`], which carries `asked`.
    TestCli {
        endpoint: Option<PathBuf>,
        on: bool,
        asked: u64,
    },
    /// About the background service, where one runs or is to.
    #[cfg(any(unix, windows))]
    Service(beside::ServiceCommand),
}

/// What the backend tells of the server.
#[derive(Debug, Clone, PartialEq)]
pub enum AgentsEvent {
    /// It runs. `kept_aside` is where a log that could not be read was put.
    Started {
        kept_aside: Option<PathBuf>,
    },
    /// It could not start: its log could not be opened, or it could not
    /// listen. Why, for the person.
    Failed(String),
    Stopped,
    /// The sessions that are open, the oldest first: said whenever one
    /// opens or ends, names its agent, or makes a call. None is said after
    /// [`AgentsEvent::Stopped`].
    Sessions(Vec<tabletist_access::SessionInfo>),
    /// A call ended, and is in the log.
    Called(tabletist_access::Call),
    /// A page of the log, for the [`AgentsCommand::ReadLog`] that `asked`;
    /// or why it could not be read.
    LogRead {
        asked: u64,
        page: Result<tabletist_access::Page, String>,
    },
    /// The investigations, for the [`AgentsCommand::ReadInvestigations`]
    /// that `asked`; or why the log could not be read.
    InvestigationsRead {
        asked: u64,
        groups: Result<tabletist_access::Groups, String>,
    },
    /// What the [`AgentsCommand::ReplayCheck`] that `asked` found.
    ReplayChecked {
        asked: u64,
        checked: replay::Checked,
    },
    /// What the [`AgentsCommand::Replay`] that `asked` came to, and
    /// whether the log could take it.
    Replayed {
        asked: u64,
        result: Result<replay::Answer, replay::NotReplayed>,
        logged: bool,
    },
    /// The person clicked Review on a notification.
    Reviewed,
    /// What the [`AgentsCommand::TestCli`] that `asked` found.
    CliTested {
        tested: CliTested,
        asked: u64,
    },
    /// Every proposal kept, the newest first: said at the backend's start
    /// and after each step of any one's life.
    Proposals(Vec<crate::proposals::review::Card>),
    /// The review of `id`; `None` where it is no longer pending.
    ProposalReview {
        id: tabletist_access::proposals::ProposalId,
        review: Option<Box<crate::proposals::review::Review>>,
    },
    /// What came of the person's approval or rejection of `id`.
    ProposalAnswered {
        id: tabletist_access::proposals::ProposalId,
        answer: Answered,
    },
    /// Who serves programs now, where it is not this window or no longer
    /// another.
    Service(crate::supervision::Supervision),
    /// Everything the background service says, as it is now: what was
    /// known before is replaced. The calls are those not told yet, the
    /// oldest first, each with whether this window keeps it in the history.
    Snapshot {
        sessions: Vec<tabletist_access::SessionInfo>,
        proposals: Vec<crate::proposals::review::Card>,
        calls: Vec<(tabletist_access::Call, bool)>,
    },
    /// The link to the background service ended: its sessions are known no
    /// more, nor what waits there, and a write it had begun may have been
    /// saved or not.
    LinkOver,
    /// Another window tells the person of this, and keeps it in the
    /// history: it is shown here and no more.
    Quiet(Box<AgentsEvent>),
    /// What the check that `asked` found, and where the person had the
    /// system ask them first, whether the keyring was read then.
    #[cfg(any(unix, windows))]
    Readiness {
        asked: u64,
        given: Option<bool>,
        checked: crate::service::readiness::Checked,
    },
    /// What the [`beside::ServiceCommand::Login`] that `asked` found, or why
    /// its change was not made.
    #[cfg(any(unix, windows))]
    Login {
        asked: u64,
        result: Result<crate::startup::login::Seen, crate::startup::login::Undone>,
    },
    /// The person is told of this once.
    #[cfg(any(unix, windows))]
    ServiceSaid(beside::ServiceSaid),
}

/// What the person's answer to a proposal came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answered {
    /// Approved: its write goes on.
    Approved,
    Rejected,
    /// Not taken, and why.
    NotTaken(super::proposals::NotApproved),
    /// An approval was sent to the background service, and the link ended
    /// before its answer: the change may have been written. It is not sent
    /// again.
    Unknown,
}

/// How many calls a page of the log holds.
pub const LOG_PAGE: u32 = 200;

/// The most investigations the Log view lists.
pub const LOG_GROUPS: u32 = 100;

/// How long a connection an agent used is kept open with nothing to do.
const IDLE: Duration = Duration::from_secs(10 * 60);

/// How often the server's chores are done: closing what is idle, and,
/// every [`RETENTION_EVERY`], forgetting old calls.
const CHORES_EVERY: Duration = Duration::from_secs(60);

/// How often the log forgets what is older than it keeps.
const RETENTION_EVERY: Duration = Duration::from_secs(6 * 60 * 60);

/// How long opening a connection for an agent may take, its read of the
/// keyring and an SSH tunnel's among it. Each password command it runs has
/// its own time on top ([`open_time`]).
const CONNECT_TIME: Duration = Duration::from_secs(20);

/// Where what the server says goes: the window's events, or, in a service
/// with no window, whoever is attached to it. Never waits.
pub(crate) trait Tell: Clone + Send + Sync + 'static {
    fn tell(&self, event: AgentsEvent);
}

impl Tell for Outbox {
    fn tell(&self, event: AgentsEvent) {
        self.emit(super::Event::Agents(event));
    }
}

/// The server in the backend, while it runs.
pub(super) struct Running {
    server: tabletist_access::Service<AppGateway>,
    chores: tokio::task::JoinHandle<()>,
    /// Tells the app of the sessions as they change.
    watching: tokio::task::JoinHandle<()>,
    /// Tells the app of each call as it ends.
    telling: tokio::task::JoinHandle<()>,
    #[cfg(any(unix, windows))]
    listening: Option<listen::Listening>,
}

/// The server's part of the worker: the gateway, whatever the server is
/// doing, and the server while it runs.
pub(super) struct Agents {
    gateway: AppGateway,
    running: Arc<Mutex<Option<Running>>>,
    /// Counted up by each start and stop, so that a start whose log is
    /// still opening when a stop comes runs nothing, and says nothing.
    turn: Arc<Mutex<u64>>,
    /// Held by a start from the opening of its log to its end: two starts
    /// must not open the one file at once.
    starting: Arc<tokio::sync::Mutex<()>>,
    /// The days the log keeps a call, which its chores read each time.
    log_days: Arc<AtomicU32>,
    /// Whether a published run's values may be kept, which the log's seal
    /// reads each time, and the log holds as it commits them.
    keep_values: tabletist_access::tracked::Consent,
    keyring: Keyring,
    /// The cancel of each replay that runs, by its `asked`.
    replaying: Arc<Mutex<HashMap<u64, CancellationToken>>>,
    /// Tells the app of proposals as they change, from the first command.
    proposals_told: Option<tokio::task::JoinHandle<()>>,
    /// Whether another serves programs, and the way to it.
    #[cfg(any(unix, windows))]
    beside: beside::Beside,
}

impl Agents {
    /// Takes the window's place beside a service, on the runtime.
    #[cfg(any(unix, windows))]
    pub fn begin(&mut self, beginning: beside::Beginning, outbox: &impl Tell) {
        self.beside.begin(beginning, outbox);
    }

    pub fn new(keyring: Keyring) -> Self {
        Self {
            gateway: AppGateway::new(keyring.clone()),
            keyring,
            keep_values: Default::default(),
            running: Arc::default(),
            turn: Arc::default(),
            starting: Arc::default(),
            log_days: Arc::default(),
            replaying: Arc::default(),
            proposals_told: None,
            #[cfg(any(unix, windows))]
            beside: beside::Beside::default(),
        }
    }

    fn replays(&self, kept: replay::Kept) -> replay::Replays {
        let running = Arc::clone(&self.running);
        #[cfg(any(unix, windows))]
        let embedded = self.beside.embedded();
        #[cfg(not(any(unix, windows)))]
        let embedded = true;
        replay::Replays {
            seal: Arc::new(seal::CallSeal::new(
                self.keyring.clone(),
                kept.log.parent().unwrap_or(&kept.log),
                self.keep_values.clone(),
            )),
            kept,
            gateway: self.gateway.clone(),
            serves: Arc::new(move || {
                let running = lock(&running);
                running.as_ref().map(|running| running.server.clone())
            }),
            unserved: match embedded {
                true => replay::Unavailable::AccessOff,
                false => replay::Unavailable::NotServed,
            },
        }
    }

    /// What `command` has to wait for, before it and any after it is handled.
    /// Whether values may be kept changes here: a commit of some that is
    /// under way ends first, and none after it is by the consent from before.
    pub async fn before(&self, command: &AgentsCommand) {
        if let AgentsCommand::KeepValues(keep) = command {
            self.keep_values.set(*keep).await;
        }
    }

    /// Handles `command`, once [`Agents::before`] is done.
    pub fn handle(&mut self, command: AgentsCommand, outbox: &impl Tell) {
        #[cfg(any(unix, windows))]
        if let AgentsCommand::Service(beside::ServiceCommand::Check { dirs, asks, asked }) = command
        {
            beside::check((dirs, self.keyring.clone()), asks, asked, outbox);
            return;
        }
        #[cfg(any(unix, windows))]
        let Some(command) = self.beside.handle(command, outbox) else {
            return;
        };
        if self.proposals_told.is_none() {
            let actor = self.gateway.proposals().clone();
            // The worker made the actor off the runtime: its expiry keeps
            // time from the first command, on it.
            actor.keep_time();
            self.proposals_told = Some(tokio::spawn(tell_proposals(actor, outbox.clone())));
        }
        match command {
            #[cfg(any(test, feature = "testing"))]
            AgentsCommand::PinProposalExpiry(now) => self.gateway.proposals().pin_expiry(now),
            #[cfg(any(unix, windows))]
            AgentsCommand::Service(_) => {}
            AgentsCommand::ReviewProposal(id) => {
                let review = self.gateway.proposals().review_of(&id).map(Box::new);
                outbox.tell(AgentsEvent::ProposalReview { id, review });
            }
            AgentsCommand::ApproveProposal { id, digest } => {
                let answer = match self.gateway.approve_proposal(&id, &digest) {
                    Ok(()) => Answered::Approved,
                    Err(why) => Answered::NotTaken(why),
                };
                outbox.tell(AgentsEvent::ProposalAnswered { id, answer });
            }
            AgentsCommand::RejectProposal { id, digest } => {
                let answer = match self.gateway.proposals().reject(&id, &digest) {
                    Ok(()) => Answered::Rejected,
                    Err(why) => Answered::NotTaken(why),
                };
                outbox.tell(AgentsEvent::ProposalAnswered { id, answer });
            }
            AgentsCommand::Policy {
                connections,
                offered,
                host_keys,
                notes,
                redis,
            } => {
                // First: a grant of keys taken away waits for nothing else.
                self.gateway.set_redis(redis, &host_keys);
                self.gateway
                    .set_policies_noted(connections, offered, host_keys, notes);
            }
            AgentsCommand::LogDays(days) => {
                self.log_days
                    .store(days, std::sync::atomic::Ordering::SeqCst);
            }
            // Done by [`Agents::before`].
            AgentsCommand::KeepValues(_) => {}
            AgentsCommand::ReadLog {
                log,
                filter,
                before,
                asked,
            } => {
                let outbox = outbox.clone();
                tokio::spawn(async move {
                    let page = read_log(log, filter, before).await;
                    outbox.tell(AgentsEvent::LogRead { asked, page });
                });
            }
            AgentsCommand::ReadInvestigations {
                log,
                connection,
                asked,
            } => {
                let outbox = outbox.clone();
                tokio::spawn(async move {
                    let groups = read_investigations(log, connection).await;
                    outbox.tell(AgentsEvent::InvestigationsRead { asked, groups });
                });
            }
            AgentsCommand::ReplayCheck {
                kept,
                reference,
                asked,
            } => {
                let (replays, outbox) = (self.replays(kept), outbox.clone());
                tokio::spawn(async move {
                    let checked = replays.check(&reference).await;
                    outbox.tell(AgentsEvent::ReplayChecked { asked, checked });
                });
            }
            AgentsCommand::Replay {
                kept,
                reference,
                asked,
            } => {
                let (replays, outbox) = (self.replays(kept), outbox.clone());
                let cancel = CancellationToken::new();
                let replaying = Arc::clone(&self.replaying);
                lock(&replaying).insert(asked, cancel.clone());
                tokio::spawn(async move {
                    // Boxed: a call's future is deep.
                    let (result, logged) = Box::pin(replays.run(&reference, &cancel)).await;
                    lock(&replaying).remove(&asked);
                    outbox.tell(AgentsEvent::Replayed {
                        asked,
                        result,
                        logged,
                    });
                });
            }
            AgentsCommand::CancelReplay { asked } => {
                if let Some(cancel) = lock(&self.replaying).get(&asked) {
                    cancel.cancel();
                }
            }
            AgentsCommand::Notify { summary, body } => {
                #[cfg(target_os = "linux")]
                tokio::spawn(notify::notify(summary, body, outbox.clone()));
                #[cfg(not(target_os = "linux"))]
                let _ = (summary, body);
            }
            AgentsCommand::TestCli {
                endpoint,
                on,
                asked,
            } => {
                let outbox = outbox.clone();
                tokio::spawn(async move {
                    // Looks at the disk, the first time.
                    let program =
                        tokio::task::spawn_blocking(|| crate::endpoint::command_line().run.clone())
                            .await;
                    let tested = match program {
                        Ok(program) => test_cli::test(program, endpoint, on).await,
                        Err(_) => CliTested::NotFound,
                    };
                    outbox.tell(AgentsEvent::CliTested { tested, asked });
                });
            }
            AgentsCommand::StopSession(id) => {
                if let Some(running) = lock(&self.running).as_ref()
                    && running.server.stop_session(&id)
                {
                    log::info!("a session of an agent was stopped");
                }
            }
            AgentsCommand::Start {
                log,
                log_days,
                endpoint,
            } => {
                self.log_days
                    .store(log_days, std::sync::atomic::Ordering::SeqCst);
                let log_days = Arc::clone(&self.log_days);
                let turn = {
                    let mut turn = lock(&self.turn);
                    *turn += 1;
                    *turn
                };
                let gateway = self.gateway.clone();
                // The log stands in the state directory, which its key is
                // named by.
                let sealer = Arc::new(seal::CallSeal::new(
                    self.keyring.clone(),
                    log.parent().unwrap_or(&log),
                    self.keep_values.clone(),
                ));
                let running = Arc::clone(&self.running);
                let current = Arc::clone(&self.turn);
                let starting = Arc::clone(&self.starting);
                let outbox = outbox.clone();
                tokio::spawn(async move {
                    let _starting = starting.lock().await;
                    let overtaken = || *lock(&current) != turn;
                    if overtaken() {
                        return;
                    }
                    // Before the log: another Tabletist's server has it open,
                    // and one of another version would set it aside.
                    let asked = endpoint.clone();
                    let idle = lock(&running).is_none();
                    // Off the runtime: a lock found held is waited on.
                    if idle
                        && tokio::task::spawn_blocking(move || {
                            asked.as_deref().is_some_and(served_by_another)
                        })
                        .await
                        .unwrap_or(true)
                    {
                        // A stop or a later start came while it waited:
                        // theirs is the last word.
                        if overtaken() {
                            return;
                        }
                        log::error!(
                            "the access service did not start: another Tabletist serves programmatic access"
                        );
                        let said = crate::endpoint::ANOTHER_SERVES.to_owned();
                        outbox.tell(AgentsEvent::Failed(said));
                        return;
                    }
                    let opened = tokio::task::spawn_blocking(move || Log::open(&log)).await;
                    let failed = match opened {
                        Ok(Ok(opened)) => Ok(opened),
                        Ok(Err(error)) => Err(error.to_string()),
                        // The open panicked on the blocking pool. It is
                        // answered all the same: whoever started waits for
                        // a word.
                        Err(_) => Err("opening it failed".to_owned()),
                    };
                    let opened = match failed {
                        Ok(opened) => opened,
                        Err(error) => {
                            log::error!("the access service did not start: {error}");
                            // A stop or a later start came meanwhile: theirs
                            // is the last word.
                            if !overtaken() {
                                let said = format!(
                                    "the log of agents' calls could not be opened: {error}"
                                );
                                outbox.tell(AgentsEvent::Failed(said));
                            }
                            return;
                        }
                    };
                    let server = tabletist_access::Service::with_sealer(
                        gateway.clone(),
                        opened.log.clone(),
                        env!("CARGO_PKG_VERSION"),
                        sealer,
                    );
                    // The server before it lets its endpoint go first. Until
                    // this one listens nothing is served: proposals are
                    // revoked, and none approved, before the old listener
                    // stops, and stay so if this start fails from here on.
                    {
                        let mut running = lock(&running);
                        // A stop came while the log was opening.
                        if overtaken() {
                            return;
                        }
                        if let Some(before) = running.take() {
                            gateway.set_serving(false);
                            gateway.proposals().set_log(None);
                            before.stop();
                            gateway.close_all();
                        }
                    }
                    // Its lock is taken off the runtime, nothing held: one
                    // let go a moment ago may be held for a moment still
                    // by a process being started (`crate::ownership::LOCK_GRACE`).
                    let dir = endpoint.clone();
                    let locked = tokio::task::spawn_blocking(move || locking(dir.as_deref()))
                        .await
                        .unwrap_or_else(|_| Err("taking the folder's lock failed".to_owned()));
                    let mut running = lock(&running);
                    // A stop, or a later start, came meanwhile: the lock
                    // goes with this start.
                    if overtaken() {
                        server.stop();
                        return;
                    }
                    let locked = match locked {
                        Ok(locked) => locked,
                        Err(error) => {
                            log::error!("the access service did not start: {error}");
                            server.stop();
                            outbox.tell(AgentsEvent::Failed(error));
                            return;
                        }
                    };
                    // Before it listens: no session opens unseen, and no
                    // call ends untold.
                    let changes = server.changes();
                    let calls = server.calls();
                    let listening = match listening(endpoint.as_deref(), locked, &server) {
                        Ok(listening) => listening,
                        Err(error) => {
                            log::error!("the access service did not start: {error}");
                            server.stop();
                            outbox.tell(AgentsEvent::Failed(error));
                            return;
                        }
                    };
                    #[cfg(not(any(unix, windows)))]
                    let () = listening;
                    gateway.proposals().set_log(Some(opened.log.clone()));
                    gateway.set_serving(true);
                    let chores = tokio::spawn(chores(opened.log, gateway, log_days));
                    let watching = tokio::spawn(sessions(server.clone(), changes, outbox.clone()));
                    let telling = tokio::spawn(called(calls, outbox.clone()));
                    *running = Some(Running {
                        server,
                        chores,
                        watching,
                        telling,
                        #[cfg(any(unix, windows))]
                        listening,
                    });
                    log::info!("the access service started");
                    // Said under the lock a stop takes, so that no Stopped
                    // is said before it.
                    outbox.tell(AgentsEvent::Started {
                        kept_aside: opened.kept_aside,
                    });
                });
            }
            AgentsCommand::Stop => {
                if self.stop(outbox) {
                    log::info!("the access service stopped");
                }
            }
        }
    }

    /// Stops the server, and calls off a start that is under way: whether
    /// one ran. It is answered either way, whoever stopped waits for a word.
    fn stop(&mut self, outbox: &impl Tell) -> bool {
        *lock(&self.turn) += 1;
        let mut running = lock(&self.running);
        // Revoked before the listener stops: no proposal is approved
        // meanwhile.
        self.gateway.set_serving(false);
        self.gateway.proposals().set_log(None);
        let ran = running.take();
        let stopped = ran.is_some();
        if let Some(ran) = ran {
            ran.stop();
        }
        self.gateway.close_all();
        outbox.tell(AgentsEvent::Stopped);
        stopped
    }
}

impl Running {
    /// Stops the server, then the endpoint, whose socket and key go with
    /// it.
    fn stop(self) {
        self.server.stop();
        self.chores.abort();
        self.watching.abort();
        self.telling.abort();
        #[cfg(any(unix, windows))]
        drop(self.listening);
    }
}

/// Listens in `endpoint` for `server`, where there is one.
#[cfg(any(unix, windows))]
fn listening(
    endpoint: Option<&std::path::Path>,
    owner: Option<Owner>,
    server: &tabletist_access::Service<AppGateway>,
) -> Result<Option<listen::Listening>, String> {
    match (endpoint, owner) {
        // Kept by what listens alone: an embedded server owns the
        // directory while it listens, and another may once it stops.
        (Some(_), Some(owner)) => listen::listen_owned(Arc::new(owner), server.clone()).map(Some),
        (None, None) => Ok(None),
        (Some(_), None) | (None, Some(_)) => Err("the folder's lock was not taken".to_owned()),
    }
}

/// The owner of `endpoint`, where there is one. Blocks: see
/// [`Owner::take`].
#[cfg(any(unix, windows))]
fn locking(endpoint: Option<&std::path::Path>) -> Result<Option<Owner>, String> {
    endpoint.map(Owner::take).transpose()
}

/// Nothing to lock here (`endpoint::AVAILABLE`).
#[cfg(not(any(unix, windows)))]
fn locking(_endpoint: Option<&std::path::Path>) -> Result<(), String> {
    Ok(())
}

/// Whether another Tabletist serves agents in `dir`.
#[cfg(any(unix, windows))]
fn served_by_another(dir: &std::path::Path) -> bool {
    Owner::is_another(dir)
}

/// Nothing serves agents here (`endpoint::AVAILABLE`).
#[cfg(not(any(unix, windows)))]
fn served_by_another(_dir: &std::path::Path) -> bool {
    false
}

/// Nothing listens here (`endpoint::AVAILABLE`).
#[cfg(not(any(unix, windows)))]
fn listening(
    endpoint: Option<&std::path::Path>,
    _locked: (),
    _server: &tabletist_access::Service<AppGateway>,
) -> Result<(), String> {
    match endpoint {
        Some(_) => Err("agents cannot reach Tabletist on this system".into()),
        None => Ok(()),
    }
}

/// Whether programs may propose changes on `agentable` as the policy
/// serves it: granted, in an environment that takes proposals, writable,
/// of an engine that takes them. What a proposal is checked against
/// first; the grant's tables and operations come after.
fn proposes(agentable: &Agentable) -> bool {
    agentable.proposals.is_some()
        && agentable.takes_proposals
        && match agentable.spec.driver {
            Driver::Sqlite | Driver::Postgres | Driver::MySql => agentable.writable,
            Driver::BigQuery | Driver::Redis | Driver::Files | Driver::ClickHouse => false,
        }
}

/// Tells the app of every proposal kept, now and after each step of any
/// one's life, for as long as the backend runs.
pub(crate) async fn tell_proposals(actor: super::proposals::Actor, outbox: impl Tell) {
    let mut changes = actor.changes();
    // None at the start is what the app knows already: nothing is said
    // until there is something, and from then on each change.
    let mut told = false;
    loop {
        changes.mark_unchanged();
        let cards = actor.cards();
        if told || !cards.is_empty() {
            told = true;
            outbox.tell(AgentsEvent::Proposals(cards));
        }
        if changes.changed().await.is_err() {
            return;
        }
    }
}

/// Tells the app of the server's sessions as it starts, and each time they
/// change, until the server stops.
async fn sessions(
    server: tabletist_access::Service<AppGateway>,
    mut changes: tokio::sync::watch::Receiver<()>,
    outbox: impl Tell,
) {
    loop {
        changes.mark_unchanged();
        let open = server.open_sessions();
        outbox.tell(AgentsEvent::Sessions(open));
        if changes.changed().await.is_err() {
            return;
        }
    }
}

/// A page of the log at `log`, opened to read: nothing is made or set
/// aside. No log yet is an empty one.
pub(crate) async fn read_log(
    log: PathBuf,
    filter: tabletist_access::LogFilter,
    before: Option<i64>,
) -> Result<tabletist_access::Page, String> {
    let opened = tokio::task::spawn_blocking(move || Log::open_to_read(&log))
        .await
        .map_err(|_| "opening it failed".to_owned())?
        .map_err(|error| error.to_string())?;
    match opened {
        Some(log) => log
            .page(filter, before, LOG_PAGE)
            .await
            .map_err(|error| error.to_string()),
        None => Ok(tabletist_access::Page::default()),
    }
}

/// The investigations of the log at `log`, opened to read as
/// [`read_log`]'s is.
async fn read_investigations(
    log: PathBuf,
    connection: Option<String>,
) -> Result<tabletist_access::Groups, String> {
    let opened = tokio::task::spawn_blocking(move || Log::open_to_read(&log))
        .await
        .map_err(|_| "opening it failed".to_owned())?
        .map_err(|error| error.to_string())?;
    match opened {
        Some(log) => log
            .investigations(connection, LOG_GROUPS)
            .await
            .map_err(|error| error.to_string()),
        None => Ok(tabletist_access::Groups::default()),
    }
}

/// How an export of the log is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogFormat {
    Csv,
    JsonLines,
}

impl LogFormat {
    /// By the ending of the name chosen: JSON Lines for `.jsonl` (or
    /// `.ndjson`), in any case, else CSV.
    pub fn of(path: &std::path::Path) -> Self {
        let ending = path
            .extension()
            .and_then(|ending| ending.to_str())
            .map(str::to_ascii_lowercase);
        match ending.as_deref() {
            Some("jsonl" | "ndjson") => Self::JsonLines,
            _ => Self::Csv,
        }
    }
}

/// How many calls an export reads of the log at a time: each read is
/// short, so the server's writes of the calls that end meanwhile are never
/// kept waiting for long.
const EXPORT_PAGE: u32 = 1000;

/// The calls of the log at `file` that pass `filter`, every one of them,
/// written to `to` as its name's ending says, the newest first as the view
/// lists them. Read a page at a time and written as they are read: a long
/// log is never held whole. No log yet is a log of no calls.
pub(super) async fn export_log(
    file: PathBuf,
    filter: tabletist_access::LogFilter,
    to: PathBuf,
) -> Result<(), String> {
    let opened = tokio::task::spawn_blocking(move || Log::open_to_read(&file))
        .await
        .map_err(|_| "opening the log failed".to_owned())?
        .map_err(|error| error.to_string())?;
    let format = LogFormat::of(&to);
    let runtime = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || {
        crate::util::write_atomic_with(&to, |out| {
            use std::io::Write;
            if format == LogFormat::Csv {
                out.write_all(csv_head().as_bytes())?;
            }
            let Some(log) = opened else {
                return Ok(());
            };
            let mut before = None;
            loop {
                let page = runtime
                    .block_on(log.page(filter.clone(), before, EXPORT_PAGE))
                    .map_err(std::io::Error::other)?;
                out.write_all(exported(&page.calls, format).as_bytes())?;
                match (page.more, page.calls.last()) {
                    (true, Some(last)) => before = Some(last.id),
                    _ => return Ok(()),
                }
            }
        })
    })
    .await
    .map_err(|_| "writing the file failed".to_owned())?
    .map_err(|error| error.to_string())
}

/// A field of an exported call: text, a number, or nothing.
enum Field<'a> {
    Text(Option<&'a str>),
    Number(Option<i64>),
}

/// The fields an export holds of each call, by name, in order: every one
/// the log keeps, its moment also as RFC 3339 in UTC where it can be one.
fn fields<'a>(
    entry: &'a tabletist_access::Entry,
    at: Option<&'a str>,
) -> [(&'static str, Field<'a>); 24] {
    use Field::{Number, Text};
    [
        ("at", Text(at)),
        ("at_ms", Number(Some(entry.at_ms))),
        ("session", Text(Some(&entry.session))),
        ("agent", Text(Some(&entry.agent))),
        ("project", Text(entry.project.as_deref())),
        ("transport", Text(Some(&entry.transport))),
        ("connection_id", Text(entry.connection_id.as_deref())),
        ("connection", Text(entry.connection.as_deref())),
        ("tool", Text(Some(&entry.tool))),
        ("sql", Text(entry.sql.as_deref())),
        ("params", Text(entry.params.as_deref())),
        ("request", Text(entry.request.as_deref())),
        ("result", Text(Some(&entry.result))),
        ("code", Text(entry.code.as_deref())),
        ("message", Text(entry.message.as_deref())),
        ("ran_as", Text(entry.ran_as.as_deref())),
        ("rows", Number(entry.rows)),
        ("matched", Number(entry.matched)),
        ("columns", Number(entry.columns)),
        ("bytes", Number(entry.bytes)),
        ("masked", Text(entry.masked.as_deref())),
        ("took_ms", Number(entry.took_ms)),
        // At the end, after the fields every export had. What a replay
        // needs is never here.
        ("reference", Text(entry.tracking.reference.as_deref())),
        (
            "investigation",
            Text(entry.tracking.investigation.as_deref()),
        ),
    ]
}

/// The line of the fields' names a CSV export starts with.
fn csv_head() -> String {
    let names: Vec<&str> = fields(&tabletist_access::Entry::default(), None)
        .iter()
        .map(|(name, _)| *name)
        .collect();
    format!("{}\r\n", names.join(","))
}

/// `calls` as lines of an export of `format`, each line ended: CSV (RFC
/// 4180: a field with a comma, a quote or a line break quoted, its quotes
/// doubled, lines ended with CR LF, nothing for a field the call has not;
/// [`csv_head`] goes first), or JSON Lines, an object a line, its keys in
/// the fields' order, `null` for nothing. A value is written as the log
/// keeps it: `params` and `masked` are the log's JSON, as text.
pub(crate) fn exported(calls: &[tabletist_access::Logged], format: LogFormat) -> String {
    let moment = |at_ms: i64| {
        jiff::Timestamp::from_millisecond(at_ms)
            .ok()
            .map(|at| at.to_string())
    };
    let mut out = String::new();
    for logged in calls {
        let at = moment(logged.entry.at_ms);
        let fields = fields(&logged.entry, at.as_deref());
        match format {
            LogFormat::Csv => {
                let cell = |text: &str| match text.contains([',', '"', '\n', '\r']) {
                    true => format!("\"{}\"", text.replace('"', "\"\"")),
                    false => text.to_owned(),
                };
                let cells: Vec<String> = fields
                    .into_iter()
                    .map(|(_, field)| match field {
                        Field::Text(text) => text.map(cell).unwrap_or_default(),
                        Field::Number(number) => {
                            number.map(|number| number.to_string()).unwrap_or_default()
                        }
                    })
                    .collect();
                out.push_str(&cells.join(","));
                out.push_str("\r\n");
            }
            LogFormat::JsonLines => {
                let pairs: Vec<String> = fields
                    .into_iter()
                    .map(|(name, field)| {
                        let value = match field {
                            Field::Text(text) => text.map_or(serde_json::Value::Null, |text| {
                                serde_json::Value::String(text.to_owned())
                            }),
                            Field::Number(number) => {
                                number.map_or(serde_json::Value::Null, serde_json::Value::from)
                            }
                        };
                        format!("{}:{value}", serde_json::Value::String(name.to_owned()))
                    })
                    .collect();
                out.push('{');
                out.push_str(&pairs.join(","));
                out.push_str("}\n");
            }
        }
    }
    out
}

/// Tells the app of each call as it ends, until the server stops. One
/// that falls behind misses the oldest: the log has them all.
async fn called(
    mut calls: tokio::sync::broadcast::Receiver<tabletist_access::Call>,
    outbox: impl Tell,
) {
    use tokio::sync::broadcast::error::RecvError;
    loop {
        match calls.recv().await {
            Ok(call) => outbox.tell(AgentsEvent::Called(call)),
            Err(RecvError::Lagged(_)) => {}
            Err(RecvError::Closed) => return,
        }
    }
}

/// What the server does from time to time while it runs: closes the
/// connections no agent has used for a while, and forgets calls older than
/// the log keeps. The first time as it starts.
async fn chores(log: Log, gateway: AppGateway, log_days: Arc<AtomicU32>) {
    let mut forgot: Option<Instant> = None;
    loop {
        if forgot.is_none_or(|at| at.elapsed() >= RETENTION_EVERY) {
            let days = log_days.load(std::sync::atomic::Ordering::SeqCst).max(1);
            let keep = Duration::from_secs(u64::from(days) * 24 * 60 * 60);
            let before = SystemTime::now()
                .checked_sub(keep)
                .and_then(|before| before.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |before| {
                    i64::try_from(before.as_millis()).unwrap_or(i64::MAX)
                });
            match log.forget_before(before).await {
                Ok(0) => {}
                Ok(gone) => log::info!("the agents' log forgot {gone} calls"),
                Err(error) => log::warn!("the agents' log could not forget old calls: {error}"),
            }
            forgot = Some(Instant::now());
        }
        gateway.close_idle(IDLE);
        tokio::time::sleep(CHORES_EVERY).await;
    }
}

/// The gateway of the app's MCP server: the saved connections an agent
/// may use, and a session of its own for each. A clone is the same gateway.
#[derive(Clone)]
pub struct AppGateway {
    inner: Arc<Inner>,
}

struct Inner {
    keyring: Keyring,
    policy: Mutex<Policy>,
    /// A connection's turn, and its session while it is open. A turn is
    /// never taken out of the map: a call that holds it, or waits for it,
    /// would then be beside a call that took a new one.
    turns: Mutex<HashMap<ConnectionId, Arc<tokio::sync::Mutex<Option<Open>>>>>,
    /// Counted up by [`AppGateway::close_all`]: a session opened before it
    /// is closed when its call lets it go.
    epoch: std::sync::atomic::AtomicU64,
    /// The calls that hold a connection's session now, by what each opened
    /// it as, and the publication it runs where it runs one: cancelled
    /// when the policy takes the connection or the publication away or
    /// changes it, so that a revoked call does not run on.
    holding: Mutex<HashMap<ConnectionId, Holding>>,
    /// Each offered publication's statement, by its token, and whether it
    /// passed the checks it is offered on: parsed once, off the app's
    /// interface, and again only where the statement differs.
    checked: Mutex<HashMap<String, (Checked, bool)>>,
    /// Every proposed change, and its writes.
    proposals: super::proposals::Actor,
    /// The Redis connections programs may read keys of: a policy, turns
    /// and sessions of their own.
    keys: Keys,
    /// What each call passes first, in a service with no window.
    #[cfg(any(unix, windows))]
    gate: std::sync::OnceLock<gate::Gate>,
}

use tabletist_runtime::checked::Checked;

/// Whether a session opened as `was` opens as `now` does: every part of
/// them but the limits, which no connection is opened with (each read is
/// given its own).
fn opens_alike(was: &Agentable, now: &Agentable) -> bool {
    let was = Agentable {
        limits: now.limits,
        ..was.clone()
    };
    was == *now
}

/// A call that holds a connection's session.
struct Holding {
    opened_for: Agentable,
    publication: Option<String>,
    revoked: CancellationToken,
}

impl Inner {
    fn epoch(&self) -> u64 {
        self.epoch.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Whether a session opened for `opened_for` in `epoch` may be kept for
    /// the next call: the connection is still that, and nothing closed
    /// every session since.
    fn keeps(&self, opened_for: &Agentable, epoch: u64) -> bool {
        epoch == self.epoch() && lock(&self.policy).serves(opened_for)
    }
}

#[derive(Default)]
struct Policy {
    connections: Vec<Agentable>,
    offered: Vec<Offering>,
    host_keys: HostKeys,
    notes: NotesById,
}

/// The person's descriptions shared with programs, by connection id.
pub type NotesById =
    std::collections::BTreeMap<String, std::sync::Arc<tabletist_access::notes::Notes>>;

impl Policy {
    /// What a call opens on `id`: the connection as it is served, or
    /// where it runs `publication`, the connection as that run opens it.
    fn opens(&self, id: &str, publication: Option<&str>) -> Option<Agentable> {
        match publication {
            None => self
                .connections
                .iter()
                .find(|agentable| agentable.id.0 == id)
                .cloned(),
            Some(publication) => self
                .offered
                .iter()
                .find(|offering| offering.agentable.id.0 == id)?
                .for_operation(publication),
        }
    }

    /// Whether a session opened as `opened_for` is still one a call may
    /// be given.
    fn serves(&self, opened_for: &Agentable) -> bool {
        self.connections
            .iter()
            .any(|agentable| agentable == opened_for)
            || self.offered.iter().any(|offering| {
                offering.operations.iter().any(|operation| {
                    offering
                        .for_operation(&operation.approved.publication)
                        .as_ref()
                        == Some(opened_for)
                })
            })
    }
}

/// A connection's session, open.
struct Open {
    connection: Connection,
    /// What it was opened as: a connection that is not that any more is
    /// opened again.
    opened_for: Agentable,
    used: Instant,
    /// [`Inner::epoch`] when it was opened.
    epoch: u64,
}

impl AppGateway {
    pub fn new(keyring: Keyring) -> Self {
        Self {
            inner: Arc::new(Inner {
                keys: Keys::new(keyring.clone()),
                keyring,
                policy: Mutex::default(),
                turns: Mutex::default(),
                epoch: std::sync::atomic::AtomicU64::new(0),
                holding: Mutex::default(),
                checked: Mutex::default(),
                proposals: super::proposals::Actor::default(),
                #[cfg(any(unix, windows))]
                gate: std::sync::OnceLock::new(),
            }),
        }
    }

    /// What serves keys, for its own tests.
    #[cfg(test)]
    pub(super) fn keys(&self) -> &Keys {
        &self.inner.keys
    }

    /// The Redis connections programs may read keys of from now on, apart
    /// from [`Self::set_policies`]. A call on one that is not among them
    /// any more, or not as it was, is ended.
    pub fn set_redis(&self, served: Vec<RedisServed>, host_keys: &HostKeys) {
        self.inner.keys.set_policy(served, host_keys);
    }

    /// Every call passes `gate` from now on, for good.
    #[cfg(any(unix, windows))]
    pub(crate) fn set_gate(&self, gate: gate::Gate) {
        let _ = self.inner.gate.set(gate);
    }

    /// The proposals actor.
    pub fn proposals(&self) -> &super::proposals::Actor {
        &self.inner.proposals
    }

    /// The person approved, in the app, the plan of `id` whose digest they
    /// were shown: it is written on a writable session opened for it
    /// alone, its secrets read quietly. Never reached by a program: no
    /// request approves.
    pub fn approve_proposal(
        &self,
        id: &tabletist_access::proposals::ProposalId,
        digest: &str,
    ) -> Result<(), super::proposals::NotApproved> {
        let keyring = self.inner.keyring.clone();
        let host_keys = lock(&self.inner.policy).host_keys.clone();
        let gateway = self.clone();
        let open: super::proposals::Opener = Box::new(move |agentable: Agentable| {
            Box::pin(async move {
                // It may have waited for its turn: in a service with no
                // window, what the person lets programs do is checked again
                // before anything can be written.
                if !gateway.admit().await {
                    return None;
                }
                open_for_proposal(&keyring, &agentable, &host_keys, Access::Writable)
                    .await
                    .ok()
            })
        });
        self.inner.proposals.approve(id, digest, open)
    }

    /// [`Self::approve_proposal`] for a window of the background service:
    /// first a check of what the person approved that begins now, and asks
    /// nobody anything.
    #[cfg(any(unix, windows))]
    pub(crate) async fn approve_checked(
        &self,
        id: &tabletist_access::proposals::ProposalId,
        digest: &str,
    ) -> Result<(), super::proposals::NotApproved> {
        use super::proposals::NotApproved;
        if !self.admit().await {
            // What the check found may have ended it, which says more.
            return Err(match self.inner.proposals.status_now(id) {
                Some(tabletist_access::proposals::Status::Revoked) => NotApproved::Revoked,
                Some(tabletist_access::proposals::Status::Expired) => NotApproved::Expired,
                _ => NotApproved::Unverified,
            });
        }
        self.approve_proposal(id, digest)
    }

    /// `offered` with each operation whose statement does not pass its
    /// checks left out. Parsed here, on the backend's worker, once for each
    /// token's statement.
    fn checked(&self, mut offered: Vec<Offering>) -> Vec<Offering> {
        let mut was = std::mem::take(&mut *lock(&self.inner.checked));
        let mut now = HashMap::new();
        for offering in &mut offered {
            offering.operations.retain(|operation| {
                let token = &operation.approved.publication;
                let checked = Checked::of(&operation.approved);
                let passes = match was.remove(token) {
                    Some((before, passes)) if before == checked => passes,
                    _ => checked.passes(),
                };
                now.insert(token.clone(), (checked, passes));
                passes
            });
        }
        *lock(&self.inner.checked) = now;
        offered
    }

    /// The connections agents may use from now on. One that is not among
    /// them any more, or not as it was, is closed now if no call holds it,
    /// else once its call is over.
    pub fn set_policy(&self, connections: Vec<Agentable>, host_keys: HostKeys) {
        self.set_policies(connections, Vec::new(), host_keys);
    }

    /// [`AppGateway::set_policy`], with what programs may run published
    /// queries on. A call that runs a publication no longer offered, or
    /// not as it was, is ended as one on a revoked connection is.
    pub fn set_policies(
        &self,
        connections: Vec<Agentable>,
        offered: Vec<Offering>,
        host_keys: HostKeys,
    ) {
        self.set_policies_noted(connections, offered, host_keys, NotesById::new());
    }

    /// [`Self::set_policies`], with the descriptions shared with programs.
    /// Changing them alone ends no call: they authorize nothing.
    pub fn set_policies_noted(
        &self,
        connections: Vec<Agentable>,
        offered: Vec<Offering>,
        host_keys: HostKeys,
        notes: NotesById,
    ) {
        let offered = self.checked(offered);
        // Each policy's notes are values of their own, whatever the caller
        // shares between two: a call that read the ones before tells
        // nothing of them once these are served ([`Gateway::notes`]).
        let notes = notes
            .into_iter()
            .map(|(id, notes)| (id, Arc::new((*notes).clone())))
            .collect();
        {
            let mut policy = lock(&self.inner.policy);
            *policy = Policy {
                connections,
                offered,
                host_keys,
                notes,
            };
            // Under the policy's lock: a proposal reads its connection and
            // its epoch under it too, so a preview never pairs an epoch
            // with a grant of another.
            self.inner
                .proposals
                .set_grants(&policy.connections, &policy.host_keys);
        }
        self.close_free(|open| !self.inner.keeps(&open.opened_for, open.epoch));
        // A call on a connection agents may not use any more, or not as it
        // was, is ended: what it reads was revoked.
        let policy = lock(&self.inner.policy);
        for (id, holding) in lock(&self.inner.holding).iter() {
            let now = policy.opens(&id.0, holding.publication.as_deref());
            if now.as_ref() != Some(&holding.opened_for) {
                holding.revoked.cancel();
            }
        }
    }

    /// Closes every connection no call holds, and the others once their
    /// calls are over.
    pub fn close_all(&self) {
        self.inner
            .epoch
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.close_free(|_| true);
        self.inner.keys.close_all();
    }

    /// Programmatic access turned on or off: off, every proposal not yet
    /// committing is revoked, its write stopped, and none is made,
    /// approved or told until it is on again; on, the connections are
    /// granted as the policy serves them now, under new epochs. So it is
    /// with the keys of Redis connections.
    pub fn set_serving(&self, on: bool) {
        self.inner.keys.set_serving(on);
        let policy = lock(&self.inner.policy);
        self.inner
            .proposals
            .set_serving(on, &policy.connections, &policy.host_keys);
    }

    /// Closes each session no call holds that `closes` says to.
    fn close_free(&self, closes: impl Fn(&Open) -> bool) {
        let turns: Vec<_> = lock(&self.inner.turns).values().cloned().collect();
        for turn in turns {
            if let Ok(mut open) = turn.try_lock()
                && open.as_ref().is_some_and(&closes)
            {
                *open = None;
            }
        }
    }

    /// Closes the connections that have had nothing to do for `idle`. One
    /// that is in use is not idle.
    pub fn close_idle(&self, idle: Duration) {
        self.close_free(|open| open.used.elapsed() >= idle);
        self.inner.keys.close_idle(idle);
    }
}

/// What an agent knows of `agentable`. A connection whose SQL is no
/// program's is never an agent's: this version gives agents no keys of
/// Redis, and nothing of ClickHouse, though the window runs its SQL.
fn listed_of(agentable: &Agentable) -> Option<Listed> {
    Some(Listed {
        id: agentable.id.0.clone(),
        name: agentable.name.clone(),
        environment: agentable.environment.clone(),
        dialect: agentable.spec.driver.program_dialect()?,
        limits: agentable.limits,
        sources: agentable.sources.clone(),
        target: agentable.target.clone(),
    })
}

impl Gateway for AppGateway {
    type Session = AppSession;

    #[cfg(any(unix, windows))]
    async fn admit(&self) -> bool {
        match self.inner.gate.get() {
            Some(gate) => gate.passes().await,
            // The window keeps the policy current.
            None => true,
        }
    }

    fn connections(&self) -> Vec<Listed> {
        lock(&self.inner.policy)
            .connections
            .iter()
            .filter_map(listed_of)
            .collect()
    }

    async fn open(&self, id: &str, stop: &CancellationToken) -> Result<AppSession, Failure> {
        // Its type ends here: whatever spawns a session names every future
        // inside it, down to the drivers', and the compiler follows only
        // so many.
        let opening: Pin<Box<dyn Future<Output = Result<AppSession, Failure>> + Send + '_>> =
            Box::pin(self.open_as(id, None, stop));
        opening.await
    }

    /// Only a connection served for reading has any: one that offers only
    /// its published queries, or none, is told none, whatever was given.
    /// Read with `listed` under one lock: a policy that changed its
    /// sources, limits or name in the meantime gives none.
    fn notes(&self, listed: &Listed) -> Option<std::sync::Arc<tabletist_access::notes::Notes>> {
        let policy = lock(&self.inner.policy);
        let served = policy
            .connections
            .iter()
            .find(|agentable| agentable.id.0 == listed.id)
            .and_then(listed_of);
        if served.as_ref() != Some(listed) {
            return None;
        }
        policy.notes.get(&listed.id).cloned()
    }

    fn proposable(&self) -> usize {
        if !self.inner.proposals.serving() {
            return 0;
        }
        let policy = lock(&self.inner.policy);
        policy
            .connections
            .iter()
            .filter(|agentable| proposes(agentable))
            .count()
    }

    fn offered(&self) -> Vec<tabletist_access::Offered> {
        let policy = lock(&self.inner.policy);
        policy
            .offered
            .iter()
            .filter_map(|offering| {
                let agentable = &offering.agentable;
                Some(tabletist_access::Offered {
                    listed: listed_of(agentable)?,
                    level: offering.level,
                    operations: offering
                        .operations
                        .iter()
                        .map(|operation| operation.approved.clone())
                        .collect(),
                })
            })
            .collect()
    }

    async fn open_operation(
        &self,
        id: &str,
        publication: &str,
        stop: &CancellationToken,
    ) -> Result<AppSession, Failure> {
        self.open_as(id, Some(publication), stop).await
    }

    async fn propose(
        &self,
        listed: &Listed,
        reason: &str,
        proposal: &tabletist_db::proposal::Proposal,
        by: &tabletist_access::proposals::By,
        stop: &CancellationToken,
    ) -> Result<tabletist_access::proposed::ProposalStatus, tabletist_access::Refused> {
        self.propose_on(listed, reason, proposal, by, stop).await
    }

    fn proposal(
        &self,
        id: &tabletist_access::proposals::ProposalId,
    ) -> Result<tabletist_access::proposed::ProposalStatus, tabletist_access::Refused> {
        self.inner.proposals.tick();
        // Under the policy's lock: told as the connection is served now,
        // never as a copy taken before a change.
        let policy = lock(&self.inner.policy);
        self.inner.proposals.status(id, &policy.connections)
    }

    fn redis(&self) -> Vec<RedisListed> {
        self.inner.keys.listed()
    }

    fn serves_redis(&self, listed: &RedisListed) -> bool {
        self.inner.keys.serves(listed)
    }

    async fn read_keys(
        &self,
        listed: &RedisListed,
        ask: &KeysAsk,
        stop: &CancellationToken,
    ) -> Result<KeysAnswer, tabletist_access::Refused> {
        self.inner.keys.read(listed, ask, stop).await
    }
}

impl AppGateway {
    /// A program's proposal on `listed`: previewed on a read-only session
    /// opened for it alone and closed before it is answered, then held for
    /// the person. The connection and its policy epoch are read together,
    /// under the policy's lock, before the preview: a change of either
    /// while it reads makes it refused, never held under the new grant.
    async fn propose_on(
        &self,
        listed: &Listed,
        reason: &str,
        proposal: &tabletist_db::proposal::Proposal,
        by: &tabletist_access::proposals::By,
        stop: &CancellationToken,
    ) -> Result<tabletist_access::proposed::ProposalStatus, tabletist_access::Refused> {
        use super::proposals::{
            GRACE_PREVIEW, Held, PREVIEW_TIME, failure_refused, proposals_off, refused_of,
        };
        use tabletist_access::{Refused, code};
        let unavailable = || {
            Refused::new(
                code::CONNECTION_UNAVAILABLE,
                "Tabletist could not open the connection for the proposal.",
            )
        };
        let actor = &self.inner.proposals;
        let (agentable, host_keys, epoch) = {
            let policy = lock(&self.inner.policy);
            if !actor.serving() {
                return Err(proposals_off());
            }
            let agentable = policy
                .connections
                .iter()
                .find(|agentable| agentable.id.0 == listed.id)
                .filter(|agentable| listed_of(agentable).as_ref() == Some(listed))
                .cloned()
                .ok_or_else(unavailable)?;
            let epoch = actor.epoch(&agentable.id.0);
            (agentable, policy.host_keys.clone(), epoch)
        };
        // The grant, the environment as the backend read it from the saved
        // connection whatever the app's grant says, writable, the engine.
        if !proposes(&agentable) {
            return Err(proposals_off());
        }
        let Some(proposals) = agentable.proposals.clone() else {
            return Err(proposals_off());
        };
        let _previewing = actor.previewing(&agentable, &proposals)?;
        // What an answer may say once the preview ends: a stop, then a grant
        // changed or access turned off meanwhile, before anything it read.
        let current = || -> Result<(), Refused> {
            if stop.is_cancelled() {
                return Err(failure_refused(tabletist_db::proposal::Failure::Cancelled));
            }
            match actor.still(&agentable.id.0, epoch) {
                true => Ok(()),
                false => Err(proposals_off()),
            }
        };
        let opening = open_for_proposal(
            &self.inner.keyring,
            &agentable,
            &host_keys,
            Access::ReadOnly,
        );
        let conn = tokio::select! {
            biased;
            () = stop.cancelled() => return Err(failure_refused(tabletist_db::proposal::Failure::Cancelled)),
            conn = opening => conn,
        };
        let conn = match conn {
            Ok(conn) => conn,
            Err(()) => {
                current()?;
                return Err(unavailable());
            }
        };
        // The guards' catalog read and the preview, within the connection's
        // own time for a statement and never past the preview's.
        let within = agentable.limits.timeout.min(PREVIEW_TIME);
        // The table as the statement or the changes name it: with no
        // schema, the session's own, as the grant's anchor says.
        let home = match proposal {
            tabletist_db::proposal::Proposal::Changes(request) => request.schema.is_none(),
            // One the grammar refuses is refused by the preview too.
            tabletist_db::proposal::Proposal::Sql(sql) => conn
                .dialect()
                .and_then(|dialect| tabletist_db::proposal::sql::read(dialect, &sql.text).ok())
                .is_none_or(|parsed| parsed.schema.is_none()),
        };
        // Each operation the proposal holds, granted on its own.
        let allows = |object: &tabletist_db::ObjectRef,
                      operation: tabletist_db::proposal::Operation| {
            let operation = match operation {
                tabletist_db::proposal::Operation::Insert => crate::proposals::Operation::Insert,
                tabletist_db::proposal::Operation::Update => crate::proposals::Operation::Update,
                tabletist_db::proposal::Operation::Delete => crate::proposals::Operation::Delete,
            };
            proposals.allows_resolved(object, home, operation)
        };
        let bounds = tabletist_db::proposal::Bounds {
            rows: proposals.limits.rows,
            bytes: proposals.limits.bytes,
        };
        let cancel = conn.cancel_handle();
        let mut reading = Box::pin(async {
            let hidden = conn
                .agent_hidden(&agentable.sources)
                .await
                .map_err(|_| unavailable())?;
            tabletist_db::proposal::preview(&conn, proposal, &hidden, &allows, bounds)
                .await
                .map_err(refused_of)
        });
        let stopped = tokio::select! {
            read = &mut reading => Ok(read),
            () = stop.cancelled() => Err(tabletist_db::proposal::Failure::Cancelled),
            () = tokio::time::sleep(within) => Err(tabletist_db::proposal::Failure::Timeout),
        };
        let read = match stopped {
            Ok(read) => read,
            Err(why) => {
                // Its statement stopped, and its read-only transaction given
                // its time to end, before the session goes.
                let _ = cancel.cancel().await;
                let _ = tokio::time::timeout(GRACE_PREVIEW, &mut reading).await;
                drop(reading);
                drop(conn);
                current()?;
                return Err(failure_refused(why));
            }
        };
        // Closed before the answer: nothing of the preview stays open.
        drop(reading);
        drop(conn);
        // A preview a stop or a change overtook says only that.
        current()?;
        let plan = read?;
        self.inner.proposals.submit(
            Held {
                plan,
                reason: reason.to_owned(),
                by: by.clone(),
                opened_for: agentable,
            },
            epoch,
        )
    }
}

impl AppGateway {
    /// A call's session on `id`: as it is served, or for a run of
    /// `publication` as that run opens it. Found again under the policy's
    /// lock once the call has its turn, and held among those a policy can
    /// end.
    async fn open_as(
        &self,
        id: &str,
        publication: Option<&str>,
        stop: &CancellationToken,
    ) -> Result<AppSession, Failure> {
        let agentable = lock(&self.inner.policy)
            .opens(id, publication)
            .ok_or(Failure::Unavailable)?;
        let turn = Arc::clone(
            lock(&self.inner.turns)
                .entry(agentable.id.clone())
                .or_default(),
        );
        let mut open = tokio::select! {
            biased;
            () = stop.cancelled() => return Err(Error::Cancelled.into()),
            turn = tokio::time::timeout(agentable.limits.timeout, turn.lock_owned()) => {
                turn.map_err(|_| Failure::Busy)?
            }
        };
        // The policy may have changed while the call waited: the
        // connection as it is now, or none. And the call is among those a
        // policy can end from here on, while its connection opens too: both
        // under the policy's lock, then the calls' (as `set_policy` takes
        // them), so that no change can come between them and end nothing.
        let revoked = CancellationToken::new();
        let asked = agentable;
        let found = {
            let policy = lock(&self.inner.policy);
            let found = policy
                .opens(id, publication)
                // A run of a publication runs it as it was when the call
                // came, or not at all: anything that changed while it
                // waited is reauthorized by a call of its own.
                .filter(|now| publication.is_none() || *now == asked)
                .map(|agentable| (agentable, policy.host_keys.clone()));
            if let Some((agentable, _)) = &found {
                lock(&self.inner.holding).insert(
                    agentable.id.clone(),
                    Holding {
                        opened_for: agentable.clone(),
                        publication: publication.map(str::to_owned),
                        revoked: revoked.clone(),
                    },
                );
            }
            found
        };
        let Some((agentable, host_keys)) = found else {
            *open = None;
            return Err(Failure::Unavailable);
        };
        // Let go of on any way out that makes no session, and by the
        // session once there is one.
        let mut unheld = Unheld {
            inner: &self.inner,
            id: agentable.id.clone(),
            armed: true,
        };
        // Changed since it was opened, or opened before every session was
        // closed: opened again as it is now. Limits alone open nothing
        // again: each read is given its own, and the session is kept as
        // what it now serves.
        match open.as_mut() {
            Some(kept)
                if opens_alike(&kept.opened_for, &agentable)
                    && kept.epoch == self.inner.epoch() =>
            {
                kept.opened_for = agentable.clone();
            }
            Some(_) => *open = None,
            None => {}
        }
        if open.is_none() {
            // Read before the connect: a close of every session while it
            // opens makes this one closed when its call lets it go.
            let epoch = self.inner.epoch();
            let connection = tokio::select! {
                biased;
                () = stop.cancelled() => return Err(Error::Cancelled.into()),
                // Turned Off or changed while it opens, even back again.
                () = revoked.cancelled() => return Err(Failure::Unavailable),
                connection = connect(&self.inner.keyring, &agentable, &host_keys) => connection?,
            };
            // Turned Off or changed while it opened: not used as it was.
            let now = lock(&self.inner.policy).opens(id, publication);
            if revoked.is_cancelled() || now.as_ref() != Some(&agentable) {
                return Err(Failure::Unavailable);
            }
            *open = Some(Open {
                connection,
                opened_for: agentable.clone(),
                used: Instant::now(),
                epoch,
            });
        }
        let cancel = open
            .as_ref()
            .map(|open| open.connection.cancel_handle())
            .ok_or(Failure::Unavailable)?;
        // The session lets its place go from here on.
        unheld.armed = false;
        Ok(AppSession {
            open,
            gateway: Arc::clone(&self.inner),
            id: agentable.id.clone(),
            database: agentable.spec.database.clone(),
            stop: stop.clone(),
            revoked,
            cancel,
            lost: std::sync::atomic::AtomicBool::new(false),
        })
    }
}

/// Opens a connection for agents: read-only, with its secrets from the
/// keyring. A connection whose password is asked for each time cannot be
/// opened without the person, and neither can one whose keyring is locked
/// or whose SSH host is not trusted yet. Why it failed goes to the app's
/// log, never to the agent: it can name a host or a user.
///
/// All of it within [`open_time`]: the keyring does one job at a time,
/// and a read for a tab may be waiting on the person to unlock it.
async fn connect(
    keyring: &Keyring,
    agentable: &Agentable,
    host_keys: &HostKeys,
) -> Result<Connection, Failure> {
    let within = open_time(agentable);
    match tokio::time::timeout(within, opened(keyring, agentable, host_keys)).await {
        Ok(opened) => opened,
        Err(_) => Err(unavailable("it took too long to open")),
    }
}

/// How long opening `agentable` may take: [`CONNECT_TIME`], and the whole
/// of a password command's own time for each it runs, its own and those of
/// what a Files connection attaches, so that a command is stopped by its
/// own limit and not by the open's.
fn open_time(agentable: &Agentable) -> Duration {
    let own = crate::connections::command_of(agentable.password, &agentable.password_command);
    let attached = agentable.attach.iter().filter_map(|to| {
        let saved = to.saved.as_ref()?;
        crate::connections::command_of(saved.password, &saved.password_command)
    });
    let commands = own.into_iter().chain(attached).count();
    CONNECT_TIME + crate::password_command::TIMEOUT * u32::try_from(commands).unwrap_or(u32::MAX)
}

/// Opens a proposal's session, its preview's (read-only) or its write's
/// (writable), within [`open_time`]. Why it did not open goes to the log
/// as a code alone: its words may name a host, a user or a path.
async fn open_for_proposal(
    keyring: &Keyring,
    agentable: &Agentable,
    host_keys: &HostKeys,
    access: Access,
) -> Result<Connection, ()> {
    let opening = open_quietly(keyring, agentable, host_keys, access);
    let code = match tokio::time::timeout(open_time(agentable), opening).await {
        Ok(Ok(connection)) => return Ok(connection),
        Ok(Err(OpenFailure::AsksPassword)) => "asks_password",
        Ok(Err(OpenFailure::NoKeyringPassword)) => "no_keyring_password",
        Ok(Err(OpenFailure::Keyring(_))) => "keyring",
        Ok(Err(OpenFailure::Other(_))) => "other",
        Err(_) => "timeout",
    };
    log::warn!("a proposal's session did not open ({code})");
    Err(())
}

fn unavailable(why: &str) -> Failure {
    log::warn!("an agent's call could not open a connection: {why}");
    Failure::Unavailable
}

async fn opened(
    keyring: &Keyring,
    agentable: &Agentable,
    host_keys: &HostKeys,
) -> Result<Connection, Failure> {
    open_quietly(keyring, agentable, host_keys, Access::ReadOnly)
        .await
        .map_err(|why| unavailable(&why.to_string()))
}

/// Why a read-only session did not open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenFailure {
    /// Its password, or its SSH one, is asked for each time.
    AsksPassword,
    /// The keyring holds no password for it.
    NoKeyringPassword,
    /// The keyring did not answer, or refused: its words.
    Keyring(String),
    /// Anything else, in words that may name a host or a user.
    Other(String),
}

impl std::fmt::Display for OpenFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::AsksPassword => f.write_str("its password is asked for each time"),
            Self::NoKeyringPassword => f.write_str("the keyring has no password for it"),
            Self::Keyring(why) | Self::Other(why) => f.write_str(why),
        }
    }
}

/// Opens `agentable` read-only with its secrets read quietly from the
/// keyring, never a prompt: a program's session, and the library's
/// ([`super::library`]). Why it did not open, in words that may name a
/// host or a user: for the log, or for the person.
pub(super) async fn open_read_only(
    keyring: &Keyring,
    agentable: &Agentable,
    host_keys: &HostKeys,
) -> Result<Connection, OpenFailure> {
    open_quietly(keyring, agentable, host_keys, Access::ReadOnly).await
}

/// [`open_read_only`], with `access`: writable only for an approved
/// proposal's write, opened for it alone.
async fn open_quietly(
    keyring: &Keyring,
    agentable: &Agentable,
    host_keys: &HostKeys,
    access: Access,
) -> Result<Connection, OpenFailure> {
    let other = |error: &dyn std::fmt::Display| OpenFailure::Other(error.to_string());
    // A Files connection keeps no secret of its own: those of the saved
    // connections its agents' session attaches, quietly as the rest.
    match agentable.spec.driver {
        Driver::Files => {
            let attaching = super::attach::attaching_quietly(agentable.attach.clone(), keyring)
                .await
                .map_err(|error| other(&error))?;
            return Connection::connect_files(&agentable.spec, &attaching, host_keys, access, None)
                .await
                .map_err(|error| other(&error));
        }
        // Never an agent's: `agentable` leaves it out. Refused here too,
        // before its password is read.
        Driver::ClickHouse => return Err(other(&"programs do not get ClickHouse connections")),
        // Never an agent's: `agentable` leaves Redis out.
        Driver::Sqlite | Driver::Postgres | Driver::MySql | Driver::BigQuery | Driver::Redis => {}
    }
    let secrets = secrets_quietly(
        keyring,
        &agentable.id,
        &agentable.spec,
        (agentable.password, agentable.ssh_secret),
        &agentable.password_command,
    )
    .await?;
    Connection::connect_with(&agentable.spec, &secrets, host_keys, access)
        .await
        .map_err(|error| other(&error))
}

/// The secrets a connection's `modes` say, its password's and its SSH one,
/// read quietly from the keyring or printed by its command: never a prompt.
pub(super) async fn secrets_quietly(
    keyring: &Keyring,
    id: &ConnectionId,
    spec: &ConnectSpec,
    modes: (PasswordMode, PasswordMode),
    password_command: &[String],
) -> Result<Secrets, OpenFailure> {
    let (password, ssh_secret) = modes;
    // Never offered ([`agentable`]), and refused here again, before the
    // keyring is read or a command run for an open that comes to nothing.
    if [password, ssh_secret].contains(&PasswordMode::OnePassword) {
        return Err(OpenFailure::Other(
            crate::connections::onepassword::NOT_READ.into(),
        ));
    }
    let mut secrets = Secrets::default();
    let needed = [
        (SecretKind::Database, password, password_account(id)),
        (
            SecretKind::for_ssh(spec).unwrap_or(SecretKind::Database),
            match SecretKind::for_ssh(spec) {
                Some(_) => ssh_secret,
                None => PasswordMode::None,
            },
            ssh_account(id),
        ),
    ];
    for (kind, mode, account) in needed {
        match mode {
            PasswordMode::None => {}
            PasswordMode::Ask => return Err(OpenFailure::AsksPassword),
            // Never a prompt to unlock the keyring: one that came up because
            // an agent asked could fish for the person's password.
            PasswordMode::Keyring => match keyring.read_quietly(&account).wait().await {
                Ok(Some(secret)) => *kind.slot(&mut secrets) = Some(secret),
                Ok(None) => return Err(OpenFailure::NoKeyringPassword),
                Err(error) => return Err(OpenFailure::Keyring(error.to_string())),
            },
            // Run for each session an agent's call opens, so one opened
            // after the token expired gets a new one. Why it failed goes to
            // the log without its stderr, which may name the person's
            // account; the agent is told the connection is unavailable.
            PasswordMode::Command => match crate::password_command::run(password_command).await {
                Ok(secret) => *kind.slot(&mut secrets) = Some(secret),
                Err(failure) => return Err(OpenFailure::Other(failure.reason())),
            },
            // Refused above.
            PasswordMode::OnePassword => {
                return Err(OpenFailure::Other(
                    crate::connections::onepassword::NOT_READ.into(),
                ));
            }
        }
    }
    Ok(secrets)
}

/// A call's place among those a policy can end ([`Inner::holding`]),
/// before its session is made: let go of on every way out that makes none.
struct Unheld<'a> {
    inner: &'a Inner,
    id: ConnectionId,
    armed: bool,
}

impl Drop for Unheld<'_> {
    fn drop(&mut self) {
        if self.armed {
            lock(&self.inner.holding).remove(&self.id);
        }
    }
}

/// A connection's session, held by one call.
pub struct AppSession {
    open: OwnedMutexGuard<Option<Open>>,
    gateway: Arc<Inner>,
    /// The connection's id, which [`Inner::holding`] has it by.
    id: ConnectionId,
    database: String,
    stop: CancellationToken,
    /// Cancelled when the policy takes the connection away while this
    /// call holds it.
    revoked: CancellationToken,
    cancel: CancelHandle,
    /// Set when the session answered that it is lost: it is closed when the
    /// call lets it go, and the next call opens it again.
    lost: std::sync::atomic::AtomicBool,
}

/// As the call lets the session go: closed when it was lost, when its
/// connection was turned Off or changed meanwhile, or when every session
/// was closed meanwhile. Else kept for the next call.
impl Drop for AppSession {
    fn drop(&mut self) {
        // The turn is still held here: no other call holds the connection.
        lock(&self.gateway.holding).remove(&self.id);
        let lost = self.lost.load(std::sync::atomic::Ordering::SeqCst);
        let kept = self
            .open
            .as_ref()
            .is_some_and(|open| self.gateway.keeps(&open.opened_for, open.epoch));
        if lost || !kept {
            *self.open = None;
        } else if let Some(open) = self.open.as_mut() {
            open.used = Instant::now();
        }
    }
}

impl AppSession {
    fn connection(&self) -> Result<&Connection, Failure> {
        self.open
            .as_ref()
            .map(|open| &open.connection)
            .ok_or(Failure::Unavailable)
    }

    /// Awaits `work` on the session to its end. Once the call is stopped
    /// the database is told to stop it, as the backend stops a script: the
    /// session's cancel is sent again and again, each time a little later,
    /// until the work is over or its cleanup has begun. The work is never
    /// dropped half way.
    async fn ended<T>(
        &self,
        flag: Option<&StopFlag>,
        work: impl Future<Output = Result<T, Error>>,
    ) -> Result<T, Failure> {
        let done = self.stopped(flag, work).await;
        // A connection taken away before the answer came back gives none,
        // whatever the statement had got to.
        let done = match done {
            Ok(_) if self.revoked.is_cancelled() => Err(Error::Cancelled),
            done => done,
        };
        if let Err(error) = &done
            && error.is_connection_lost()
        {
            self.lost.store(true, std::sync::atomic::Ordering::SeqCst);
        }
        done.map_err(Failure::from)
    }

    /// The work, and the cancels a stop sends, as [`Self::ended`] says
    /// ([`tabletist_runtime::session::stopped`]).
    async fn stopped<T>(
        &self,
        flag: Option<&StopFlag>,
        work: impl Future<Output = Result<T, Error>>,
    ) -> Result<T, Error> {
        // Boxed: a statement's future is large, and passed on by value it
        // would be laid out on the database thread's stack once more.
        tabletist_runtime::session::stopped(
            &self.cancel,
            &self.stop,
            &self.revoked,
            flag,
            Box::pin(work),
        )
        .await
    }
}

impl Session for AppSession {
    async fn schemas(&self) -> Result<Schemas, Failure> {
        let connection = self.connection()?;
        let names = self.ended(None, connection.list_schemas()).await?;
        let home = crate::model::first_schema(&names, &self.database);
        Ok(Schemas { names, home })
    }

    async fn schema_context(&self) -> Result<Option<String>, Failure> {
        let connection = self.connection()?;
        self.ended(None, connection.schema_context()).await
    }

    async fn objects(&self, schema: &str) -> Result<Vec<ObjectInfo>, Failure> {
        let connection = self.connection()?;
        self.ended(None, connection.list_objects(schema)).await
    }

    async fn columns(&self, schema: &str) -> Result<Option<Vec<ColumnEntry>>, Failure> {
        let connection = self.connection()?;
        self.ended(None, connection.list_columns(schema)).await
    }

    async fn describe(&self, object: &ObjectRef) -> Result<Structure, Failure> {
        let connection = self.connection()?;
        self.ended(None, connection.describe(object)).await
    }

    async fn hidden(&self, sources: &Sources) -> Result<Hidden, Failure> {
        let connection = self.connection()?;
        self.ended(None, connection.agent_hidden(sources)).await
    }

    async fn read(
        &self,
        read: &Read,
        limits: Limits,
        sources: &Sources,
    ) -> Result<Answer, Failure> {
        let connection = self.connection()?;
        let flag = StopFlag::new();
        self.ended(
            Some(&flag),
            connection.run_agent_read(read, limits, sources, &flag),
        )
        .await
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use tabletist_db::Dialect;
    use tabletist_db::agent::{Tables, check_read};
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    use super::*;
    use crate::backend::{Backend, Command, Event, Waker};
    use crate::connections::Agents as AgentSettings;
    use crate::env::Environment;
    use crate::secrets::SecretString;

    const WAIT: Duration = Duration::from_secs(20);

    fn saved(id: &str, name: &str, environment: Environment, spec: ConnectSpec) -> SavedConnection {
        SavedConnection {
            id: ConnectionId(id.into()),
            name: name.into(),
            group: None,
            environment,
            read_only: Some(false),
            password: PasswordMode::None,
            ssh_secret: PasswordMode::None,
            password_command: Vec::new(),
            onepassword: None,
            spec,
            agents: AgentSettings {
                access: AgentAccess::Read,
                ..AgentSettings::default()
            },
        }
    }

    /// A new SQLite file of the Bookshop.
    fn bookshop(dir: &Path, file: &str) -> PathBuf {
        let path = dir.join(file);
        tabletist_db::fixtures::write_sqlite_bookshop(&path).unwrap();
        path
    }

    /// A gateway over one connection agents may read.
    fn gateway(connection: SavedConnection) -> AppGateway {
        let gateway = AppGateway::new(Keyring::memory());
        gateway.set_policy(agentable(&[connection]), HostKeys::default());
        gateway
    }

    /// Descriptions are given for a connection served for reading only:
    /// one that is not, whatever notes the app handed over, has none.
    #[test]
    fn notes_are_given_only_for_a_connection_served_for_reading() {
        let dir = tempfile::tempdir().unwrap();
        let spec = ConnectSpec::sqlite(bookshop(dir.path(), "shop.db"));
        let shop = saved("shop", "Shop", Environment::Dev, spec);
        let notes = Arc::new(tabletist_access::notes::Notes {
            tables: Vec::new(),
            guidance: vec![tabletist_access::notes::GuidanceNote {
                title: "Revenue".into(),
                text: "The sum of orders.total.".into(),
                about: Vec::new(),
            }],
        });
        let by_id: NotesById = [
            ("shop".to_owned(), notes.clone()),
            ("other".to_owned(), notes),
        ]
        .into();
        let gateway = AppGateway::new(Keyring::memory());
        gateway.set_policies_noted(
            agentable(std::slice::from_ref(&shop)),
            Vec::new(),
            HostKeys::default(),
            by_id.clone(),
        );
        let listed = gateway.connections().pop().unwrap();
        let given = gateway.notes(&listed).unwrap();
        let mut other = listed.clone();
        other.id = "other".into();
        assert!(gateway.notes(&other).is_none());
        // The same policy again is a new value: what was read before it
        // is not the value served now.
        gateway.set_policies_noted(
            agentable(std::slice::from_ref(&shop)),
            Vec::new(),
            HostKeys::default(),
            by_id.clone(),
        );
        assert!(!Arc::ptr_eq(&given, &gateway.notes(&listed).unwrap()));
        // A connection served otherwise (a column masked since): none for
        // what the caller read before.
        let mut masked = shop.clone();
        masked.agents.masked = vec!["orders.email".parse().unwrap()];
        gateway.set_policies_noted(
            agentable(std::slice::from_ref(&masked)),
            Vec::new(),
            HostKeys::default(),
            by_id.clone(),
        );
        assert!(gateway.notes(&listed).is_none());
        // No longer read: none, though the app still hands them over.
        gateway.set_policies_noted(Vec::new(), Vec::new(), HostKeys::default(), by_id);
        assert!(gateway.notes(&listed).is_none());
    }

    async fn read(session: &AppSession, dialect: Dialect, sql: &str) -> Result<Answer, Failure> {
        let read = check_read(dialect, sql, &[]).unwrap();
        session
            .read(
                &read,
                Limits {
                    rows: 500,
                    timeout: Duration::from_secs(10),
                },
                &Sources::default(),
            )
            .await
    }

    fn the_int(answer: &Answer) -> i64 {
        match answer.rows[0][0] {
            tabletist_db::Value::Int(value) => value,
            ref other => panic!("{other:?}"),
        }
    }

    /// A statement that takes minutes: six copies of the Bookshop's forty
    /// order items, crossed.
    fn slow() -> String {
        let tables: Vec<String> = (1..=6).map(|n| format!("order_items t{n}")).collect();
        let sum: Vec<String> = (1..=6).map(|n| format!("t{n}.quantity")).collect();
        format!(
            "SELECT count(*) FROM {} WHERE {} < 0",
            tables.join(", "),
            sum.join(" + ")
        )
    }

    #[test]
    fn a_redis_connection_is_never_an_agents_whatever_its_access() {
        let cache = saved(
            "5e1d0a77-0004",
            "Bookshop cache",
            Environment::Dev,
            ConnectSpec::redis("localhost", 6379),
        );
        assert_eq!(cache.agents.access, AgentAccess::Read);
        let file = saved(
            "1f0c2a9e-0001",
            "Bookshop",
            Environment::Dev,
            ConnectSpec::sqlite("/tmp/bookshop.db"),
        );
        let named: Vec<String> = agentable(&[cache, file])
            .into_iter()
            .map(|agentable| agentable.name)
            .collect();
        assert_eq!(named, ["Bookshop · dev"]);
    }

    /// Its dialect has a name, and that alone serves nothing: not for SQL,
    /// not for published queries, not for proposals, not attached.
    #[test]
    fn a_clickhouse_connection_is_never_a_programs_whatever_its_access() {
        let spec = ConnectSpec {
            driver: tabletist_db::Driver::ClickHouse,
            port: 8123,
            ..ConnectSpec::default()
        };
        for access in [AgentAccess::Read, AgentAccess::Published, AgentAccess::Off] {
            let mut events = saved("events", "Events", Environment::Dev, spec.clone());
            events.agents.access = access;
            let mut lake = ConnectSpec::files(tabletist_db::files::Source::Folder(
                "/data/bookshop-exports".into(),
            ));
            lake.attach = vec![Attach {
                connection: "events".into(),
                name: "events".into(),
            }];
            let all = [events, saved("lake", "Lake", Environment::Local, lake)];
            let mut served = agentable(&all);
            reach_attachments(&mut served, &all);
            let ids: Vec<&str> = served.iter().map(|each| each.id.0.as_str()).collect();
            assert_eq!(ids, ["lake"], "{access:?}");
            assert!(served[0].attach.is_empty(), "{access:?}");
            let offered = offering(&all);
            assert!(
                offered.iter().all(|each| each.id.0 != "events"),
                "{access:?}"
            );
        }
        // Handed one all the same, each step refuses it on its own.
        let mut forced = agentable(&[saved(
            "forced",
            "Forced",
            Environment::Dev,
            ConnectSpec::sqlite("/tmp/bookshop.db"),
        )])
        .remove(0);
        // Granted everything a proposal takes, on an engine that takes
        // them: what refuses below is the engine alone.
        let grant = crate::proposals::Proposals {
            tables: vec![crate::proposals::AllowedTable {
                table: tabletist_db::agent::TableName {
                    schema: Some("main".into()),
                    name: "orders".into(),
                },
                operations: vec![crate::proposals::Operation::Update],
            }],
            limits: crate::proposals::Limits::default(),
        };
        assert_eq!(grant.check(), Ok(()));
        forced.proposals = Some(grant);
        forced.writable = true;
        forced.takes_proposals = true;
        assert!(listed_of(&forced).is_some());
        assert!(proposes(&forced));
        forced.spec = spec;
        assert!(listed_of(&forced).is_none());
        assert!(!proposes(&forced));
    }

    #[tokio::test]
    async fn a_clickhouse_connection_is_not_opened_for_a_program() {
        let mut forced = agentable(&[saved(
            "forced",
            "Forced",
            Environment::Dev,
            ConnectSpec::sqlite("/tmp/bookshop.db"),
        )])
        .remove(0);
        forced.spec.driver = tabletist_db::Driver::ClickHouse;
        // Its password would be asked for, and is never got to.
        forced.password = PasswordMode::Ask;
        let opened = open_quietly(
            &Keyring::memory(),
            &forced,
            &HostKeys::default(),
            Access::ReadOnly,
        )
        .await;
        match opened {
            Err(OpenFailure::Other(why)) => {
                assert_eq!(why, "programs do not get ClickHouse connections");
            }
            Err(other) => panic!("{other:?}"),
            Ok(_) => panic!("it opened"),
        }
    }

    #[test]
    fn an_agent_calls_a_connection_by_its_name_and_its_environment() {
        let file = || ConnectSpec::sqlite("/tmp/bookshop.db");
        let connections = vec![
            saved("1f0c2a9e-0001", "Bookshop", Environment::Dev, file()),
            saved("7b3d55c1-0002", "Bookshop", Environment::Production, file()),
            saved("c9e81f40-0003", "Scratch", Environment::None, file()),
        ];
        let named: Vec<String> = agentable(&connections)
            .into_iter()
            .map(|agentable| agentable.name)
            .collect();
        assert_eq!(
            named,
            ["Bookshop · dev", "Bookshop · production", "Scratch"]
        );
        let mut few = connections[2].clone();
        few.agents.rows = 100;
        few.agents.timeout_secs = 30;
        assert_eq!(
            agentable(&[few])[0].limits,
            Limits {
                rows: 100,
                timeout: Duration::from_secs(30),
            }
        );
    }

    #[test]
    fn a_name_two_connections_share_never_comes_to_mean_another() {
        let file = || ConnectSpec::sqlite("/tmp/bookshop.db");
        let a = saved("aaaa1111-x", "Shop", Environment::Dev, file());
        let b = saved("bbbb2222-y", "Shop", Environment::Dev, file());
        let c = saved("cccc3333-z", "Shop", Environment::Dev, file());
        let names = |saved: &[SavedConnection]| -> Vec<(String, String)> {
            agentable(saved)
                .into_iter()
                .map(|agentable| (agentable.id.0, agentable.name))
                .collect()
        };
        let pair = |id: &str, name: &str| (id.to_owned(), name.to_owned());
        assert_eq!(
            names(&[a.clone(), b.clone(), c.clone()]),
            [
                pair("aaaa1111-x", "Shop · dev (aaaa1111)"),
                pair("bbbb2222-y", "Shop · dev (bbbb2222)"),
                pair("cccc3333-z", "Shop · dev (cccc3333)"),
            ]
        );
        // One turned Off: the others keep their names.
        let mut off = a.clone();
        off.agents.access = AgentAccess::Off;
        assert_eq!(
            names(&[off, b.clone(), c.clone()]),
            [
                pair("bbbb2222-y", "Shop · dev (bbbb2222)"),
                pair("cccc3333-z", "Shop · dev (cccc3333)"),
            ]
        );
        // One removed: the others keep theirs while two are left.
        assert_eq!(
            names(&[b.clone(), c.clone()]),
            [
                pair("bbbb2222-y", "Shop · dev (bbbb2222)"),
                pair("cccc3333-z", "Shop · dev (cccc3333)"),
            ]
        );
        // Alone again, the last takes the bare name. An agent that learnt
        // "Shop · dev" when it was a's would now read c: what the names
        // keep is no more than the doc of `agentable` says.
        assert_eq!(
            names(std::slice::from_ref(&c)),
            [pair("cccc3333-z", "Shop · dev")]
        );
        // A name that would be another's own takes the whole id.
        let own = saved(
            "dddd4444-w",
            "Shop · dev (bbbb2222)",
            Environment::None,
            file(),
        );
        assert_eq!(
            names(&[b, c, own]),
            [
                pair("bbbb2222-y", "Shop · dev (bbbb2222-y)"),
                pair("cccc3333-z", "Shop · dev (cccc3333)"),
                pair("dddd4444-w", "Shop · dev (bbbb2222)"),
            ]
        );
    }

    /// The backend goes on to its next command only once the consent is taken
    /// back, which a commit under way ends before.
    #[tokio::test]
    async fn taking_the_consent_back_waits_for_a_commit_and_holds_the_next_command() {
        let agents = Agents::new(Keyring::memory());
        agents.before(&AgentsCommand::KeepValues(true)).await;
        let permit = agents.keep_values.permit().await.unwrap();
        let commit = permit.hold().unwrap();
        let command = AgentsCommand::KeepValues(false);
        let mut before = Box::pin(agents.before(&command));
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        assert!(before.as_mut().poll(&mut context).is_pending());
        drop(commit);
        assert!(before.as_mut().poll(&mut context).is_ready());
        assert!(permit.hold().is_none() && !agents.keep_values.given().await);
    }

    #[tokio::test]
    async fn a_call_opens_the_connection_read_only_and_the_next_call_has_it_too() {
        let dir = tempfile::tempdir().unwrap();
        let spec = ConnectSpec::sqlite(bookshop(dir.path(), "bookshop.db"));
        // The connection's own box lets it write: an agent's session never.
        let gateway = gateway(saved("shop", "Bookshop", Environment::Dev, spec));
        assert_eq!(gateway.connections()[0].name, "Bookshop · dev");
        let stop = CancellationToken::new();
        let first = gateway.open("shop", &stop).await.unwrap();
        assert_eq!(first.connection().unwrap().access(), Access::ReadOnly);
        let answer = read(&first, Dialect::Sqlite, "SELECT count(*) FROM books").await;
        assert_eq!(the_int(&answer.unwrap()), 12);
        let schemas = first.schemas().await.unwrap();
        assert_eq!(schemas.home.as_deref(), Some("main"));
        let opened = std::ptr::from_ref(first.connection().unwrap());
        drop(first);
        let again = gateway.open("shop", &stop).await.unwrap();
        assert_eq!(std::ptr::from_ref(again.connection().unwrap()), opened);
    }

    #[tokio::test]
    async fn the_gateway_lists_what_a_connection_hides_and_its_reads_keep_to_it() {
        let dir = tempfile::tempdir().unwrap();
        let spec = ConnectSpec::sqlite(bookshop(dir.path(), "bookshop.db"));
        let mut shop = saved("shop", "Bookshop", Environment::Dev, spec);
        let customers = Tables::AllExcept(vec!["customers".parse().unwrap()]);
        shop.agents.tables = customers.clone();
        shop.agents.masked = vec!["orders.email".parse().unwrap()];
        let gateway = gateway(shop);
        let sources = Sources::person(customers.clone(), vec!["orders.email".parse().unwrap()]);
        assert_eq!(gateway.connections()[0].sources, sources);
        let stop = CancellationToken::new();
        let session = gateway.open("shop", &stop).await.unwrap();
        let read = check_read(Dialect::Sqlite, "SELECT * FROM customers", &[]).unwrap();
        let refused = session
            .read(
                &read,
                Limits {
                    rows: 500,
                    timeout: Duration::from_secs(10),
                },
                &sources,
            )
            .await;
        assert!(
            matches!(
                refused,
                Err(Failure::Database(tabletist_db::Error::Agent(
                    tabletist_db::agent::Refusal::TableHidden { .. }
                )))
            ),
            "{refused:?}"
        );
        let hidden = session.hidden(&sources).await.unwrap();
        assert!(hidden.hides("main", "customers") && !hidden.hides("main", "books"));
    }

    #[tokio::test]
    async fn a_connection_that_needs_a_person_is_not_opened() {
        let dir = tempfile::tempdir().unwrap();
        let server = ConnectSpec {
            driver: tabletist_db::Driver::Postgres,
            host: "db.example.invalid".into(),
            port: 5432,
            user: "app".into(),
            database: "bookshop".into(),
            ..ConnectSpec::default()
        };
        let mut asks = saved("asks", "Asks", Environment::Dev, server.clone());
        asks.password = PasswordMode::Ask;
        let mut kept = saved("kept", "Kept", Environment::Dev, server);
        kept.password = PasswordMode::Keyring;
        let gone = saved(
            "gone",
            "Gone",
            Environment::Dev,
            ConnectSpec::sqlite(dir.path().join("no-such.db")),
        );
        let gateway = AppGateway::new(Keyring::memory());
        gateway.set_policy(agentable(&[asks, kept, gone]), HostKeys::default());
        let stop = CancellationToken::new();
        // Asked for each time; nothing in the keyring; no such file.
        for id in ["asks", "kept", "gone"] {
            let opened = gateway.open(id, &stop).await;
            assert!(matches!(opened, Err(Failure::Unavailable)), "{id}");
        }
        // And one that is not there at all.
        assert!(matches!(
            gateway.open("payroll", &stop).await,
            Err(Failure::Unavailable)
        ));
    }

    /// A password a command prints is fetched for each session an agent's
    /// call opens, unlike one asked for each time: a command that fails
    /// leaves the connection unavailable, and nothing else.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_password_command_is_run_for_each_session_an_agent_opens() {
        let dir = tempfile::tempdir().unwrap();
        let runs = dir.path().join("runs");
        let sh = |script: String| vec!["sh".to_owned(), "-c".to_owned(), script];
        let spec = ConnectSpec::sqlite(bookshop(dir.path(), "shop.db"));
        let mut shop = saved("shop", "Shop", Environment::Dev, spec.clone());
        shop.password = PasswordMode::Command;
        shop.password_command = sh(format!("echo run >> '{}'; echo t0ken", runs.display()));
        let mut failing = saved("failing", "Failing", Environment::Dev, spec);
        failing.password = PasswordMode::Command;
        failing.password_command = sh("echo nope >&2; exit 1".into());
        let gateway = AppGateway::new(Keyring::memory());
        gateway.set_policy(agentable(&[shop, failing]), HostKeys::default());
        let stop = CancellationToken::new();
        assert!(gateway.open("shop", &stop).await.is_ok());
        assert!(matches!(
            gateway.open("failing", &stop).await,
            Err(Failure::Unavailable)
        ));
        assert_eq!(std::fs::read_to_string(&runs).unwrap(), "run\n");
    }

    /// A connection with its password in 1Password, and a Files connection
    /// that attaches it, are not there for programs, for SQL or for
    /// published queries; the others keep their names.
    #[test]
    fn what_takes_a_password_from_1password_is_offered_to_no_program() {
        let server = ConnectSpec {
            driver: Driver::Postgres,
            host: "db.example.invalid".into(),
            ..ConnectSpec::default()
        };
        let lake = |id: &str, attached: &str| {
            let spec = ConnectSpec {
                driver: Driver::Files,
                files: Some(tabletist_db::files::Source::Folder("/data".into())),
                attach: vec![Attach {
                    connection: attached.into(),
                    name: "shop".into(),
                }],
                ..ConnectSpec::default()
            };
            saved(id, id, Environment::Dev, spec)
        };
        let mut all = vec![
            saved("linked", "Shop", Environment::Dev, server.clone()),
            saved("plain", "Shop", Environment::Dev, server),
            lake("over-linked", "linked"),
            lake("over-plain", "plain"),
            lake("over-both", "over-linked"),
        ];
        let before = agentable(&all);
        assert_eq!(before.len(), all.len());
        all[0].password = PasswordMode::OnePassword;
        all[0].onepassword = Some(crate::connections::onepassword::fixture());
        for served in [agentable(&all), offering(&all)] {
            let ids: Vec<&str> = served.iter().map(|each| each.id.0.as_str()).collect();
            assert_eq!(ids, ["plain", "over-plain"]);
            assert_eq!(served[0].name, before[1].name);
        }
    }

    /// Given to the gateway all the same, it is not opened, though its
    /// file could be read without any password.
    #[tokio::test]
    async fn a_password_in_1password_is_refused_as_an_agent_opens() {
        let dir = tempfile::tempdir().unwrap();
        let spec = ConnectSpec::sqlite(bookshop(dir.path(), "shop.db"));
        let shop = saved("shop", "Shop", Environment::Dev, spec);
        let mut served = agentable(std::slice::from_ref(&shop));
        served[0].password = PasswordMode::OnePassword;
        let gateway = AppGateway::new(Keyring::memory());
        gateway.set_policy(served, HostKeys::default());
        assert!(matches!(
            gateway.open("shop", &CancellationToken::new()).await,
            Err(Failure::Unavailable)
        ));
    }

    /// Refused before anything else of it is read: its own command, which
    /// comes first, is not run for an open that comes to nothing.
    #[cfg(unix)]
    #[tokio::test]
    async fn nothing_is_run_for_a_program_where_1password_is_part_of_it() {
        let dir = tempfile::tempdir().unwrap();
        let ran = dir.path().join("ran");
        let spec = ConnectSpec::sqlite(bookshop(dir.path(), "shop.db"));
        let shop = saved("shop", "Shop", Environment::Dev, spec);
        let mut served = agentable(std::slice::from_ref(&shop));
        served[0].password = PasswordMode::Command;
        served[0].password_command = vec!["touch".into(), ran.display().to_string()];
        served[0].ssh_secret = PasswordMode::OnePassword;
        let gateway = AppGateway::new(Keyring::memory());
        gateway.set_policy(served, HostKeys::default());
        assert!(matches!(
            gateway.open("shop", &CancellationToken::new()).await,
            Err(Failure::Unavailable)
        ));
        assert!(!ran.exists());
    }

    /// A connection moved to 1Password while a program's call holds it, or
    /// a Files connection as one it attaches is, though programs did not
    /// reach that one: the call reads nothing more, its session is closed
    /// as it lets go, and the next call opens nothing.
    #[tokio::test]
    async fn a_move_to_1password_ends_the_sessions_programs_have() {
        use tabletist_db::files::{Attach, Source};

        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("files");
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join("books.csv"), "id,title\n1,Dune\n").unwrap();
        let shop = saved(
            "shop",
            "Bookshop",
            Environment::Dev,
            ConnectSpec::sqlite(bookshop(dir.path(), "shop.db")),
        );
        let mut orders = shop.clone();
        orders.id = ConnectionId("orders".into());
        orders.agents.access = AgentAccess::Off;
        let lake = saved(
            "lake",
            "Lake",
            Environment::Dev,
            ConnectSpec {
                attach: vec![Attach {
                    connection: "orders".into(),
                    name: "orders".into(),
                }],
                ..ConnectSpec::files(Source::Folder(folder))
            },
        );
        for (id, moved) in [("shop", 0), ("lake", 1)] {
            let mut all = [shop.clone(), orders.clone(), lake.clone()];
            let gateway = AppGateway::new(Keyring::memory());
            gateway.set_policy(agentable(&all), HostKeys::default());
            let stop = CancellationToken::new();
            let holding = gateway.open(id, &stop).await.unwrap();
            assert!(holding.schemas().await.is_ok(), "{id}");
            all[moved].password = PasswordMode::OnePassword;
            all[moved].onepassword = Some(crate::connections::onepassword::fixture());
            gateway.set_policy(agentable(&all), HostKeys::default());
            assert!(holding.schemas().await.is_err(), "{id}");
            let turn = Arc::clone(&lock(&gateway.inner.turns)[&ConnectionId(id.into())]);
            drop(holding);
            assert!(turn.try_lock().unwrap().is_none(), "{id}");
            assert!(gateway.open(id, &stop).await.is_err(), "{id}");
        }
    }

    /// A password command has its own whole time within an open, beside
    /// the open's: one that takes 25 of its 30 seconds is not cut short.
    #[test]
    fn each_password_command_adds_its_own_time_to_an_open() {
        let spec = ConnectSpec::sqlite("/shop.db");
        let mut shop = saved("shop", "Shop", Environment::Dev, spec.clone());
        let plain = agentable(std::slice::from_ref(&shop));
        assert_eq!(open_time(&plain[0]), CONNECT_TIME);
        shop.password = PasswordMode::Command;
        shop.password_command = vec!["token".into()];
        let mut command = agentable(std::slice::from_ref(&shop));
        assert_eq!(
            open_time(&command[0]),
            CONNECT_TIME + crate::password_command::TIMEOUT
        );
        command[0].attach = vec![AttachTo {
            name: "other".into(),
            saved: Some(super::super::attach::AttachSaved {
                id: ConnectionId("other".into()),
                environment: Environment::Dev,
                spec,
                password: PasswordMode::Command,
                ssh_secret: PasswordMode::None,
                password_command: vec!["token".into()],
                onepassword: None,
            }),
        }];
        assert_eq!(
            open_time(&command[0]),
            CONNECT_TIME + 2 * crate::password_command::TIMEOUT
        );
    }

    /// A keyring that is locked: a read would ask the person to unlock it,
    /// and says that it was made.
    struct Locked(Arc<std::sync::atomic::AtomicBool>);

    impl crate::secrets::SecretStore for Locked {
        fn read(&mut self, _account: &str) -> Result<Option<String>, crate::secrets::SecretError> {
            self.0.store(true, std::sync::atomic::Ordering::SeqCst);
            Err(crate::secrets::SecretError::Locked)
        }

        fn read_quietly(
            &mut self,
            _account: &str,
        ) -> Result<Option<String>, crate::secrets::SecretError> {
            Err(crate::secrets::SecretError::Locked)
        }

        fn write(
            &mut self,
            _account: &str,
            _secret: &str,
        ) -> Result<(), crate::secrets::SecretError> {
            Err(crate::secrets::SecretError::Locked)
        }

        fn delete(&mut self, _account: &str) -> Result<(), crate::secrets::SecretError> {
            Err(crate::secrets::SecretError::Locked)
        }
    }

    #[tokio::test]
    async fn a_locked_keyring_is_not_asked_to_be_unlocked() {
        let mut kept = saved(
            "kept",
            "Kept",
            Environment::Dev,
            ConnectSpec {
                driver: tabletist_db::Driver::Postgres,
                host: "db.example.invalid".into(),
                port: 5432,
                ..ConnectSpec::default()
            },
        );
        kept.password = PasswordMode::Keyring;
        let asked = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let gateway = AppGateway::new(Keyring::start(Locked(Arc::clone(&asked))));
        gateway.set_policy(agentable(&[kept]), HostKeys::default());
        let opened = gateway.open("kept", &CancellationToken::new()).await;
        assert!(matches!(opened, Err(Failure::Unavailable)));
        assert!(
            !asked.load(std::sync::atomic::Ordering::SeqCst),
            "a read that would prompt"
        );
    }

    /// A keyring whose job before an agent's is a read for a tab, waiting
    /// on the person to unlock it: every read waits until `answered` is
    /// dropped.
    struct Waiting(std::sync::mpsc::Receiver<()>);

    impl crate::secrets::SecretStore for Waiting {
        fn read(&mut self, _account: &str) -> Result<Option<String>, crate::secrets::SecretError> {
            let _ = self.0.recv();
            Ok(None)
        }

        fn write(
            &mut self,
            _account: &str,
            _secret: &str,
        ) -> Result<(), crate::secrets::SecretError> {
            Ok(())
        }

        fn delete(&mut self, _account: &str) -> Result<(), crate::secrets::SecretError> {
            Ok(())
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_keyring_that_does_not_answer_holds_the_connection_no_longer_than_a_connect() {
        let mut kept = saved(
            "kept",
            "Kept",
            Environment::Dev,
            ConnectSpec {
                driver: tabletist_db::Driver::Postgres,
                host: "db.example.invalid".into(),
                port: 5432,
                ..ConnectSpec::default()
            },
        );
        kept.password = PasswordMode::Keyring;
        let (answered, waits) = std::sync::mpsc::channel();
        let gateway = AppGateway::new(Keyring::start(Waiting(waits)));
        gateway.set_policy(agentable(&[kept]), HostKeys::default());
        let started = tokio::time::Instant::now();
        let opened = gateway.open("kept", &CancellationToken::new()).await;
        assert!(matches!(opened, Err(Failure::Unavailable)));
        assert_eq!(started.elapsed(), CONNECT_TIME);
        // And the connection is free for the next call, which waits as long.
        let opened = gateway.open("kept", &CancellationToken::new()).await;
        assert!(matches!(opened, Err(Failure::Unavailable)));
        assert_eq!(started.elapsed(), 2 * CONNECT_TIME);
        drop(answered);
    }

    #[tokio::test]
    async fn a_call_that_waited_while_its_connection_was_turned_off_runs_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let spec = ConnectSpec::sqlite(bookshop(dir.path(), "bookshop.db"));
        let connection = saved("shop", "Bookshop", Environment::Dev, spec);
        let gateway = gateway(connection.clone());
        let stop = CancellationToken::new();
        let holding = gateway.open("shop", &stop).await.unwrap();
        let (waited, ()) = tokio::join!(gateway.open("shop", &stop), async {
            tokio::time::sleep(Duration::from_millis(100)).await;
            let mut off = connection;
            off.agents.access = AgentAccess::Off;
            gateway.set_policy(agentable(&[off]), HostKeys::default());
            drop(holding);
        });
        assert!(matches!(waited, Err(Failure::Unavailable)));
    }

    #[tokio::test]
    async fn a_second_call_waits_its_turn_and_then_is_busy() {
        let dir = tempfile::tempdir().unwrap();
        let spec = ConnectSpec::sqlite(bookshop(dir.path(), "bookshop.db"));
        let mut connection = saved("shop", "Bookshop", Environment::Dev, spec);
        connection.agents.timeout_secs = 1;
        let gateway = gateway(connection);
        let stop = CancellationToken::new();
        let first = gateway.open("shop", &stop).await.unwrap();
        let started = Instant::now();
        let second = gateway.open("shop", &stop).await;
        assert!(matches!(second, Err(Failure::Busy)));
        assert!(started.elapsed() >= Duration::from_secs(1));
        drop(first);
        assert!(gateway.open("shop", &stop).await.is_ok());
        // A call that is stopped while it waits stops waiting.
        let holding = gateway.open("shop", &stop).await.unwrap();
        let stopped = CancellationToken::new();
        stopped.cancel();
        let waiting = gateway.open("shop", &stopped).await;
        assert!(matches!(waiting, Err(Failure::Database(Error::Cancelled))));
        drop(holding);
    }

    #[test]
    fn a_name_two_connections_came_to_share_changes_for_both() {
        let file = || ConnectSpec::sqlite("/tmp/bookshop.db");
        let x = saved("aaaa1111-x", "Shop", Environment::Dev, file());
        let y = saved("bbbb2222-y", "Shop", Environment::Dev, file());
        let names = |saved: &[SavedConnection]| -> Vec<String> {
            agentable(saved)
                .into_iter()
                .map(|agentable| agentable.name)
                .collect()
        };
        assert_eq!(names(std::slice::from_ref(&x)), ["Shop · dev"]);
        // Another called the same is added: neither is the bare name now.
        assert_eq!(
            names(&[x.clone(), y.clone()]),
            ["Shop · dev (aaaa1111)", "Shop · dev (bbbb2222)"]
        );
        // And the first removed: the bare name is the second's.
        assert_eq!(names(&[y]), ["Shop · dev"]);
    }

    #[tokio::test]
    async fn a_turn_is_kept_while_a_call_holds_it_whatever_the_policy_does() {
        let dir = tempfile::tempdir().unwrap();
        let spec = ConnectSpec::sqlite(bookshop(dir.path(), "bookshop.db"));
        let mut connection = saved("shop", "Bookshop", Environment::Dev, spec);
        connection.agents.timeout_secs = 1;
        let gateway = gateway(connection.clone());
        let stop = CancellationToken::new();
        let holding = gateway.open("shop", &stop).await.unwrap();
        // Off, and Read again, while the call holds the session.
        let mut off = connection.clone();
        off.agents.access = AgentAccess::Off;
        gateway.set_policy(agentable(&[off]), HostKeys::default());
        gateway.set_policy(agentable(&[connection]), HostKeys::default());
        // Every session closed, too.
        gateway.close_all();
        // Still one call at a time.
        assert!(matches!(
            gateway.open("shop", &stop).await,
            Err(Failure::Busy)
        ));
        let turn = Arc::clone(&lock(&gateway.inner.turns)[&ConnectionId("shop".into())]);
        drop(holding);
        // Let go, it is closed: every session was closed while it was held.
        assert!(turn.try_lock().unwrap().is_none());
        let next = gateway.open("shop", &stop).await.unwrap();
        let count = read(&next, Dialect::Sqlite, "SELECT count(*) FROM books").await;
        assert_eq!(the_int(&count.unwrap()), 12);
    }

    #[tokio::test]
    async fn a_connection_taken_away_or_changed_is_not_used_as_it_was() {
        let dir = tempfile::tempdir().unwrap();
        let first = bookshop(dir.path(), "first.db");
        // Another database altogether: the one the app's demo opens.
        let second = dir.path().join("second.db");
        tabletist_db::fixtures::write_sqlite_demo(&second).unwrap();
        let shop = |path: &Path| {
            saved(
                "shop",
                "Bookshop",
                Environment::Dev,
                ConnectSpec::sqlite(path),
            )
        };
        let gateway = gateway(shop(&first));
        let stop = CancellationToken::new();
        let session = gateway.open("shop", &stop).await.unwrap();
        let count = read(&session, Dialect::Sqlite, "SELECT count(*) FROM books").await;
        assert_eq!(the_int(&count.unwrap()), 12);
        drop(session);
        // Pointed at another file: opened again, on that file, which has
        // no books.
        gateway.set_policy(agentable(&[shop(&second)]), HostKeys::default());
        let session = gateway.open("shop", &stop).await.unwrap();
        let count = read(&session, Dialect::Sqlite, "SELECT count(*) FROM books").await;
        assert!(
            matches!(count, Err(Failure::Database(Error::Query { .. }))),
            "{count:?}"
        );
        drop(session);
        // Turned Off: gone.
        let mut off = shop(&second);
        off.agents.access = AgentAccess::Off;
        gateway.set_policy(agentable(&[off]), HostKeys::default());
        assert_eq!(gateway.connections(), []);
        assert!(matches!(
            gateway.open("shop", &stop).await,
            Err(Failure::Unavailable)
        ));
        let turn = Arc::clone(&lock(&gateway.inner.turns)[&ConnectionId("shop".into())]);
        assert!(turn.try_lock().unwrap().is_none(), "closed");
    }

    #[tokio::test]
    async fn a_stop_ends_a_statement_at_the_database_and_the_session_goes_on() {
        let dir = tempfile::tempdir().unwrap();
        let spec = ConnectSpec::sqlite(bookshop(dir.path(), "bookshop.db"));
        let gateway = gateway(saved("shop", "Bookshop", Environment::Dev, spec));
        let stop = CancellationToken::new();
        let session = gateway.open("shop", &stop).await.unwrap();
        let slow = slow();
        let started = Instant::now();
        let (ended, ()) = tokio::join!(read(&session, Dialect::Sqlite, &slow), async {
            tokio::time::sleep(Duration::from_millis(300)).await;
            stop.cancel();
        });
        assert!(
            matches!(ended, Err(Failure::Database(Error::Cancelled))),
            "{ended:?}"
        );
        assert!(started.elapsed() < Duration::from_secs(5));
        drop(session);
        let next = gateway
            .open("shop", &CancellationToken::new())
            .await
            .unwrap();
        let count = read(&next, Dialect::Sqlite, "SELECT count(*) FROM books").await;
        assert_eq!(the_int(&count.unwrap()), 12);
    }

    /// Waits until a statement reads the SQLite file at `path`: it holds
    /// the file's shared lock, so another connection that asks for the
    /// exclusive one, without waiting, is told the file is busy.
    async fn reading(path: PathBuf) {
        let deadline = Instant::now() + WAIT;
        loop {
            let path = path.clone();
            let busy = tokio::task::spawn_blocking(move || {
                let probe = rusqlite::Connection::open(&path).unwrap();
                probe.busy_timeout(Duration::ZERO).unwrap();
                match probe.execute_batch("BEGIN EXCLUSIVE; ROLLBACK") {
                    Ok(()) => false,
                    Err(rusqlite::Error::SqliteFailure(error, _)) => {
                        error.code == rusqlite::ErrorCode::DatabaseBusy
                    }
                    Err(error) => panic!("{error}"),
                }
            })
            .await
            .unwrap();
            if busy {
                return;
            }
            assert!(Instant::now() < deadline, "the statement never began");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    #[tokio::test]
    async fn a_statement_on_a_connection_turned_off_meanwhile_is_ended() {
        let dir = tempfile::tempdir().unwrap();
        let file = bookshop(dir.path(), "bookshop.db");
        let spec = ConnectSpec::sqlite(&file);
        let connection = saved("shop", "Bookshop", Environment::Dev, spec);
        let gateway = gateway(connection.clone());
        // Nobody stops the call: only the policy changes.
        let stop = CancellationToken::new();
        let session = gateway.open("shop", &stop).await.unwrap();
        let slow = slow();
        let started = Instant::now();
        // The policy changes once the statement is reading the file, and
        // not before: what is ended is a statement that runs.
        let (ended, ()) = tokio::join!(read(&session, Dialect::Sqlite, &slow), async {
            reading(file.clone()).await;
            let mut off = connection.clone();
            off.agents.access = AgentAccess::Off;
            gateway.set_policy(agentable(&[off]), HostKeys::default());
        });
        assert!(
            matches!(ended, Err(Failure::Database(Error::Cancelled))),
            "{ended:?}"
        );
        assert!(started.elapsed() < Duration::from_secs(5));
        drop(session);
        assert!(lock(&gateway.inner.holding).is_empty());
        // And it cannot be opened again.
        assert!(matches!(
            gateway.open("shop", &stop).await,
            Err(Failure::Unavailable)
        ));
        // A policy that leaves a held connection as it was ends nothing.
        gateway.set_policy(
            agentable(std::slice::from_ref(&connection)),
            HostKeys::default(),
        );
        let session = gateway.open("shop", &stop).await.unwrap();
        gateway.set_policy(agentable(&[connection]), HostKeys::default());
        let count = read(&session, Dialect::Sqlite, "SELECT count(*) FROM books").await;
        assert_eq!(the_int(&count.unwrap()), 12);
    }

    #[tokio::test]
    async fn a_read_whose_connection_was_taken_away_gives_no_answer() {
        let dir = tempfile::tempdir().unwrap();
        let spec = ConnectSpec::sqlite(bookshop(dir.path(), "bookshop.db"));
        let connection = saved("shop", "Bookshop", Environment::Dev, spec);
        let gateway = gateway(connection.clone());
        let stop = CancellationToken::new();
        let session = gateway.open("shop", &stop).await.unwrap();
        // Taken away, and given back as it was: the call that held it gives
        // no answer, however soon its statement ends.
        let mut off = connection.clone();
        off.agents.access = AgentAccess::Off;
        gateway.set_policy(agentable(&[off]), HostKeys::default());
        gateway.set_policy(agentable(&[connection]), HostKeys::default());
        let answered = read(&session, Dialect::Sqlite, "SELECT 1").await;
        assert!(
            matches!(answered, Err(Failure::Database(Error::Cancelled))),
            "{answered:?}"
        );
        // Work that has its answer already, as a statement that ended as
        // the policy changed has: it gives none either.
        let done = session.ended(None, async { Ok::<_, Error>(7) }).await;
        assert!(
            matches!(done, Err(Failure::Database(Error::Cancelled))),
            "{done:?}"
        );
    }

    #[tokio::test]
    async fn a_change_while_the_connection_opens_ends_the_call() {
        // A server that takes the connection and never answers: the open
        // waits there for as long as the test needs.
        let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = silent.local_addr().unwrap().port();
        let (mut spec, _) =
            ConnectSpec::from_url(&format!("postgres://shop@127.0.0.1:{port}/shop")).unwrap();
        spec.tls = tabletist_db::TlsMode::Disable;
        let connection = saved("silent", "Silent", Environment::Dev, spec);
        let gateway = gateway(connection.clone());
        let stop = CancellationToken::new();
        let opening = tokio::spawn({
            let gateway = gateway.clone();
            let stop = stop.clone();
            async move { gateway.open("silent", &stop).await.map(drop) }
        });
        // Among the calls a policy can end before it has connected.
        let deadline = Instant::now() + WAIT;
        while !lock(&gateway.inner.holding).contains_key(&ConnectionId("silent".into())) {
            assert!(Instant::now() < deadline, "the call was never held");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        // Off, and back as it was: the call ends all the same.
        let mut off = connection.clone();
        off.agents.access = AgentAccess::Off;
        gateway.set_policy(agentable(&[off]), HostKeys::default());
        gateway.set_policy(agentable(&[connection]), HostKeys::default());
        let opened = tokio::time::timeout(Duration::from_secs(5), opening)
            .await
            .expect("the open ended")
            .unwrap();
        assert!(matches!(opened, Err(Failure::Unavailable)), "{opened:?}");
        assert!(lock(&gateway.inner.holding).is_empty());
        drop(silent);
    }

    #[tokio::test]
    async fn a_connection_left_idle_is_closed_and_one_in_use_is_not() {
        let dir = tempfile::tempdir().unwrap();
        let spec = ConnectSpec::sqlite(bookshop(dir.path(), "bookshop.db"));
        let gateway = gateway(saved("shop", "Bookshop", Environment::Dev, spec));
        let stop = CancellationToken::new();
        let session = gateway.open("shop", &stop).await.unwrap();
        let turn = Arc::clone(&lock(&gateway.inner.turns)[&ConnectionId("shop".into())]);
        gateway.close_idle(Duration::ZERO);
        assert!(session.connection().is_ok(), "in use");
        drop(session);
        assert!(turn.try_lock().unwrap().is_some());
        gateway.close_idle(Duration::from_secs(60));
        assert!(turn.try_lock().unwrap().is_some(), "not idle so long yet");
        gateway.close_idle(Duration::ZERO);
        assert!(turn.try_lock().unwrap().is_none());
        // And opened again for the next call.
        assert!(gateway.open("shop", &stop).await.is_ok());
    }

    /// One line of the protocol, sent, and the answer to it, when it has an
    /// id.
    async fn said<R: tokio::io::AsyncBufRead + Unpin, W: tokio::io::AsyncWrite + Unpin>(
        lines: &mut tokio::io::Lines<R>,
        write: &mut W,
        message: serde_json::Value,
    ) -> Option<serde_json::Value> {
        write
            .write_all(format!("{message}\n").as_bytes())
            .await
            .unwrap();
        message.get("id")?;
        let line = lines.next_line().await.unwrap().unwrap();
        Some(serde_json::from_str(&line).unwrap())
    }

    #[tokio::test]
    async fn the_server_reads_the_bookshop_through_the_apps_gateway() {
        use serde_json::json;
        let dir = tempfile::tempdir().unwrap();
        let spec = ConnectSpec::sqlite(bookshop(dir.path(), "bookshop.db"));
        let gateway = gateway(saved("shop", "Bookshop", Environment::Dev, spec));
        let log = tabletist_access::Log::open(&dir.path().join("agents.sqlite3"))
            .unwrap()
            .log;
        let server = tabletist_access::Service::new(gateway, log.clone(), "test");
        let (ours, theirs) = tokio::io::duplex(1024 * 1024);
        let served = tokio::spawn({
            let server = server.clone();
            async move {
                let origin = tabletist_access::Origin {
                    transport: tabletist_access::Transport::Mcp,
                    project: None,
                };
                tabletist_mcp::serve(&server, theirs, origin).await;
            }
        });
        let (read, mut write) = tokio::io::split(ours);
        let mut lines = BufReader::new(read).lines();
        let started = said(
            &mut lines,
            &mut write,
            json!({
                "jsonrpc": "2.0",
                "id": 0,
                "method": "initialize",
                "params": {
                    "protocolVersion": "2025-11-25",
                    "capabilities": {},
                    "clientInfo": { "name": "claude-code", "version": "1" },
                },
            }),
        )
        .await;
        assert!(started.unwrap()["result"].is_object());
        said(
            &mut lines,
            &mut write,
            json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
        )
        .await;
        let call = |id: u64, name: &str, arguments: serde_json::Value| {
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": "tools/call",
                "params": { "name": name, "arguments": arguments },
            })
        };
        let listed = said(
            &mut lines,
            &mut write,
            call(1, "list_connections", json!({})),
        )
        .await;
        let text = listed.unwrap()["result"]["content"][0]["text"].clone();
        assert!(
            text.as_str()
                .unwrap()
                .contains("\"name\":\"Bookshop · dev\""),
            "{text}"
        );
        let arguments =
            json!({ "connection": "Bookshop · dev", "sql": "SELECT count(*) FROM books" });
        let ran = said(&mut lines, &mut write, call(2, "run_query", arguments)).await;
        let text = ran.unwrap()["result"]["content"][0]["text"].clone();
        assert!(text.as_str().unwrap().contains("\"rows\":[[12]]"), "{text}");
        write.shutdown().await.unwrap();
        served.await.unwrap();
        let entries = log.latest(10).await.unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].connection_id.as_deref(), Some("shop"));
    }

    #[test]
    fn the_backend_starts_and_stops_the_server_and_keeps_its_log_to_its_days() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("agents.sqlite3");
        // A call of long ago, and one of now.
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let log = Log::open(&path).unwrap().log;
            for at_ms in [
                1_000,
                i64::try_from(
                    SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .unwrap()
                        .as_millis(),
                )
                .unwrap(),
            ] {
                let entry = tabletist_access::Entry {
                    at_ms,
                    session: "s".into(),
                    agent: "a".into(),
                    transport: "stdio".into(),
                    tool: "list_connections".into(),
                    result: "ok".into(),
                    ..tabletist_access::Entry::default()
                };
                log.record(entry).await.unwrap();
            }
        });
        let mut backend = Backend::start_with(Waker::default(), Keyring::memory());
        backend.send(Command::Agents(AgentsCommand::Start {
            log: path.clone(),
            log_days: 30,
            endpoint: None,
        }));
        assert_eq!(
            match told(&mut backend, WAIT) {
                Some(Event::Agents(event)) => event,
                other => panic!("{other:?}"),
            },
            AgentsEvent::Started { kept_aside: None }
        );
        // Retention runs as the server starts.
        let deadline = Instant::now() + WAIT;
        let left = loop {
            let left = runtime.block_on(async {
                Log::open(&path)
                    .unwrap()
                    .log
                    .latest(10)
                    .await
                    .unwrap()
                    .len()
            });
            if left == 1 || Instant::now() > deadline {
                break left;
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        assert_eq!(left, 1, "the call of long ago is forgotten");
        backend.send(Command::Agents(AgentsCommand::Stop));
        assert!(matches!(
            told(&mut backend, WAIT),
            Some(Event::Agents(AgentsEvent::Stopped))
        ));
        // A log that cannot be made: the server does not start, and says
        // why.
        backend.send(Command::Agents(AgentsCommand::Start {
            log: dir.path().join("no-such-folder").join("agents.sqlite3"),
            log_days: 30,
            endpoint: None,
        }));
        match told(&mut backend, WAIT) {
            Some(Event::Agents(AgentsEvent::Failed(said))) => {
                assert!(
                    said.starts_with("the log of agents' calls could not be opened"),
                    "{said}"
                );
            }
            other => panic!("{other:?}"),
        }
    }

    /// A restart meets the endpoint's lock still held a moment, as a
    /// process being started holds it: the start waits it out and starts.
    /// A stop sent while it waits is answered at once, nothing being held
    /// meanwhile, and the start it overtook leaves nothing listening.
    #[cfg(unix)]
    #[test]
    fn a_restart_waits_out_a_lock_held_a_moment_and_a_stop_meanwhile_is_answered_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path().join("run");
        let path = dir.path().join("agents.sqlite3");
        let mut backend = Backend::start_with(Waker::default(), Keyring::memory());
        let start = |backend: &mut Backend| {
            backend.send(Command::Agents(AgentsCommand::Start {
                log: path.clone(),
                log_days: 30,
                endpoint: Some(at.clone()),
            }));
        };
        start(&mut backend);
        assert!(matches!(
            told(&mut backend, WAIT),
            Some(Event::Agents(AgentsEvent::Started { .. }))
        ));
        backend.send(Command::Agents(AgentsCommand::Stop));
        assert!(matches!(
            told(&mut backend, WAIT),
            Some(Event::Agents(AgentsEvent::Stopped))
        ));
        let hold = || {
            let held = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(at.join(crate::endpoint::LOCK))
                .unwrap();
            // As the app takes it: other tests start processes meanwhile.
            let deadline = Instant::now() + WAIT;
            while held.try_lock().is_err() {
                assert!(Instant::now() < deadline, "the lock was never let go");
                std::thread::sleep(Duration::from_millis(10));
            }
            held
        };
        // Let go after 300 ms: started.
        let held = hold();
        let letting_go = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            drop(held);
        });
        start(&mut backend);
        assert!(matches!(
            told(&mut backend, WAIT),
            Some(Event::Agents(AgentsEvent::Started { .. }))
        ));
        letting_go.join().unwrap();
        assert!(at.join(crate::endpoint::KEY).exists());
        backend.send(Command::Agents(AgentsCommand::Stop));
        assert!(matches!(
            told(&mut backend, WAIT),
            Some(Event::Agents(AgentsEvent::Stopped))
        ));
        // Held all along: a stop sent during the wait is answered well
        // within the grace.
        let held = hold();
        start(&mut backend);
        std::thread::sleep(Duration::from_millis(200));
        let asked = Instant::now();
        backend.send(Command::Agents(AgentsCommand::Stop));
        assert!(matches!(
            told(&mut backend, WAIT),
            Some(Event::Agents(AgentsEvent::Stopped))
        ));
        assert!(
            asked.elapsed() < Duration::from_millis(1000),
            "{:?}",
            asked.elapsed()
        );
        // The overtaken start says nothing, and listens nowhere.
        let after = told(&mut backend, Duration::from_secs(3));
        assert!(after.is_none(), "{after:?}");
        drop(held);
        assert!(!at.join(crate::endpoint::KEY).exists());
        assert!(!at.join(crate::endpoint::SOCKET).exists());
        assert!(!served_by_another(&at));
    }

    /// The worker's next word of the server, by `handle`'s own outbox:
    /// sessions, calls and proposals are said beside it.
    async fn worker_said(
        events: &std::sync::mpsc::Receiver<Event>,
        wait: Duration,
    ) -> Option<AgentsEvent> {
        let deadline = Instant::now() + wait;
        loop {
            while let Ok(event) = events.try_recv() {
                if let Event::Agents(
                    event @ (AgentsEvent::Started { .. }
                    | AgentsEvent::Failed(_)
                    | AgentsEvent::Stopped),
                ) = event
                {
                    return Some(event);
                }
            }
            if Instant::now() > deadline {
                return None;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// A restart replaces a running server: proposals are revoked before
    /// the old listener stops, nothing is approved while the new one waits
    /// for its folder's lock, and nothing after it fails to get it. Only
    /// a start that listens serves them again; a stop revokes them first.
    #[cfg(any(unix, windows))]
    #[tokio::test(flavor = "multi_thread")]
    async fn a_failed_restart_serves_no_proposal_and_a_stop_revokes_before_it_stops() {
        use tabletist_access::Gateway;
        use tabletist_access::proposals::{By, ProposalId, Status};
        use tabletist_db::proposal::{Change, Proposal, Request, Scalar};

        let dir = tempfile::tempdir().unwrap();
        let path = bookshop(dir.path(), "shop.sqlite3");
        let mut served = agentable(&[saved(
            "shop",
            "Shop",
            Environment::Dev,
            ConnectSpec::sqlite(&path),
        )])
        .pop()
        .unwrap();
        served.proposals = Some(crate::proposals::Proposals {
            tables: vec![crate::proposals::AllowedTable {
                table: tabletist_db::agent::TableName {
                    schema: Some("main".into()),
                    name: "orders".into(),
                },
                operations: vec![crate::proposals::Operation::Update],
            }],
            limits: crate::proposals::Limits::default(),
        });
        served.writable = true;
        let mut agents = Agents::new(Keyring::memory());
        agents.gateway.set_policy(vec![served], HostKeys::default());
        let gateway = agents.gateway.clone();
        let (sender, events) = std::sync::mpsc::channel();
        let outbox = crate::backend::Outbox {
            events: sender,
            waker: Waker::default(),
        };
        let log = dir.path().join("agents.sqlite3");
        let at = dir.path().join("run");
        let start = |agents: &mut Agents, endpoint: &Path| {
            agents.handle(
                AgentsCommand::Start {
                    log: log.clone(),
                    log_days: 30,
                    endpoint: Some(endpoint.to_owned()),
                },
                &outbox,
            );
        };
        let propose = || async {
            let listed = gateway.connections().pop().unwrap();
            let request = Request {
                schema: None,
                table: "orders".into(),
                changes: vec![Change::Update {
                    key: vec![("id".into(), Scalar::Int(12))],
                    set: vec![("phone".into(), Scalar::Null)],
                }],
            };
            let by = By::Program {
                session: "s1".into(),
                agent: "test".into(),
                project: None,
                transport: "cli".into(),
            };
            gateway
                .propose(
                    &listed,
                    "Phone of a closed order",
                    &Proposal::Changes(request),
                    &by,
                    &CancellationToken::new(),
                )
                .await
        };
        let waiting = || async {
            let id = ProposalId::parse(&propose().await.unwrap().proposal).unwrap();
            let digest = gateway.proposals().review(&id).unwrap().1;
            (id, digest)
        };
        let phones = || {
            let connection = rusqlite::Connection::open(&path).unwrap();
            let mut statement = connection
                .prepare("SELECT phone FROM orders ORDER BY id")
                .unwrap();
            statement
                .query_map([], |row| row.get::<_, Option<String>>(0))
                .unwrap()
                .map(Result::unwrap)
                .collect::<Vec<_>>()
        };
        let before = phones();

        start(&mut agents, &at);
        assert!(matches!(
            worker_said(&events, WAIT).await,
            Some(AgentsEvent::Started { .. })
        ));
        assert!(gateway.proposals().serving());
        let (pending, digest) = waiting().await;

        // Another holds the new folder's lock: the restart waits for it,
        // the old server already let go.
        let other = dir.path().join("other");
        std::fs::create_dir(&other).unwrap();
        let held = std::fs::File::create(other.join(crate::endpoint::LOCK)).unwrap();
        held.lock().unwrap();
        start(&mut agents, &other);
        let deadline = Instant::now() + WAIT;
        while gateway.proposals().serving() {
            assert!(Instant::now() < deadline, "still served while restarting");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(
            gateway.approve_proposal(&pending, &digest),
            Err(super::super::proposals::NotApproved::NotNow)
        );
        assert_eq!(
            gateway.proposals().status_now(&pending),
            Some(Status::Revoked)
        );
        match worker_said(&events, WAIT).await {
            Some(AgentsEvent::Failed(why)) => assert_eq!(why, crate::endpoint::ANOTHER_SERVES),
            other => panic!("{other:?}"),
        }
        // Failed: nothing listens, and nothing is served or approved.
        assert!(!gateway.proposals().serving());
        assert!(!at.join(crate::endpoint::SOCKET).exists());
        assert_eq!(
            gateway.approve_proposal(&pending, &digest),
            Err(super::super::proposals::NotApproved::NotNow)
        );
        assert_eq!(
            propose().await.unwrap_err().code,
            tabletist_access::code::PROPOSALS_OFF
        );
        assert_eq!(phones(), before);
        drop(held);

        // A start that listens serves proposals again: new ones only.
        start(&mut agents, &at);
        assert!(matches!(
            worker_said(&events, WAIT).await,
            Some(AgentsEvent::Started { .. })
        ));
        assert!(gateway.proposals().serving());
        assert_eq!(
            gateway.approve_proposal(&pending, &digest),
            Err(super::super::proposals::NotApproved::NotNow)
        );
        let (fresh, fresh_digest) = waiting().await;

        // A stop revokes before it stops: the one waiting is never written.
        agents.handle(AgentsCommand::Stop, &outbox);
        assert!(matches!(
            worker_said(&events, WAIT).await,
            Some(AgentsEvent::Stopped)
        ));
        assert!(!gateway.proposals().serving());
        assert_eq!(
            gateway.approve_proposal(&fresh, &fresh_digest),
            Err(super::super::proposals::NotApproved::NotNow)
        );
        assert_eq!(
            gateway.proposals().status_now(&fresh),
            Some(Status::Revoked)
        );
        assert_eq!(phones(), before);
    }

    /// Another Tabletist serves agents: this one's server does not start,
    /// and does not open the log the other has open, which one of another
    /// version would set aside.
    #[cfg(any(unix, windows))]
    #[test]
    fn a_start_where_another_tabletist_serves_agents_leaves_its_log_alone() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path().join("run");
        std::fs::create_dir(&at).unwrap();
        let another = std::fs::File::create(at.join(crate::endpoint::LOCK)).unwrap();
        another.lock().unwrap();
        let path = dir.path().join("agents.sqlite3");
        let mut backend = Backend::start_with(Waker::default(), Keyring::memory());
        backend.send(Command::Agents(AgentsCommand::Start {
            log: path.clone(),
            log_days: 30,
            endpoint: Some(at),
        }));
        match told(&mut backend, WAIT) {
            // Said as it is: the app puts its own words before it.
            Some(Event::Agents(AgentsEvent::Failed(said))) => {
                assert_eq!(said, crate::endpoint::ANOTHER_SERVES);
            }
            other => panic!("{other:?}"),
        }
        assert!(!path.exists());
    }

    #[test]
    fn a_connection_that_reaches_elsewhere_has_another_target() {
        let of = |saved: &[SavedConnection]| {
            let agentable = agentable(saved).remove(0);
            let listed = listed_of(&agentable).unwrap();
            assert_eq!(listed.target, agentable.target);
            listed.target
        };
        let mut spec = ConnectSpec::default();
        (spec.host, spec.user) = ("db.internal".into(), "ada".into());
        let shop = saved("shop", "Shop", Environment::Dev, spec);
        let here = of(std::slice::from_ref(&shop));
        let digest = here.clone().expect("a target");
        assert!(!digest.contains("db.internal") && !digest.contains("ada"));
        // What it is called, and what programs may read, reach nothing
        // else.
        let mut renamed = shop.clone();
        renamed.name = "Bookshop".into();
        renamed.agents.rows += 1;
        assert_eq!(of(&[renamed]), here);
        type Change = fn(&mut SavedConnection);
        let changes: [Change; 4] = [
            |saved| saved.spec.host = "db2.internal".into(),
            |saved| saved.spec.user = "eve".into(),
            |saved| saved.spec.database = "ledger".into(),
            |saved| saved.id = ConnectionId("other".into()),
        ];
        for change in changes {
            let mut elsewhere = shop.clone();
            change(&mut elsewhere);
            assert_ne!(of(&[elsewhere]), here);
        }
    }

    /// The reference and the label come after every field an export had,
    /// and nothing of a replay is among them.
    #[test]
    fn an_export_ends_with_reference_and_label_and_has_no_seal() {
        let reference = tabletist_access::Reference::new();
        let mut call = logged(1, "tabletist CLI", "ok", None);
        call.entry.tracking = tabletist_access::Tracking {
            reference: Some(reference.as_str().to_owned()),
            investigation: Some("late-orders".into()),
            replay: Some("private-replay".into()),
            seal: Some("private-seal".into()),
        };
        let fields = fields(&call.entry, None);
        assert_eq!(fields.len(), 24);
        assert!(!format!("{:?}", call.entry).contains("private-"));
        let names: Vec<&str> = fields.iter().map(|(name, _)| *name).collect();
        assert_eq!(names[21..], ["took_ms", "reference", "investigation"]);
        assert!(!names.contains(&"replay") && !names.contains(&"seal"));
        for format in [LogFormat::Csv, LogFormat::JsonLines] {
            let written = exported(std::slice::from_ref(&call), format);
            assert!(!written.contains("private-"), "{written}");
        }
        let csv = exported(std::slice::from_ref(&call), LogFormat::Csv);
        assert!(csv.ends_with(&format!(",4,{},late-orders\r\n", reference.as_str())));
        let lines = exported(&[call], LogFormat::JsonLines);
        let line: serde_json::Value = serde_json::from_str(lines.trim_end()).unwrap();
        assert_eq!(line["reference"], reference.as_str());
        assert_eq!(line["investigation"], "late-orders");
    }

    /// A call of the log, as an export reads it.
    fn logged(id: i64, agent: &str, result: &str, sql: Option<&str>) -> tabletist_access::Logged {
        tabletist_access::Logged {
            id,
            entry: tabletist_access::Entry {
                at_ms: 1_791_880_982_000 + id,
                session: "s1".into(),
                agent: agent.into(),
                transport: "stdio".into(),
                connection_id: Some("shop".into()),
                tool: "run_query".into(),
                sql: sql.map(str::to_owned),
                params: Some("[7,\"a\"]".into()),
                result: result.into(),
                rows: Some(3),
                took_ms: Some(4),
                ..tabletist_access::Entry::default()
            },
        }
    }

    #[test]
    fn an_export_is_csv_or_json_lines_by_the_name_chosen() {
        use std::path::Path;
        assert_eq!(LogFormat::of(Path::new("log.csv")), LogFormat::Csv);
        assert_eq!(LogFormat::of(Path::new("log.JSONL")), LogFormat::JsonLines);
        assert_eq!(LogFormat::of(Path::new("log.ndjson")), LogFormat::JsonLines);
        assert_eq!(LogFormat::of(Path::new("log")), LogFormat::Csv);
        // CSV: the names first; a field with a comma, a quote or a line
        // break quoted, its quotes doubled; nothing for nothing.
        let calls = [logged(
            1,
            "Claude, Code",
            "ok",
            Some("SELECT 'a'\n FROM \"t\""),
        )];
        assert_eq!(
            csv_head(),
            "at,at_ms,session,agent,project,transport,connection_id,connection,tool,sql,params,\
             request,result,code,message,ran_as,rows,matched,columns,bytes,masked,took_ms,\
             reference,investigation\r\n"
        );
        assert_eq!(
            exported(&calls, LogFormat::Csv),
            "2026-10-13T08:43:02.001Z,1791880982001,s1,\"Claude, Code\",,stdio,shop,,\
             run_query,\"SELECT 'a'\n FROM \"\"t\"\"\",\"[7,\"\"a\"\"]\",,ok,,,,3,,,,,4,,\r\n"
        );
        // JSON Lines: an object a line, its keys in the fields' order,
        // `null` for nothing, numbers as numbers, the values as the log
        // keeps them.
        let lines = exported(&calls, LogFormat::JsonLines);
        let start = r#"{"at":"2026-10-13T08:43:02.001Z","at_ms":1791880982001,"session":"s1","#;
        assert!(lines.starts_with(start), "{lines}");
        let line: serde_json::Value = serde_json::from_str(lines.trim_end()).unwrap();
        assert_eq!(line["agent"], "Claude, Code");
        assert_eq!(line["rows"], 3);
        assert_eq!(line["project"], serde_json::Value::Null);
        assert_eq!(line["params"], "[7,\"a\"]");
        assert_eq!(lines.lines().count(), 1);
        // A moment no clock can say has no `at`.
        let mut far = logged(2, "Cursor", "ok", None);
        far.entry.at_ms = i64::MAX;
        let lines = exported(std::slice::from_ref(&far), LogFormat::JsonLines);
        let line: serde_json::Value = serde_json::from_str(lines.trim_end()).unwrap();
        assert_eq!(line["at"], serde_json::Value::Null);
        assert!(exported(&[far], LogFormat::Csv).starts_with(&format!(",{},", i64::MAX)));
    }

    #[test]
    fn an_export_holds_every_call_the_filter_passes_the_newest_first_and_only_the_user_reads_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("agents.sqlite3");
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let log = Log::open(&path).unwrap().log;
            for (n, (agent, result)) in [
                ("Claude Code", "ok"),
                ("Cursor", "refused"),
                ("Claude Code", "refused"),
            ]
            .into_iter()
            .enumerate()
            {
                let call = logged(n as i64, agent, result, Some("SELECT 1"));
                log.record(call.entry).await.unwrap();
            }
            let filter = tabletist_access::LogFilter {
                connection: Some("shop".into()),
                result: Some("refused".into()),
                ..tabletist_access::LogFilter::default()
            };
            // Both formats, of the same calls.
            for name in ["out.csv", "out.jsonl"] {
                let to = dir.path().join(name);
                export_log(path.clone(), filter.clone(), to.clone())
                    .await
                    .unwrap();
                let text = std::fs::read_to_string(&to).unwrap();
                let agents: Vec<&str> = text
                    .lines()
                    .filter_map(|line| {
                        ["Cursor", "Claude Code"]
                            .into_iter()
                            .find(|agent| line.contains(agent))
                    })
                    .collect();
                assert_eq!(agents, ["Claude Code", "Cursor"], "{name}: {text}");
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let mode = std::fs::metadata(&to).unwrap().permissions().mode() & 0o777;
                    assert_eq!(mode, 0o600, "{name}");
                }
            }
            // Past a page: every call, each once, the newest first.
            for n in 0..2_500 {
                let call = logged(10 + n, "Claude Code", "error", Some("SELECT 2"));
                log.record(call.entry).await.unwrap();
            }
            let errors = tabletist_access::LogFilter {
                result: Some("error".into()),
                ..tabletist_access::LogFilter::default()
            };
            let to = dir.path().join("many.csv");
            export_log(path.clone(), errors, to.clone()).await.unwrap();
            let text = std::fs::read_to_string(&to).unwrap();
            let at: Vec<i64> = text
                .lines()
                .skip(1)
                .map(|line| line.split(',').nth(1).unwrap().parse().unwrap())
                .collect();
            assert_eq!(at.len(), 2_500);
            assert!(at.windows(2).all(|pair| pair[0] > pair[1]));
            // No log yet: a file of no calls.
            let to = dir.path().join("none.csv");
            let none = dir.path().join("none.sqlite3");
            export_log(none.clone(), filter, to.clone()).await.unwrap();
            assert_eq!(std::fs::read_to_string(&to).unwrap().lines().count(), 1);
            assert!(!none.exists());
        });
    }

    #[test]
    fn the_log_is_read_with_the_server_off_and_reading_it_makes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("agents.sqlite3");
        let mut backend = Backend::start_with(Waker::default(), Keyring::memory());
        let read = |backend: &mut Backend, connection: Option<&str>| {
            backend.send(Command::Agents(AgentsCommand::ReadLog {
                log: path.clone(),
                filter: tabletist_access::LogFilter::on(connection.map(str::to_owned)),
                before: None,
                asked: 7,
            }));
            match told(backend, WAIT) {
                Some(Event::Agents(AgentsEvent::LogRead { asked: 7, page })) => page.unwrap(),
                other => panic!("{other:?}"),
            }
        };
        // No log yet: an empty page, and no file made.
        assert_eq!(read(&mut backend, None), tabletist_access::Page::default());
        assert!(!path.exists());
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let log = Log::open(&path).unwrap().log;
            for on in ["shop", "ledger"] {
                let entry = tabletist_access::Entry {
                    at_ms: 1,
                    session: "s".into(),
                    agent: "Claude Code".into(),
                    transport: "stdio".into(),
                    connection_id: Some(on.into()),
                    tool: "run_query".into(),
                    result: "ok".into(),
                    ..tabletist_access::Entry::default()
                };
                log.record(entry).await.unwrap();
            }
        });
        let shop = read(&mut backend, Some("shop"));
        assert_eq!((shop.calls.len(), shop.total), (1, 1));
        assert_eq!(read(&mut backend, None).total, 2);
    }

    /// The investigations of one connection, or of them all: a label on
    /// two connections is two. With no log, none, and no file made.
    #[test]
    fn the_investigations_are_read_by_connection_and_make_no_log() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("agents.sqlite3");
        let mut backend = Backend::start_with(Waker::default(), Keyring::memory());
        let read = |backend: &mut Backend, connection: Option<&str>| {
            backend.send(Command::Agents(AgentsCommand::ReadInvestigations {
                log: path.clone(),
                connection: connection.map(str::to_owned),
                asked: 9,
            }));
            match told(backend, WAIT) {
                Some(Event::Agents(AgentsEvent::InvestigationsRead { asked: 9, groups })) => {
                    groups.unwrap()
                }
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(
            read(&mut backend, None),
            tabletist_access::Groups::default()
        );
        assert!(!path.exists());
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let log = Log::open(&path).unwrap().log;
            for (at_ms, on) in [(1, "shop"), (2, "shop"), (3, "ledger")] {
                let entry = tabletist_access::Entry {
                    at_ms,
                    connection_id: Some(on.into()),
                    tool: "run_query".into(),
                    result: "ok".into(),
                    tracking: tabletist_access::Tracking {
                        reference: Some(tabletist_access::Reference::new().as_str().into()),
                        investigation: Some("late-orders".into()),
                        ..tabletist_access::Tracking::default()
                    },
                    ..tabletist_access::Entry::default()
                };
                log.record(entry).await.unwrap();
            }
        });
        let counted = |groups: tabletist_access::Groups| -> Vec<(String, u64)> {
            groups
                .groups
                .into_iter()
                .map(|group| (group.connection_id, group.calls))
                .collect()
        };
        assert_eq!(
            counted(read(&mut backend, Some("shop"))),
            [("shop".to_owned(), 2)]
        );
        assert_eq!(
            counted(read(&mut backend, None)),
            [("ledger".to_owned(), 1), ("shop".to_owned(), 2)]
        );
    }

    #[test]
    fn a_server_says_its_sessions_as_it_starts() {
        let dir = tempfile::tempdir().unwrap();
        let mut backend = Backend::start_with(Waker::default(), Keyring::memory());
        backend.send(Command::Agents(AgentsCommand::Start {
            log: dir.path().join("agents.sqlite3"),
            log_days: 30,
            endpoint: None,
        }));
        // None yet, said without a change to wait for: a session that
        // opened before the app heard of the start is not missed.
        let mut sessions = None;
        while let Some(Event::Agents(event)) = backend.wait(WAIT) {
            if let AgentsEvent::Sessions(open) = event {
                sessions = Some(open);
                break;
            }
        }
        assert_eq!(sessions, Some(Vec::new()));
    }

    /// Every stop is answered, and calls off a start that is under way. Only
    /// one that ended a server says that one stopped, which is what is
    /// logged.
    #[test]
    fn a_stop_says_that_a_server_stopped_only_where_one_ran() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let dir = tempfile::tempdir().unwrap();
            let mut agents = Agents::new(Keyring::memory());
            let (sender, events) = std::sync::mpsc::channel();
            let outbox = crate::backend::Outbox {
                events: sender,
                waker: Waker::default(),
            };
            let start = || AgentsCommand::Start {
                log: dir.path().join("agents.sqlite3"),
                log_days: 30,
                endpoint: None,
            };
            let answered = async || {
                let said = worker_said(&events, WAIT).await;
                assert!(matches!(said, Some(AgentsEvent::Stopped)), "{said:?}");
            };
            // Nothing was ever started.
            assert!(!agents.stop(&outbox));
            answered().await;
            agents.handle(start(), &outbox);
            let said = worker_said(&events, WAIT).await;
            assert!(matches!(said, Some(AgentsEvent::Started { .. })));
            assert!(agents.stop(&outbox));
            answered().await;
            // Stopped already: answered, and none stopped.
            for _ in 0..2 {
                assert!(!agents.stop(&outbox));
                answered().await;
            }
            // Before the start had its turn: none ran, and none does.
            agents.handle(start(), &outbox);
            assert!(!agents.stop(&outbox));
            answered().await;
            tokio::task::yield_now().await;
            drop(agents.starting.lock().await);
            assert!(lock(&agents.running).is_none());
            assert!(worker_said(&events, Duration::ZERO).await.is_none());
        });
    }

    /// The stop comes while the first start opens its log and the second
    /// waits behind it. Both work off the runtime on its one blocking
    /// thread, which the test holds and lets go: what has run by each step
    /// is known, and not a matter of who is faster.
    #[test]
    fn starts_and_stops_one_after_another_leave_the_last_one_standing() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .max_blocking_threads(1)
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("agents.sqlite3");
            let mut agents = Agents::new(Keyring::memory());
            let (sender, events) = std::sync::mpsc::channel();
            let outbox = crate::backend::Outbox {
                events: sender,
                waker: Waker::default(),
            };
            let start = || AgentsCommand::Start {
                log: path.clone(),
                log_days: 30,
                endpoint: None,
            };
            // Takes the blocking thread in its turn: says when it has it, and
            // gives it back once the other end is dropped.
            let hold = || {
                let (tell, begun) = tokio::sync::oneshot::channel();
                let (release, held) = std::sync::mpsc::channel::<()>();
                tokio::task::spawn_blocking(move || {
                    let _ = tell.send(());
                    let _ = held.recv();
                });
                (tokio::time::timeout(WAIT, begun), release)
            };

            let (begun, first) = hold();
            begun.await.unwrap().unwrap();
            agents.handle(start(), &outbox);
            agents.handle(start(), &outbox);
            // Every task runs as far as it can: the first start asks whether
            // another serves, which waits for the thread.
            tokio::task::yield_now().await;
            assert!(agents.starting.try_lock().is_err());
            // That is answered, and the opening of the log waits in turn.
            let (begun, second) = hold();
            drop(first);
            begun.await.unwrap().unwrap();
            tokio::task::yield_now().await;
            assert!(agents.starting.try_lock().is_err());
            assert!(!path.exists());

            agents.handle(AgentsCommand::Stop, &outbox);
            // The log is opened after the stop, with no later start there is
            // to open it: the first had not ended when the stop came.
            let (begun, third) = hold();
            drop(second);
            begun.await.unwrap().unwrap();
            assert!(path.exists());

            agents.handle(start(), &outbox);
            tokio::task::yield_now().await;
            assert!(agents.starting.try_lock().is_err());
            drop(third);
            // Each start has its turn before this: none is left to speak.
            let _all = tokio::time::timeout(WAIT, agents.starting.lock())
                .await
                .unwrap();
            let said: Vec<_> = events
                .try_iter()
                .filter_map(|event| match event {
                    Event::Agents(AgentsEvent::Sessions(_) | AgentsEvent::Called(_)) => None,
                    Event::Agents(event) => Some(event),
                    other => panic!("{other:?}"),
                })
                .collect();
            assert_eq!(
                said,
                [
                    AgentsEvent::Stopped,
                    AgentsEvent::Started { kept_aside: None }
                ],
                "{said:?}"
            );
            assert!(lock(&agents.running).is_some());
            assert!(!dir.path().join("agents.sqlite3.bad").exists());
        });
    }

    /// The backend's next event but the sessions and the calls, which it
    /// says beside what the server does.
    fn told(backend: &mut Backend, wait: Duration) -> Option<Event> {
        loop {
            match backend.wait(wait)? {
                Event::Agents(AgentsEvent::Sessions(_) | AgentsEvent::Called(_)) => {}
                event => return Some(event),
            }
        }
    }

    /// A server's connection from a test URL, its password in the keyring.
    async fn on_a_server(url_variable: &str) -> Option<(AppGateway, Dialect)> {
        let Ok(url) = std::env::var(url_variable) else {
            eprintln!("skipped: {url_variable} is not set");
            return None;
        };
        let (mut spec, secrets) = ConnectSpec::from_url(&url).unwrap();
        spec.tls = tabletist_db::TlsMode::Disable;
        let dialect = spec.driver.dialect();
        let mut connection = saved("server", "Server", Environment::Dev, spec);
        connection.password = PasswordMode::Keyring;
        let keyring = Keyring::memory();
        let password = secrets.password.unwrap_or_default();
        keyring
            .write(&password_account(&connection.id), SecretString(password))
            .wait()
            .await
            .unwrap();
        let gateway = AppGateway::new(keyring);
        gateway.set_policy(agentable(&[connection]), HostKeys::default());
        Some((gateway, dialect?))
    }

    async fn the_password_is_the_keyrings_and_a_stop_reaches_the_server(
        url_variable: &str,
        slow: &str,
    ) {
        let Some((gateway, dialect)) = on_a_server(url_variable).await else {
            return;
        };
        let stop = CancellationToken::new();
        let session = gateway.open("server", &stop).await.unwrap();
        let one = read(&session, dialect, "SELECT 1").await.unwrap();
        assert_eq!(one.rows.len(), 1);
        let started = Instant::now();
        let (ended, ()) = tokio::join!(read(&session, dialect, slow), async {
            tokio::time::sleep(Duration::from_millis(500)).await;
            stop.cancel();
        });
        assert!(
            matches!(ended, Err(Failure::Database(Error::Cancelled))),
            "{ended:?}"
        );
        assert!(
            started.elapsed() < Duration::from_secs(8),
            "{:?}",
            started.elapsed()
        );
        drop(session);
        let next = gateway
            .open("server", &CancellationToken::new())
            .await
            .unwrap();
        assert!(read(&next, dialect, "SELECT 1").await.is_ok());
    }

    #[tokio::test]
    async fn on_postgres_a_session_that_was_lost_is_opened_again() {
        let Some((gateway, dialect)) = on_a_server("TABLETIST_TEST_PG_URL").await else {
            return;
        };
        let stop = CancellationToken::new();
        let session = gateway.open("server", &stop).await.unwrap();
        let pid = the_int(
            &read(&session, dialect, "SELECT pg_backend_pid()")
                .await
                .unwrap(),
        );
        drop(session);
        // Ended from another session, as a server restart or an admin
        // would.
        let url = std::env::var("TABLETIST_TEST_PG_URL").unwrap();
        let (mut spec, secrets) = ConnectSpec::from_url(&url).unwrap();
        spec.tls = tabletist_db::TlsMode::Disable;
        let admin = Connection::connect(&spec, &secrets).await.unwrap();
        let text = format!("SELECT pg_terminate_backend({pid})");
        let statements = tabletist_db::sql::statements(dialect, &text);
        admin
            .run_script(
                &statements,
                1,
                tabletist_db::ScriptMode::ReadOnly,
                &StopFlag::new(),
            )
            .await
            .unwrap();
        let session = gateway.open("server", &stop).await.unwrap();
        let lost = read(&session, dialect, "SELECT 1").await;
        assert!(
            matches!(lost, Err(Failure::Database(ref error)) if error.is_connection_lost()),
            "{lost:?}"
        );
        drop(session);
        // The next call has a session again.
        let session = gateway.open("server", &stop).await.unwrap();
        assert!(read(&session, dialect, "SELECT 1").await.is_ok());
    }

    #[tokio::test]
    async fn on_postgres_the_password_is_the_keyrings_and_a_stop_reaches_the_server() {
        the_password_is_the_keyrings_and_a_stop_reaches_the_server(
            "TABLETIST_TEST_PG_URL",
            "SELECT count(*) FROM generate_series(1, 2000000000)",
        )
        .await;
    }

    #[tokio::test]
    async fn on_mysql_the_password_is_the_keyrings_and_a_stop_reaches_the_server() {
        the_password_is_the_keyrings_and_a_stop_reaches_the_server(
            "TABLETIST_TEST_MYSQL_URL",
            "SELECT count(*) FROM information_schema.columns a, information_schema.columns b, \
             information_schema.columns c",
        )
        .await;
    }

    /// A Files connection attaching the Bookshop four ways: as it is, Off,
    /// with a table hidden, and with a column an administrator's rule
    /// masks. And two that can't be attached: one whose password is asked
    /// for on every connect, and one deleted.
    fn attaching_four() -> Vec<SavedConnection> {
        let postgres = |database: &str| ConnectSpec {
            driver: Driver::Postgres,
            host: "db.bookshop.test".into(),
            user: "reader".into(),
            database: database.into(),
            ..ConnectSpec::default()
        };
        let mut shown = saved(
            "dev",
            "Bookshop",
            Environment::Dev,
            postgres("bookshop_development"),
        );
        shown.password = PasswordMode::Keyring;
        let mut off = saved(
            "prod",
            "Bookshop",
            Environment::Production,
            postgres("bookshop_production"),
        );
        off.agents.access = AgentAccess::Off;
        let mut hides = saved(
            "staging",
            "Bookshop",
            Environment::Staging,
            postgres("bookshop_staging"),
        );
        hides.agents.tables = Tables::AllExcept(vec!["customers".parse().unwrap()]);
        let ruled = saved("ruled", "Reports", Environment::Dev, postgres("reports"));
        let mut asks = saved("asks", "Shop", Environment::Dev, postgres("shop"));
        asks.password = PasswordMode::Ask;
        let mut spec = ConnectSpec::files(tabletist_db::files::Source::Folder(
            "/data/bookshop-exports".into(),
        ));
        let attach = |connection: &str, name: &str| Attach {
            connection: connection.into(),
            name: name.into(),
        };
        spec.attach = vec![
            attach("dev", "bookshop_development"),
            attach("prod", "bookshop_production"),
            attach("staging", "bookshop_staging"),
            attach("ruled", "reports"),
            attach("asks", "shop"),
            attach("gone", "gone"),
        ];
        let files = saved("files", "Bookshop exports", Environment::Local, spec);
        vec![shown, off, hides, ruled, asks, files]
    }

    /// A Files connection whose file names a Redis one, by hand: Redis has
    /// no tables to join, and its keys are granted on their own.
    #[test]
    fn a_files_connection_attaches_no_redis() {
        let mut spec = ConnectSpec::files(tabletist_db::files::Source::Folder(
            "/data/bookshop-exports".into(),
        ));
        spec.attach = vec![Attach {
            connection: "cache".into(),
            name: "cache".into(),
        }];
        let redis = ConnectSpec::redis("127.0.0.1", 6379);
        let saved = [
            saved("cache", "Cache", Environment::Dev, redis),
            saved("files", "Exports", Environment::Local, spec),
        ];
        let mut connections = agentable(&saved);
        reach_attachments(&mut connections, &saved);
        assert!(connections.iter().all(|each| each.id.0 != "cache"));
        let files = connections.iter().find(|each| each.id.0 == "files");
        assert!(files.unwrap().attach.is_empty());
    }

    #[test]
    fn agents_reach_an_attachment_only_where_its_own_setting_lets_them_read_it_whole() {
        let saved = attaching_four();
        let mut connections = agentable(&saved);
        for agentable in &mut connections {
            if agentable.id.0 == "ruled" {
                agentable.sources.administrator = vec![tabletist_db::agent::Source {
                    tables: Tables::All,
                    masked: vec!["orders.email".parse().unwrap()],
                }];
            }
        }
        let files = connections
            .iter()
            .find(|each| each.id.0 == "files")
            .unwrap();
        let reached: Vec<(String, Result<String, LeftOut>)> =
            reaching(&files.spec.attach, &connections, &saved)
                .into_iter()
                .map(|(name, reached)| {
                    let id = reached.map(|to| to.saved.unwrap().id.0);
                    (name, id)
                })
                .collect();
        let pair = |name: &str, reached| (name.to_owned(), reached);
        // The one asked for on every connect and the deleted one can't be
        // attached at all: the Join section says so, not the Agents part.
        assert_eq!(
            reached,
            [
                pair("bookshop_development", Ok("dev".to_owned())),
                pair("bookshop_production", Err(LeftOut::Off)),
                pair("bookshop_staging", Err(LeftOut::Guards)),
                pair("reports", Err(LeftOut::Guards)),
            ]
        );
        reach_attachments(&mut connections, &saved);
        let attached: Vec<(&str, Vec<&str>)> = connections
            .iter()
            .map(|each| {
                let names = each.attach.iter().map(|to| to.name.as_str()).collect();
                (each.id.0.as_str(), names)
            })
            .collect();
        assert_eq!(
            attached,
            [
                ("dev", vec![]),
                ("staging", vec![]),
                ("ruled", vec![]),
                ("asks", vec![]),
                ("files", vec!["bookshop_development"]),
            ]
        );
        // What it attaches is the saved connection as agents get it, with
        // where its password is kept, never the password.
        let files = connections
            .iter()
            .find(|each| each.id.0 == "files")
            .unwrap();
        let dev = files.attach[0].saved.as_ref().unwrap();
        assert_eq!(dev.password, PasswordMode::Keyring);
        assert_eq!(dev.environment, Environment::Dev);
        assert_eq!(dev.spec.database, "bookshop_development");
    }

    #[test]
    fn a_published_attachment_is_left_out_on_every_engine_it_could_be() {
        let server = |driver: Driver, database: &str| ConnectSpec {
            driver,
            host: "db.bookshop.test".into(),
            user: "reader".into(),
            database: database.into(),
            ..ConnectSpec::default()
        };
        let mut each = vec![
            saved(
                "pg",
                "Bookshop",
                Environment::Dev,
                server(Driver::Postgres, "bookshop"),
            ),
            saved(
                "my",
                "Bookshop",
                Environment::Staging,
                server(Driver::MySql, "bookshop"),
            ),
            saved(
                "lite",
                "Bookshop",
                Environment::Production,
                ConnectSpec::sqlite("/tmp/bookshop.db"),
            ),
        ];
        for saved in &mut each {
            saved.agents.access = AgentAccess::Published;
        }
        let mut spec = ConnectSpec::files(tabletist_db::files::Source::Folder(
            "/data/bookshop-exports".into(),
        ));
        spec.attach = ["pg", "my", "lite"]
            .map(|id| Attach {
                connection: id.into(),
                name: id.into(),
            })
            .to_vec();
        each.push(saved("files", "Bookshop exports", Environment::Local, spec));
        let readable = agentable(&each);
        let files = readable.iter().find(|one| one.id.0 == "files").unwrap();
        let reached: Vec<(String, Result<String, LeftOut>)> =
            reaching(&files.spec.attach, &readable, &each)
                .into_iter()
                .map(|(name, reached)| (name, reached.map(|to| to.name)))
                .collect();
        for (name, reached) in &reached {
            assert_eq!(reached, &Err(LeftOut::Off), "{name}");
        }
        assert_eq!(reached.len(), 3);
        // And as the app works the policy out: nothing attached.
        let mut connections = readable.clone();
        reach_attachments_within(&mut connections, &readable, &each);
        let files = connections.iter().find(|one| one.id.0 == "files").unwrap();
        assert!(files.attach.is_empty());
    }

    #[test]
    fn a_files_session_reads_under_the_least_caps_of_what_it_attaches() {
        let saved = attaching_four();
        let mut connections = agentable(&saved);
        let caps = |rows, secs| Limits {
            rows,
            timeout: Duration::from_secs(secs),
        };
        for agentable in &mut connections {
            match agentable.id.0.as_str() {
                // The one reached caps rows lower, as an administrator's
                // rule on its host would have it.
                "dev" => agentable.limits = caps(100, 30),
                // Those left out don't count: agents don't read them here.
                "staging" => agentable.limits = caps(1, 1),
                "ruled" => {
                    agentable.limits = caps(1, 1);
                    agentable.sources.administrator = vec![tabletist_db::agent::Source {
                        tables: Tables::All,
                        masked: vec!["orders.email".parse().unwrap()],
                    }];
                }
                "files" => agentable.limits = caps(10_000, 20),
                _ => {}
            }
        }
        reach_attachments(&mut connections, &saved);
        let limits = |id: &str| {
            connections
                .iter()
                .find(|each| each.id.0 == id)
                .unwrap()
                .limits
        };
        assert_eq!(limits("files"), caps(100, 20));
        assert_eq!(limits("dev"), caps(100, 30));
    }

    #[tokio::test]
    async fn an_agent_s_files_session_attaches_only_what_agents_may_read() {
        let dir = tempfile::tempdir().unwrap();
        let exports = dir.path().join("exports");
        std::fs::create_dir(&exports).unwrap();
        tabletist_db::fixtures::write_bookshop_files(&exports).unwrap();
        let shop = saved(
            "shop",
            "Bookshop",
            Environment::Dev,
            ConnectSpec::sqlite(bookshop(dir.path(), "shop.sqlite3")),
        );
        let mut off = saved(
            "archive",
            "Archive",
            Environment::Production,
            ConnectSpec::sqlite(bookshop(dir.path(), "archive.sqlite3")),
        );
        off.agents.access = AgentAccess::Off;
        let mut spec = ConnectSpec::files(tabletist_db::files::Source::Folder(exports));
        spec.attach = vec![
            Attach {
                connection: "shop".into(),
                name: "shop".into(),
            },
            Attach {
                connection: "archive".into(),
                name: "archive".into(),
            },
        ];
        let files = saved("files", "Bookshop exports", Environment::Local, spec);
        let all = [shop, off, files];
        let mut connections = agentable(&all);
        reach_attachments(&mut connections, &all);
        let gateway = AppGateway::new(Keyring::memory());
        gateway.set_policy(connections, HostKeys::default());
        let stop = CancellationToken::new();
        let session = gateway.open("files", &stop).await.unwrap();
        assert_eq!(session.connection().unwrap().access(), Access::ReadOnly);
        let schemas = session.schemas().await.unwrap();
        assert_eq!(schemas.names, ["main", "bookshop", "shop"]);
        // A file's table and the attached database's, in one read.
        let joined = read(
            &session,
            Dialect::DuckDb,
            "SELECT count(*) FROM bookshop.order_items i JOIN shop.books b ON b.id = i.book_id",
        )
        .await;
        assert!(the_int(&joined.unwrap()) > 0);
        // The one agents may not read isn't in the session at all.
        let refused = read(
            &session,
            Dialect::DuckDb,
            "SELECT count(*) FROM archive.books",
        )
        .await;
        assert!(
            matches!(&refused, Err(Failure::Database(error)) if error.to_string().contains("archive")),
            "{refused:?}"
        );
    }
}

#[cfg(test)]
mod operation_tests {
    use std::path::Path;

    use tabletist_db::Dialect;
    use tabletist_db::agent::check_read;

    use super::*;
    use crate::connections::Agents as AgentSettings;
    use crate::env::Environment;

    fn shop(dir: &Path, id: &str, file: &str) -> SavedConnection {
        let path = dir.join(file);
        if !path.exists() {
            tabletist_db::fixtures::write_sqlite_bookshop(&path).unwrap();
        }
        SavedConnection {
            id: ConnectionId(id.into()),
            name: id.into(),
            group: None,
            environment: Environment::Dev,
            read_only: Some(false),
            password: PasswordMode::None,
            ssh_secret: PasswordMode::None,
            password_command: Vec::new(),
            onepassword: None,
            spec: ConnectSpec::sqlite(path),
            agents: AgentSettings {
                access: AgentAccess::Published,
                ..AgentSettings::default()
            },
        }
    }

    fn approved(
        connection: &str,
        token: &str,
        query: &str,
        name: &str,
    ) -> tabletist_access::Approved {
        tabletist_access::Approved {
            publication: format!("pub_{token:0>32}"),
            query: query.into(),
            connection: connection.into(),
            revision: 1,
            name: name.into(),
            title: String::new(),
            description: String::new(),
            parameters: Vec::new(),
            slots: Vec::new(),
            sql: slow(),
            dialect: Dialect::Sqlite,
            columns: Vec::new(),
            limits: Limits {
                rows: 500,
                timeout: Duration::from_secs(60),
            },
        }
    }

    /// `saved` offered at Published, with `operations` in force.
    fn offering_of(saved: &SavedConnection, operations: &[tabletist_access::Approved]) -> Offering {
        Offering {
            agentable: offering(std::slice::from_ref(saved)).remove(0),
            level: tabletist_access::Level::Published,
            operations: operations
                .iter()
                .map(|approved| Operation {
                    approved: approved.clone(),
                    attached: Vec::new(),
                })
                .collect(),
        }
    }

    /// A statement that takes minutes.
    fn slow() -> String {
        let tables: Vec<String> = (1..=6).map(|n| format!("order_items t{n}")).collect();
        let sum: Vec<String> = (1..=6).map(|n| format!("t{n}.quantity")).collect();
        format!(
            "SELECT count(*) FROM {} WHERE {} < 0",
            tables.join(", "),
            sum.join(" + ")
        )
    }

    const TOKEN: &str = "a1";

    /// Each way a publication can stop being the one a call runs, as the
    /// policy the app then sends.
    fn changes(dir: &Path) -> Vec<(&'static str, Vec<Agentable>, Vec<Offering>)> {
        let ours = shop(dir, "shop", "bookshop.db");
        let first = approved("shop", TOKEN, "q1", "monthly_revenue");
        let mut again = first.clone();
        again.publication = format!("pub_{:0>32}", "b2");
        again.revision = 2;
        let mut remade = approved("shop", "c3", "q2", "monthly_revenue");
        remade.revision = 3;
        let mut renamed = again.clone();
        renamed.publication = format!("pub_{:0>32}", "d4");
        renamed.name = "revenue_by_month".into();
        let other = shop(dir, "other", "other.db");
        let moved = approved("other", "e5", "q1", "monthly_revenue");
        let mut retargeted = ours.clone();
        retargeted.spec = ConnectSpec::sqlite(dir.join("elsewhere.db"));
        let _ = shop(dir, "elsewhere", "elsewhere.db");
        let mut loosened = offering_of(&ours, std::slice::from_ref(&first));
        loosened.agentable.sources.person.tables =
            tabletist_db::agent::Tables::AllExcept(vec!["customers".parse().unwrap()]);
        let guarded = loosened.clone();
        loosened.agentable.sources = Sources::default();
        vec![
            ("unpublished", Vec::new(), vec![offering_of(&ours, &[])]),
            (
                "republished",
                Vec::new(),
                vec![offering_of(&ours, &[again])],
            ),
            (
                "deleted and made again",
                Vec::new(),
                vec![offering_of(&ours, &[remade])],
            ),
            ("renamed", Vec::new(), vec![offering_of(&ours, &[renamed])]),
            (
                "its name moved to another connection",
                Vec::new(),
                vec![offering_of(&ours, &[]), offering_of(&other, &[moved])],
            ),
            (
                "retargeted",
                Vec::new(),
                vec![offering_of(&retargeted, std::slice::from_ref(&first))],
            ),
            ("guards loosened", Vec::new(), vec![loosened]),
            ("guards changed", Vec::new(), vec![guarded]),
            ("level lowered to Off", Vec::new(), Vec::new()),
            ("server off", Vec::new(), Vec::new()),
        ]
    }

    /// A gateway offering `monthly_revenue` on the shop, guarded as
    /// `guarded` says.
    fn gateway(dir: &Path, guarded: bool) -> AppGateway {
        let ours = shop(dir, "shop", "bookshop.db");
        let mut offered = offering_of(&ours, &[approved("shop", TOKEN, "q1", "monthly_revenue")]);
        if guarded {
            offered.agentable.sources.person.tables =
                tabletist_db::agent::Tables::AllExcept(vec!["customers".parse().unwrap()]);
        }
        let gateway = AppGateway::new(Keyring::memory());
        gateway.set_policies(Vec::new(), vec![offered], HostKeys::default());
        gateway
    }

    fn token() -> String {
        format!("pub_{TOKEN:0>32}")
    }

    #[tokio::test]
    async fn a_run_that_waits_for_its_turn_runs_nothing_that_was_taken_away() {
        let dir = tempfile::tempdir().unwrap();
        for (change, connections, offered) in changes(dir.path()) {
            let gateway = gateway(dir.path(), change == "guards loosened");
            let stop = CancellationToken::new();
            let holding = gateway
                .open_operation("shop", &token(), &stop)
                .await
                .unwrap();
            let token = token();
            let (waited, ()) = tokio::join!(gateway.open_operation("shop", &token, &stop), async {
                tokio::time::sleep(Duration::from_millis(50)).await;
                gateway.set_policies(connections, offered, HostKeys::default());
                drop(holding);
            });
            assert!(matches!(waited, Err(Failure::Unavailable)), "{change}");
        }
    }

    #[tokio::test]
    async fn a_run_under_way_is_ended_when_its_publication_is_taken_away() {
        let dir = tempfile::tempdir().unwrap();
        for (change, connections, offered) in changes(dir.path()) {
            let gateway = gateway(dir.path(), change == "guards loosened");
            let stop = CancellationToken::new();
            let session = gateway
                .open_operation("shop", &token(), &stop)
                .await
                .unwrap();
            let read = check_read(Dialect::Sqlite, &slow(), &[]).unwrap();
            let limits = Limits {
                rows: 500,
                timeout: Duration::from_secs(60),
            };
            let none = Sources::default();
            let (answer, ()) = tokio::join!(session.read(&read, limits, &none), async {
                tokio::time::sleep(Duration::from_millis(100)).await;
                gateway.set_policies(connections, offered, HostKeys::default());
            });
            assert!(
                matches!(answer, Err(Failure::Database(Error::Cancelled))),
                "{change}: {answer:?}"
            );
        }
    }

    /// A keyring that counts its reads: each is a session opened, with no
    /// shell or command, so on every platform.
    struct Counted(Arc<std::sync::atomic::AtomicUsize>);

    impl crate::secrets::SecretStore for Counted {
        fn read(&mut self, _account: &str) -> Result<Option<String>, crate::secrets::SecretError> {
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(Some("t0ken".into()))
        }

        fn write(&mut self, _: &str, _: &str) -> Result<(), crate::secrets::SecretError> {
            Ok(())
        }

        fn delete(&mut self, _: &str) -> Result<(), crate::secrets::SecretError> {
            Ok(())
        }
    }

    /// Two publications on one connection that differ in their limits
    /// alone, and a read of the connection with its own: one session
    /// serves them all, and its password is read once.
    #[tokio::test]
    async fn runs_that_differ_in_their_limits_alone_share_one_session() {
        let dir = tempfile::tempdir().unwrap();
        let reads = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let opened = || reads.load(std::sync::atomic::Ordering::SeqCst);
        let mut ours = shop(dir.path(), "shop", "bookshop.db");
        ours.password = PasswordMode::Keyring;
        let wide = approved("shop", TOKEN, "q1", "monthly_revenue");
        let mut narrow = approved("shop", "f6", "q2", "top_customers");
        narrow.limits = Limits {
            rows: 5,
            timeout: Duration::from_secs(5),
        };
        let mut read = offering_of(&ours, &[]).agentable;
        read.limits = Limits {
            rows: 50,
            timeout: Duration::from_secs(20),
        };
        let gateway = AppGateway::new(Keyring::start(Counted(Arc::clone(&reads))));
        gateway.set_policies(
            vec![read],
            vec![offering_of(&ours, &[wide.clone(), narrow.clone()])],
            HostKeys::default(),
        );
        let stop = CancellationToken::new();
        for publication in [&wide, &narrow, &wide, &narrow] {
            let session = gateway
                .open_operation("shop", &publication.publication, &stop)
                .await
                .unwrap();
            drop(session);
            drop(gateway.open("shop", &stop).await.unwrap());
        }
        assert_eq!(opened(), 1);
        // Anything else that opens it changed: opened again.
        ours.password_command = vec!["unused".into()];
        gateway.set_policies(
            Vec::new(),
            vec![offering_of(&ours, std::slice::from_ref(&wide))],
            HostKeys::default(),
        );
        drop(
            gateway
                .open_operation("shop", &wide.publication, &stop)
                .await
                .unwrap(),
        );
        assert_eq!(opened(), 2);
    }

    #[tokio::test]
    async fn a_run_goes_on_where_nothing_of_its_publication_changed() {
        let dir = tempfile::tempdir().unwrap();
        let gateway = gateway(dir.path(), false);
        let ours = shop(dir.path(), "shop", "bookshop.db");
        let first = approved("shop", TOKEN, "q1", "monthly_revenue");
        let stop = CancellationToken::new();
        let session = gateway
            .open_operation("shop", &token(), &stop)
            .await
            .unwrap();
        // Another publication on the connection comes and goes: this one is
        // as it was, and its call is not ended.
        let other = approved("shop", "f6", "q9", "other_query");
        gateway.set_policies(
            Vec::new(),
            vec![offering_of(&ours, &[first.clone(), other])],
            HostKeys::default(),
        );
        let read = check_read(Dialect::Sqlite, "SELECT count(*) FROM books", &[]).unwrap();
        let limits = Limits {
            rows: 500,
            timeout: Duration::from_secs(10),
        };
        assert!(
            session
                .read(&read, limits, &Sources::default())
                .await
                .is_ok()
        );
        // A publication is never opened on another connection's turn.
        drop(session);
        assert!(matches!(
            gateway.open_operation("other", &token(), &stop).await,
            Err(Failure::Unavailable)
        ));
        // The service's SQL half knows nothing of a Published connection.
        assert!(gateway.connections().is_empty());
        assert!(matches!(
            gateway.open("shop", &stop).await,
            Err(Failure::Unavailable)
        ));
        assert_eq!(gateway.offered()[0].operations.len(), 2);
    }

    #[test]
    fn a_statement_that_fails_its_checks_is_not_offered_and_is_parsed_once() {
        let dir = tempfile::tempdir().unwrap();
        let ours = shop(dir.path(), "shop", "bookshop.db");
        let statement = |token: &str, sql: &str, slots: Vec<usize>| {
            let mut approved = approved("shop", token, token, token);
            approved.sql = sql.into();
            approved.slots = slots;
            approved
        };
        let reads = statement("a1", "SELECT count(*) FROM orders", Vec::new());
        let operations = [
            reads.clone(),
            statement("b2", "DELETE FROM orders", Vec::new()),
            // A slot the statement does not have, and one it has unsaid.
            statement("c3", "SELECT title FROM books", vec![0]),
            statement("d4", "SELECT title FROM books WHERE id = ?", Vec::new()),
            statement("e5", "EXPLAIN SELECT 1", Vec::new()),
            statement("f6", "SELECT title FROM books WHERE id = ?", vec![0]),
        ];
        // On MySQL and MariaDB a decimal's placeholder is cast to the
        // DECIMAL it is compared at: one published bare is paused.
        let priced = |token: &str, sql: &str| {
            let mut approved = statement(token, sql, vec![0]);
            approved.dialect = Dialect::MySql;
            approved.parameters = vec![tabletist_access::contract::Parameter {
                name: "total".into(),
                kind: tabletist_access::contract::ParamType::Decimal,
                description: String::new(),
                nullable: false,
                choices: None,
            }];
            approved
        };
        let operations = [
            operations.to_vec(),
            vec![
                priced("g7", "SELECT id FROM orders WHERE total = ?"),
                priced(
                    "h8",
                    "SELECT id FROM orders WHERE total = CAST(? AS DECIMAL(10,2))",
                ),
            ],
        ]
        .concat();
        let gateway = AppGateway::new(Keyring::memory());
        gateway.set_policies(
            Vec::new(),
            vec![offering_of(&ours, &operations)],
            HostKeys::default(),
        );
        let names = |gateway: &AppGateway| -> Vec<String> {
            gateway.offered()[0]
                .operations
                .iter()
                .map(|approved| approved.name.clone())
                .collect()
        };
        assert_eq!(names(&gateway), ["a1", "f6", "h8"]);
        assert_eq!(lock(&gateway.inner.checked).len(), operations.len());
        // The same token with another statement is checked again, never
        // taken for the one that passed.
        let mut swapped = reads;
        swapped.sql = "DELETE FROM orders".into();
        gateway.set_policies(
            Vec::new(),
            vec![offering_of(&ours, &[swapped])],
            HostKeys::default(),
        );
        assert!(names(&gateway).is_empty());
        // What is no longer offered is forgotten.
        assert_eq!(lock(&gateway.inner.checked).len(), 1);
    }

    /// Sends `request` to a command-line session of revision 3 of
    /// `server`, and reads its answer.
    async fn line(
        server: &tabletist_access::Service<AppGateway>,
        request: &tabletist_access::wire::Request,
    ) -> serde_json::Value {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let (mut ours, theirs) = tokio::io::duplex(1 << 20);
        let served = tokio::spawn({
            let server = server.clone();
            async move {
                let origin = tabletist_access::Origin {
                    transport: tabletist_access::Transport::Cli,
                    project: None,
                };
                server.serve_cli_at(theirs, origin, 3).await;
            }
        });
        let mut sent = serde_json::to_vec(request).unwrap();
        sent.push(b'\n');
        ours.write_all(&sent).await.unwrap();
        let mut answer = Vec::new();
        ours.read_to_end(&mut answer).await.unwrap();
        served.await.unwrap();
        serde_json::from_slice(&answer).unwrap()
    }

    /// A Files connection agents may read attaches a SQLite Bookshop
    /// agents may read and one that offers only its published queries:
    /// through the service and the app's gateway, the second is never in
    /// the Files session, and is reached only by its own publication.
    #[tokio::test]
    async fn a_files_connection_never_attaches_one_that_offers_only_published_queries() {
        use tabletist_access::wire::{Request, RunAsked};
        let dir = tempfile::tempdir().unwrap();
        let exports = dir.path().join("exports");
        std::fs::create_dir(&exports).unwrap();
        tabletist_db::fixtures::write_bookshop_files(&exports).unwrap();
        let mut readable_shop = shop(dir.path(), "shop", "shop.sqlite3");
        readable_shop.agents.access = AgentAccess::Read;
        let published = shop(dir.path(), "published", "published.sqlite3");
        let mut spec = ConnectSpec::files(tabletist_db::files::Source::Folder(exports));
        spec.attach = vec![
            Attach {
                connection: "shop".into(),
                name: "shop".into(),
            },
            Attach {
                connection: "published".into(),
                name: "published".into(),
            },
        ];
        let mut files = shop(dir.path(), "files", "unused.sqlite3");
        files.spec = spec;
        files.agents.access = AgentAccess::Read;
        let shown = [readable_shop, published.clone(), files];
        // As the app works the policy out (`App::programs`).
        let mut readable = agentable(&shown);
        let reachable = readable.clone();
        reach_attachments_within(&mut readable, &reachable, &shown);
        let mut counted = approved("published", "a1", "q1", "book_count");
        counted.sql = "SELECT count(*) AS n FROM books".into();
        // An expression: SQLite names no type, so the name is compared.
        counted.columns = vec![tabletist_access::ApprovedColumn {
            name: "n".into(),
            kind: "integer".into(),
        }];
        let gateway = AppGateway::new(Keyring::memory());
        gateway.set_policies(
            readable.clone(),
            vec![offering_of(&published, std::slice::from_ref(&counted))],
            HostKeys::default(),
        );
        let attached: Vec<&str> = readable
            .iter()
            .find(|each| each.id.0 == "files")
            .unwrap()
            .attach
            .iter()
            .map(|to| to.name.as_str())
            .collect();
        assert_eq!(attached, ["shop"]);
        // The names programs call them by.
        let name_of = |id: &str| -> String {
            offering(&shown)
                .into_iter()
                .find(|each| each.id.0 == id)
                .unwrap()
                .name
        };
        let (files, published) = (name_of("files"), name_of("published"));
        let log = Log::open(&dir.path().join("agents.sqlite3")).unwrap().log;
        let server = tabletist_access::Service::new(gateway, log, "0.0.0-test");
        let schemas = line(
            &server,
            &Request::Schemas {
                connection: files.clone(),
            },
        )
        .await;
        assert_eq!(
            schemas["schemas"]["names"],
            serde_json::json!(["main", "bookshop", "shop"]),
            "{schemas}"
        );
        let query = |sql: &str| Request::Query {
            connection: files.clone(),
            sql: sql.into(),
            params: Vec::new(),
            asked: tabletist_access::Asked::default(),
        };
        let joined = line(&server, &query("SELECT count(*) AS n FROM shop.books")).await;
        assert_eq!(joined["answer"], "rows", "{joined}");
        // Named as the Files connection would attach it: not there.
        let through = line(&server, &query("SELECT count(*) AS n FROM published.books")).await;
        assert_eq!(through["answer"], "refused", "{through}");
        // Nor by its own name, for SQL.
        let direct = line(
            &server,
            &Request::Query {
                connection: published.clone(),
                sql: "SELECT count(*) FROM books".into(),
                params: Vec::new(),
                asked: tabletist_access::Asked::default(),
            },
        )
        .await;
        assert_eq!(direct["code"], "operations_only", "{direct}");
        // Its publication runs.
        let ran = line(
            &server,
            &Request::Run(RunAsked {
                connection: published.clone(),
                query: "book_count".into(),
                publication: counted.publication.clone(),
                values: tabletist_access::wire::Values::default(),
                asked: tabletist_access::Asked::default(),
            }),
        )
        .await;
        assert_eq!(ran["answer"], "ran", "{ran}");
    }

    /// The Bookshop's files at Read, attaching the SQLite Bookshop as
    /// `shop`, under one administrator's `rule`: what a program is told by
    /// the service, as the app's gateway serves it.
    async fn ruled_files(
        dir: &Path,
        rule: tabletist_db::agent::Source,
    ) -> (tabletist_access::Service<AppGateway>, String) {
        let exports = dir.join("exports");
        std::fs::create_dir(&exports).unwrap();
        tabletist_db::fixtures::write_bookshop_files(&exports).unwrap();
        let mut attached = shop(dir, "shop", "shop.sqlite3");
        attached.agents.access = AgentAccess::Read;
        let mut files = shop(dir, "files", "unused.sqlite3");
        files.spec = ConnectSpec::files(tabletist_db::files::Source::Folder(exports));
        files.spec.attach = vec![Attach {
            connection: "shop".into(),
            name: "shop".into(),
        }];
        files.agents.access = AgentAccess::Read;
        let shown = [attached, files];
        let mut readable = agentable(&shown);
        for each in &mut readable {
            if each.id.0 == "files" {
                each.sources.administrator = vec![rule.clone()];
            }
        }
        reach_attachments(&mut readable, &shown);
        let name = readable
            .iter()
            .find(|each| each.id.0 == "files")
            .unwrap()
            .name
            .clone();
        let gateway = AppGateway::new(Keyring::memory());
        gateway.set_policy(readable, HostKeys::default());
        let log = Log::open(&dir.join("agents.sqlite3")).unwrap().log;
        (
            tabletist_access::Service::new(gateway, log, "0.0.0-test"),
            name,
        )
    }

    /// A rule that hides or masks something on a Files connection leaves it
    /// out of what programs are told of the schema, and closes no more of
    /// it than that; SQL stays refused, whatever it reads.
    #[tokio::test]
    async fn a_rule_on_a_files_connection_leaves_the_schema_without_what_it_hides() {
        use tabletist_access::wire::Request;
        use tabletist_db::agent::{Source, Tables};
        let except = |names: &[&str]| Source {
            tables: Tables::AllExcept(names.iter().map(|name| name.parse().unwrap()).collect()),
            masked: Vec::new(),
        };
        let only = |names: &[&str]| Source {
            tables: Tables::Only(names.iter().map(|name| name.parse().unwrap()).collect()),
            masked: Vec::new(),
        };
        let masks = |name: &str| Source {
            tables: Tables::All,
            masked: vec![name.parse().unwrap()],
        };
        // Each rule, what `main` and `shop` lose or alone keep by it, and
        // the table described after.
        for (rule, gone, kept) in [
            (
                except(&["main.customers"]),
                &["main.customers", "shop.customer_names"][..],
                &["main.books", "shop.customers", "bookshop.order_items"][..],
            ),
            (
                except(&["shop.customers"]),
                &["shop.customers", "shop.customer_names"],
                &["main.customers", "shop.books"],
            ),
            (
                masks("shop.customers.email"),
                &["shop.customer_names"],
                &["main.customers", "shop.customers", "shop.books"],
            ),
            (
                masks("main.customers.email"),
                &["shop.customer_names"],
                &["main.customers", "shop.customers"],
            ),
            (
                only(&["shop.books", "shop.customer_names"]),
                &["main.books", "shop.customers", "shop.customer_names"],
                &["shop.books"],
            ),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let said = format!("{rule:?}");
            let masked = rule.masked.first().map(ToString::to_string);
            let (server, files) = ruled_files(dir.path(), rule).await;
            let mut listed = Vec::new();
            for schema in ["main", "bookshop", "shop"] {
                let tables = Request::Tables {
                    connection: files.clone(),
                    schema: Some(schema.into()),
                };
                let answer = line(&server, &tables).await;
                assert_eq!(answer["answer"], "tables", "{said}: {answer}");
                for table in answer["tables"].as_array().unwrap() {
                    listed.push(format!("{schema}.{}", table["name"].as_str().unwrap()));
                }
            }
            for table in gone {
                assert!(
                    !listed.iter().any(|name| name == table),
                    "{said}: {listed:?}"
                );
                let answer = line(
                    &server,
                    &Request::Describe {
                        connection: files.clone(),
                        table: (*table).into(),
                    },
                )
                .await;
                assert_eq!(answer["code"], "table_hidden", "{said}: {answer}");
            }
            for table in kept {
                assert!(
                    listed.iter().any(|name| name == table),
                    "{said}: {listed:?}"
                );
                let answer = line(
                    &server,
                    &Request::Describe {
                        connection: files.clone(),
                        table: (*table).into(),
                    },
                )
                .await;
                assert_eq!(answer["answer"], "described", "{said}: {answer}");
                for column in answer["table"]["columns"].as_array().unwrap() {
                    let name = format!("{table}.{}", column["name"].as_str().unwrap());
                    assert_eq!(column["masked"], masked.as_deref() == Some(&name), "{name}");
                    assert!(column["default"].is_null(), "{column}");
                }
            }
            for sql in ["SELECT 1 AS one", "SELECT title FROM shop.books"] {
                let query = Request::Query {
                    connection: files.clone(),
                    sql: sql.into(),
                    params: Vec::new(),
                    asked: tabletist_access::Asked::default(),
                };
                let answer = line(&server, &query).await;
                assert_eq!(answer["code"], "connection_unavailable", "{said}: {answer}");
                assert!(
                    answer["message"]
                        .as_str()
                        .unwrap()
                        .contains("cannot hide tables"),
                    "{answer}"
                );
            }
        }
        // An entry that names nothing there still closes all of it.
        for rule in [
            except(&["main.custmers"]),
            except(&["main.customers", "archive.books"]),
            masks("shop.customers.emial"),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let said = format!("{rule:?}");
            let (server, files) = ruled_files(dir.path(), rule).await;
            let tables = Request::Tables {
                connection: files,
                schema: Some("main".into()),
            };
            let answer = line(&server, &tables).await;
            assert_eq!(answer["code"], "connection_unavailable", "{said}: {answer}");
        }
    }

    #[test]
    fn published_is_never_served_for_sql_and_offered_with_read() {
        let dir = tempfile::tempdir().unwrap();
        let mut each = Vec::new();
        for (id, access) in [
            ("off", AgentAccess::Off),
            ("published", AgentAccess::Published),
            ("read", AgentAccess::Read),
        ] {
            let mut saved = shop(dir.path(), id, "bookshop.db");
            saved.agents.access = access;
            each.push(saved);
        }
        let served: Vec<String> = agentable(&each).into_iter().map(|a| a.id.0).collect();
        assert_eq!(served, ["read"]);
        let offered: Vec<String> = offering(&each).into_iter().map(|a| a.id.0).collect();
        assert_eq!(offered, ["published", "read"]);
    }
}
