//! How the server reaches a database: through whoever holds the
//! connections, which lists those an agent may name and opens one by its
//! id. Nothing here says where a database is or what opens it, so no tool
//! can send that: the server never has it.

use std::future::Future;

use tabletist_db::agent::{Answer, Hidden, Limits, Read, Sources};
use tabletist_db::{ColumnEntry, Dialect, ObjectInfo, ObjectRef, Structure};
use tokio_util::sync::CancellationToken;

use crate::keys::{KeysAnswer, KeysAsk, RedisListed};
use crate::service::Transport;

/// A connection as an agent may know it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    /// The saved connection's id. The log keeps it, so that a connection
    /// keeps its entries when it is renamed. It is never sent to an agent.
    pub id: String,
    /// What an agent calls the connection. No two listed connections share
    /// a name.
    pub name: String,
    /// The environment the person gave it ("production"), where it has
    /// one: the name says it too.
    pub environment: Option<String>,
    pub dialect: Dialect,
    /// The most rows of an answer, and how long a call may take.
    pub limits: Limits,
    /// What agents may not read of it: the tables hidden and the columns
    /// masked, whose values agents get as `•••` and may select but not
    /// filter, join, sort or compute on (B.4). The person's, and those of
    /// each rule of the administrator's policy that matches it. The names
    /// are told to an agent (the MCP plan's question 8): the rows are what
    /// is hidden.
    pub sources: Sources,
    /// The digest of where the connection reaches and as whom, where the
    /// gateway knows: one that reaches elsewhere is another. It says
    /// nothing of either, and is for the log's seal alone
    /// ([`crate::tracked`]): never sent, never written as it is.
    pub target: Option<String>,
}

/// The schemas of a connection.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Schemas {
    /// Every schema the session lists, the databases' own among them.
    pub names: Vec<String>,
    /// The one a name without a schema is looked up in: the schema the app
    /// opens first for this connection. `None` when there is no saying.
    pub home: Option<String>,
}

/// Why the gateway did not answer.
#[derive(Debug)]
pub enum Failure {
    /// The connection cannot be opened without a person, or could not be
    /// opened at all. Why is for the person: it can name a host or a user.
    Unavailable,
    /// Another call held the connection for as long as this one may wait.
    Busy,
    /// The database's answer, or the driver's.
    Database(tabletist_db::Error),
}

impl From<tabletist_db::Error> for Failure {
    fn from(error: tabletist_db::Error) -> Self {
        Self::Database(error)
    }
}

/// Whoever holds the connections agents may use.
///
/// A connection whose access is Off is not among [`Gateway::connections`]
/// and cannot be opened: to the server it does not exist.
pub trait Gateway: Send + Sync + 'static {
    type Session: Session;

    /// Whether a call that has just come may go on: `false` refuses it, as
    /// one that came as the service stopped. Asked once for each call,
    /// before anything of the gateway is read for it, on a session that has
    /// been open for long too. A gateway whose policy somebody else keeps
    /// current has nothing to look at here; one that has to look again at
    /// what the person approved does it here, bounded in time.
    fn admit(&self) -> impl Future<Output = bool> + Send {
        std::future::ready(true)
    }

    /// The connections agents may use, as they are now.
    fn connections(&self) -> Vec<Listed>;

    /// The session of the connection with this id, for one call. A
    /// connection runs one call at a time: a second one waits here, and is
    /// [`Failure::Busy`] when it has waited the connection's timeout.
    /// Opening is the implementation's to bound as well: the server's own
    /// timer starts when it has the session.
    ///
    /// Once `stop` is cancelled, whatever the session is doing is ended,
    /// and the call that asked answers [`tabletist_db::Error::Cancelled`].
    /// A statement that was sent is awaited to its end all the same: the
    /// futures of a session are never dropped half way.
    fn open(
        &self,
        id: &str,
        stop: &CancellationToken,
    ) -> impl Future<Output = Result<Self::Session, Failure>> + Send;

    /// The connections programs may run published queries on, Read ones
    /// among them, with the publications in force on each. None, unless
    /// the gateway offers operations: an MCP client never gets one.
    fn offered(&self) -> Vec<Offered> {
        Vec::new()
    }

    /// The person's descriptions of `listed` that are shared with programs
    /// ([`crate::notes`]): only while the gateway serves `listed` for
    /// reading exactly as given, both read at one instant. None, unless the
    /// gateway has them: an MCP client is never told any.
    ///
    /// Each change of what programs get is a new value: a caller that took
    /// one before it waited asks again after, and tells what it read only
    /// where the same value ([`std::sync::Arc::ptr_eq`]) is served still.
    fn notes(&self, listed: &Listed) -> Option<std::sync::Arc<crate::notes::Notes>> {
        let _ = listed;
        None
    }

    /// The session to run `publication` on the connection with this id,
    /// for one call. [`Failure::Unavailable`] unless, when the call gets
    /// its turn, that connection still offers that publication; from then
    /// on the call is among those a change of what is offered ends, as
    /// [`Gateway::open`]'s are.
    fn open_operation(
        &self,
        id: &str,
        publication: &str,
        stop: &CancellationToken,
    ) -> impl Future<Output = Result<Self::Session, Failure>> + Send {
        let _ = (id, publication, stop);
        std::future::ready(Err(Failure::Unavailable))
    }

    /// [`Gateway::open`], or [`Gateway::open_operation`] of `publication`,
    /// for who is connected by `transport`: what [`crate::Served`] calls. A
    /// call waits for its turn, and its connection may be of another
    /// dialect once it has it, so the gateway asks [`Transport::serves`] of
    /// the connection it is about to open, before it reads a password for
    /// it or reaches its server. [`Failure::Unavailable`] where it is not
    /// served, and from a gateway that does not ask.
    fn open_for(
        &self,
        transport: Transport,
        id: &str,
        publication: Option<&str>,
        stop: &CancellationToken,
    ) -> impl Future<Output = Result<Self::Session, Failure>> + Send {
        let _ = (transport, id, publication, stop);
        std::future::ready(Err(Failure::Unavailable))
    }

    /// How many connections programs may propose changes on now: granted,
    /// writable, in an environment that takes proposals, of an engine that
    /// does, while proposals are served. None from a gateway that holds no
    /// proposals (the MCP server's).
    fn proposable(&self) -> usize {
        0
    }

    /// Previews `proposal`, a program's proposal on the connection `listed`
    /// names, made by `by` for `reason`, and holds it for the person to
    /// approve or reject in the app. Nothing is written: no request ever
    /// writes, and no request approves. Answers where it stands
    /// (`pending`), or why it was not taken. A gateway that holds no
    /// proposals (the MCP server's) refuses every one `proposals_off`.
    fn propose(
        &self,
        listed: &Listed,
        reason: &str,
        proposal: &tabletist_db::proposal::Proposal,
        by: &crate::proposals::By,
        stop: &CancellationToken,
    ) -> impl Future<Output = Result<crate::proposed::ProposalStatus, crate::Refused>> + Send {
        let _ = (listed, reason, proposal, by, stop);
        std::future::ready(Err(crate::Refused::new(
            crate::code::PROPOSALS_OFF,
            "Programs may not propose changes on this connection.",
        )))
    }

    /// Where the proposal `id` stands, where the caller may be told: its
    /// connection is still served to programs as it was when it was made,
    /// and its table still visible. Anything else is not told apart from
    /// an id that is no proposal's (`unknown_proposal`).
    fn proposal(
        &self,
        id: &crate::proposals::ProposalId,
    ) -> Result<crate::proposed::ProposalStatus, crate::Refused> {
        let _ = id;
        Err(crate::proposed::unknown_proposal())
    }

    /// The Redis connections programs may read keys of, as granted now.
    /// None, unless the gateway serves them: an MCP client and the
    /// standalone command line never get one.
    fn redis(&self) -> Vec<RedisListed> {
        Vec::new()
    }

    /// Whether `listed` is still granted as it was, at its epoch: nothing
    /// changed since, not even back again.
    fn serves_redis(&self, listed: &RedisListed) -> bool {
        let _ = listed;
        false
    }

    /// Reads what `ask` says of `listed`'s keys, which the caller checked
    /// against its prefixes. The whole call, its wait for the connection's
    /// turn among it, ends within `ask`'s time and once `stop` is
    /// cancelled, and whenever what is granted changes: nothing it read is
    /// answered then.
    fn read_keys(
        &self,
        listed: &RedisListed,
        ask: &KeysAsk,
        stop: &CancellationToken,
    ) -> impl Future<Output = Result<KeysAnswer, crate::Refused>> + Send {
        let _ = (ask, stop);
        std::future::ready(Err(crate::requests::unknown_connection(&listed.name)))
    }
}

/// How much of a connection programs are offered: its published queries
/// only, or those and everything [`Gateway::connections`] gives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Published,
    Read,
}

/// A column of a published query's answer, as the person approved it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ApprovedColumn {
    pub name: String,
    /// The answer's word for its kind ([`crate::Kind`]), as the preview
    /// gave it.
    pub kind: String,
}

/// A publication in force: exactly what the person approved, which a
/// program runs by its token and never sees the SQL of.
#[derive(Clone, PartialEq, Eq)]
pub struct Approved {
    /// `pub_` and a random id, new for each approval and never reused.
    pub publication: String,
    /// The library query's id.
    pub query: String,
    /// The saved connection's id.
    pub connection: String,
    pub revision: u64,
    pub name: String,
    pub title: String,
    pub description: String,
    pub parameters: Vec<crate::contract::Parameter>,
    pub slots: Vec<usize>,
    pub sql: String,
    pub dialect: Dialect,
    pub columns: Vec<ApprovedColumn>,
    /// The least of the approved limits and the connection's now.
    pub limits: Limits,
}

/// Without the SQL, which nothing that prints this may show.
impl std::fmt::Debug for Approved {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Approved")
            .field("publication", &self.publication)
            .field("connection", &self.connection)
            .field("revision", &self.revision)
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

/// A connection programs may run published queries on, with the
/// publications in force on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offered {
    /// As [`Gateway::connections`] would list it: what is hidden and
    /// masked, and its limits now.
    pub listed: Listed,
    pub level: Level,
    pub operations: Vec<Approved>,
}

/// A connection's session, held for one call. It is read-only at the
/// database, whatever the connection's own setting is.
pub trait Session: Send + Sync {
    fn schemas(&self) -> impl Future<Output = Result<Schemas, Failure>> + Send;

    /// What a name without its schema resolves against
    /// ([`tabletist_db::Connection::schema_context`]): asked for a tracked
    /// call alone, before its read.
    fn schema_context(&self) -> impl Future<Output = Result<Option<String>, Failure>> + Send;

    /// The tables and views of a schema, by name.
    fn objects(
        &self,
        schema: &str,
    ) -> impl Future<Output = Result<Vec<ObjectInfo>, Failure>> + Send;

    /// Every column of a schema's tables and views, with its table and its
    /// type, in one round trip: what a search over names reads. None where
    /// the engine has no such listing, and a search names tables and views
    /// only.
    fn columns(
        &self,
        schema: &str,
    ) -> impl Future<Output = Result<Option<Vec<ColumnEntry>>, Failure>> + Send;

    fn describe(
        &self,
        object: &ObjectRef,
    ) -> impl Future<Output = Result<Structure, Failure>> + Send;

    /// What `sources` hide and mask on the database as it is now
    /// ([`tabletist_db::Connection::agent_hidden`]).
    fn hidden(&self, sources: &Sources) -> impl Future<Output = Result<Hidden, Failure>> + Send;

    /// Runs a statement that passed the check, reading nothing `sources`
    /// hide and answering the values of the columns they mask as `•••`
    /// ([`tabletist_db::Connection::run_agent_read`]).
    fn read(
        &self,
        read: &Read,
        limits: Limits,
        sources: &Sources,
    ) -> impl Future<Output = Result<Answer, Failure>> + Send;
}
