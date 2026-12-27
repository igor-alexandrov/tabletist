//! Replaying a call of the log for the person: finding it by its
//! reference, making sure that it is a call this Tabletist answered, and
//! running it again through the programs' own path
//! ([`tabletist_access::Service::replay`]).
//!
//! The window names a reference and nothing else, and nothing it holds is
//! trusted. A call is run as programs may read now, held to where it was
//! answered, or not at all: there is no way from here to the person's own
//! session
//! (`docs/superpowers/specs/2026-12-25-agent-investigations-design.md`, §9).

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Deserialize;
use serde_json::Value as Json;
use serde_json::value::RawValue;
use tabletist_access::tracked::{HeldTo, Moved, Replay, Withheld};
use tabletist_access::wire::{Given, Request, Response, RunAsked};
use tabletist_access::{Entry, Gateway, Listed, Log, Reference, Rows, Service, code};
use tokio_util::sync::CancellationToken;

use super::AppGateway;
use super::seal::{CallSeal, NotOpened, OpenedCall};

/// Why a call cannot be replayed. Each has a sentence of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unavailable {
    /// The log has no call of that reference, or none it still keeps.
    NotInLog,
    /// The log could not be read.
    LogUnread,
    /// It is no read: a proposal, a request to the assistant, a replay, a
    /// description, or a call of another version.
    NotReplayable,
    /// It ended with a refusal, an error, a timeout or a stop.
    NoAnswer,
    /// It was made without a reference and without a label.
    Untracked,
    /// A published run whose caller asked for no reference: its values are
    /// not kept.
    ValuesNotAsked,
    /// The owner does not let a published run's values be kept.
    ValuesNotAllowed,
    /// Its values were more than the log keeps.
    ValuesCut,
    /// There is no key in the keyring to check it with.
    NoKey,
    /// It is not known what it was answered against, or where its
    /// connection reaches now.
    Unpinned,
    /// It is not the call Tabletist wrote.
    Unverified,
    /// Programmatic access is off.
    AccessOff,
    /// Programs are served elsewhere, or by nobody just now: a window beside
    /// the background service with no link to it, or a service that is
    /// paused.
    NotServed,
    /// Its connection was deleted.
    ConnectionGone,
    /// Programs may not read its connection any more.
    NoLongerAllowed,
    /// Its connection reaches another place now.
    TargetChanged,
    /// Its unqualified names would mean something else now.
    ContextChanged,
    /// The publication it ran is not the one in force.
    PublicationChanged,
}

impl Unavailable {
    /// All of them, for the tests of their sentences.
    pub const ALL: [Self; 18] = [
        Self::NotInLog,
        Self::LogUnread,
        Self::NotReplayable,
        Self::NoAnswer,
        Self::Untracked,
        Self::ValuesNotAsked,
        Self::ValuesNotAllowed,
        Self::ValuesCut,
        Self::NoKey,
        Self::Unpinned,
        Self::Unverified,
        Self::AccessOff,
        Self::NotServed,
        Self::ConnectionGone,
        Self::NoLongerAllowed,
        Self::TargetChanged,
        Self::ContextChanged,
        Self::PublicationChanged,
    ];

    /// Why `entry`, as a page of the log has it, can never be replayed:
    /// what needs neither its seal nor a connection to know. The rest is
    /// said by a check.
    pub fn of(entry: &Entry) -> Option<Self> {
        match Kind::of(entry) {
            None => Some(Self::NotReplayable),
            Some(_) if entry.result != "ok" => Some(Self::NoAnswer),
            Some(_) if entry.tracking.reference.is_none() => Some(Self::Untracked),
            Some(_) => None,
        }
    }
}

/// The two kinds of a call that are replayed.
#[derive(Clone, Copy)]
enum Kind {
    Query,
    Run,
}

impl Kind {
    /// By the names [`Request::operation`] gives them.
    fn of(entry: &Entry) -> Option<Self> {
        match entry.tool.as_str() {
            "run_query" => Some(Self::Query),
            "run_query_operation" => Some(Self::Run),
            _ => None,
        }
    }
}

/// A call the log's seal vouches for, as the replay tab shows it.
#[derive(Clone, PartialEq, Eq)]
pub struct Replayable {
    pub reference: Reference,
    /// The connection's id, and what programs call it now, or called it
    /// then where it is not served.
    pub connection_id: String,
    pub connection: String,
    pub investigation: Option<String>,
    pub agent: String,
    pub at_ms: i64,
    pub what: What,
}

/// What a call asked.
#[derive(Clone, PartialEq, Eq)]
pub enum What {
    /// The statement, and its values in their order.
    Query { sql: String, values: Vec<Shown> },
    /// A published query, whose statement no field here has.
    Run {
        name: String,
        revision: u64,
        /// By parameter.
        values: Vec<(String, Shown)>,
    },
}

/// A value as it was sent: its type, and every digit of it.
#[derive(Clone, PartialEq, Eq)]
pub struct Shown {
    pub kind: ShownKind,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShownKind {
    Null,
    Bool,
    Number,
    Text,
    /// The text of a `--param`, which the parameter's type reads.
    Param,
}

/// Its reference and its kind, and nothing it asked.
impl std::fmt::Debug for Replayable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Replayable")
            .field("reference", &self.reference)
            .field("run", &matches!(self.what, What::Run { .. }))
            .finish_non_exhaustive()
    }
}

/// What a check found: the call, once its seal vouches for it, and why it
/// cannot be run now, where it cannot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checked {
    pub call: Option<Box<Replayable>>,
    pub unavailable: Option<Unavailable>,
}

/// Why a replay answered nothing.
#[derive(Clone, PartialEq, Eq)]
pub enum NotReplayed {
    Unavailable(Unavailable),
    /// The person cancelled it.
    Cancelled,
    /// Refused or failed as a program's call would be, in the words a
    /// program gets.
    Refused(String),
}

/// Without the words: a database can quote a value in them.
impl std::fmt::Debug for NotReplayed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unavailable(why) => f.debug_tuple("Unavailable").field(why).finish(),
            Self::Cancelled => f.write_str("Cancelled"),
            Self::Refused(_) => f.write_str("Refused(…)"),
        }
    }
}

/// A replay's rows: a program's answer, bounded and masked as one.
#[derive(Clone, PartialEq)]
pub struct Answer(pub Rows);

/// How many rows, and none of them.
impl std::fmt::Debug for Answer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Answer({} rows)", self.0.rows.len())
    }
}

/// Where a log is, and for how many days it keeps a call.
#[derive(Debug, Clone)]
pub struct Kept {
    pub log: PathBuf,
    pub days: u32,
}

/// The access service, while there is one.
pub(crate) type Serves = Arc<dyn Fn() -> Option<Service<AppGateway>> + Send + Sync>;

/// What replays: the log's seal, and the service while it runs.
pub(crate) struct Replays {
    pub kept: Kept,
    pub seal: Arc<CallSeal>,
    pub gateway: AppGateway,
    pub serves: Serves,
    /// What it is where there is no service.
    pub unserved: Unavailable,
}

/// A call that may be run now.
struct Ready {
    replay: Replay,
    service: Service<AppGateway>,
}

impl Replays {
    /// Whether the call of `reference` can be replayed now. It reads the
    /// log and opens no database.
    pub async fn check(&self, reference: &Reference) -> Checked {
        let (entry, opened) = match self.found(reference).await {
            Ok(found) => found,
            Err(why) => {
                return Checked {
                    call: None,
                    unavailable: Some(why),
                };
            }
        };
        let served = self.served(&entry);
        let call = shown(reference, &entry, &opened, served.as_ref());
        let unavailable = self.ready(reference, &entry, &opened).await.err();
        Checked {
            unavailable: unavailable.or(call.is_none().then_some(Unavailable::Unverified)),
            call: call.map(Box::new),
        }
    }

    /// Runs the call of `reference` again, after every check once more.
    /// Beside what it came to, whether the log has it: where nothing ran
    /// there is nothing to have.
    pub async fn run(
        &self,
        reference: &Reference,
        cancelled: &CancellationToken,
    ) -> (Result<Answer, NotReplayed>, bool) {
        let ready = async {
            let (entry, opened) = self.found(reference).await?;
            self.ready(reference, &entry, &opened).await
        };
        let Ready { replay, service } = match ready.await {
            Ok(ready) => ready,
            Err(why) => return (Err(NotReplayed::Unavailable(why)), true),
        };
        if cancelled.is_cancelled() {
            return (Err(NotReplayed::Cancelled), true);
        }
        let came = service.replay(&replay, cancelled).await;
        let result = match came.answer {
            Ok(Response::Rows { rows } | Response::Ran { rows, .. }) => Ok(Answer(rows)),
            // No read is answered with anything else.
            Ok(_) => Err(NotReplayed::Unavailable(Unavailable::NotReplayable)),
            Err(refused) => Err(match (came.moved, refused.code) {
                (Some(Moved::Target), _) => NotReplayed::Unavailable(Unavailable::TargetChanged),
                (Some(Moved::Schema), _) => NotReplayed::Unavailable(Unavailable::ContextChanged),
                (None, code::CANCELLED) if cancelled.is_cancelled() => NotReplayed::Cancelled,
                (None, code::SERVER_STOPPED) => NotReplayed::Unavailable(self.unserved),
                (None, code::UNKNOWN_CONNECTION | code::OPERATIONS_ONLY) => {
                    NotReplayed::Unavailable(Unavailable::NoLongerAllowed)
                }
                (None, code::UNKNOWN_QUERY | code::QUERY_CHANGED) => {
                    NotReplayed::Unavailable(Unavailable::PublicationChanged)
                }
                (None, _) => NotReplayed::Refused(refused.message),
            }),
        };
        (result, came.logged)
    }

    /// The call of `reference`, where the log's seal vouches for it.
    async fn found(&self, reference: &Reference) -> Result<(Entry, OpenedCall), Unavailable> {
        let path = self.kept.log.clone();
        let log = tokio::task::spawn_blocking(move || Log::open_to_read(&path))
            .await
            .map_err(|_| Unavailable::LogUnread)?
            .map_err(|_| Unavailable::LogUnread)?
            .ok_or(Unavailable::NotInLog)?;
        let entry = log
            .by_reference(reference)
            .await
            .map_err(|_| Unavailable::LogUnread)?
            .ok_or(Unavailable::NotInLog)?
            .entry;
        // What the log no longer keeps is gone, whenever its chores run.
        if entry.at_ms < oldest(self.kept.days) {
            return Err(Unavailable::NotInLog);
        }
        if let Some(why) = Unavailable::of(&entry) {
            return Err(why);
        }
        let opened = self.seal.open(&entry).await.map_err(|not| match not {
            NotOpened::NoKey | NotOpened::Withheld(Withheld::NoKey) => Unavailable::NoKey,
            NotOpened::NotAllowed | NotOpened::Withheld(Withheld::NotAllowed) => {
                Unavailable::ValuesNotAllowed
            }
            NotOpened::Withheld(Withheld::NotAsked) => Unavailable::ValuesNotAsked,
            NotOpened::Withheld(Withheld::Cut) => Unavailable::ValuesCut,
            NotOpened::Withheld(Withheld::Target | Withheld::Schema) => Unavailable::Unpinned,
            NotOpened::Unverified => Unavailable::Unverified,
        })?;
        Ok((entry, opened))
    }

    /// The connection of `entry` as programs are served it now, by its id:
    /// for a query one they may read, for a run one that offers its
    /// published queries.
    fn served(&self, entry: &Entry) -> Option<Listed> {
        let id = entry.connection_id.as_deref()?;
        match Kind::of(entry)? {
            Kind::Query => self
                .gateway
                .connections()
                .into_iter()
                .find(|listed| listed.id == id),
            Kind::Run => self
                .gateway
                .offered()
                .into_iter()
                .map(|offered| offered.listed)
                .find(|listed| listed.id == id),
        }
    }

    /// `entry` as a request of now, held to where it was answered.
    async fn ready(
        &self,
        reference: &Reference,
        entry: &Entry,
        opened: &OpenedCall,
    ) -> Result<Ready, Unavailable> {
        let service = (self.serves)().ok_or(self.unserved)?;
        let listed = self.served(entry).ok_or(Unavailable::NoLongerAllowed)?;
        let target = listed.target.ok_or(Unavailable::Unpinned)?;
        let pin = self.seal.pin(&target).await.ok_or(Unavailable::NoKey)?;
        if pin != opened.target {
            return Err(Unavailable::TargetChanged);
        }
        let request = request_of(entry, opened, &listed.name)?;
        if let Request::Run(asked) = &request {
            let in_force = self.gateway.offered().iter().any(|offered| {
                offered.listed.id == listed.id
                    && offered.operations.iter().any(|approved| {
                        approved.publication == asked.publication && approved.name == asked.query
                    })
            });
            if !in_force {
                return Err(Unavailable::PublicationChanged);
            }
        }
        Ok(Ready {
            replay: Replay {
                reference: reference.clone(),
                request,
                held: HeldTo {
                    connection: listed.id,
                    target,
                    schema: opened.schema.clone(),
                },
            },
            service,
        })
    }
}

/// The time a call must be of, to be one the log keeps for `days`: as its
/// chores have it.
fn oldest(days: u32) -> i64 {
    let keep = Duration::from_secs(u64::from(days.max(1)) * 24 * 60 * 60);
    SystemTime::now()
        .checked_sub(keep)
        .and_then(|before| before.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |before| {
            i64::try_from(before.as_millis()).unwrap_or(i64::MAX)
        })
}

/// What a published run's entry says it ran.
#[derive(Deserialize)]
struct RanOf {
    query: String,
    publication: String,
    revision: u64,
}

/// The request `entry` was, by the connection's name now. Its values come
/// from what was sealed, by their type and digit for digit: nothing is put
/// into the statement's text.
fn request_of(entry: &Entry, opened: &OpenedCall, name: &str) -> Result<Request, Unavailable> {
    match Kind::of(entry).ok_or(Unavailable::NotReplayable)? {
        Kind::Query => {
            let params = values_of(entry)?;
            // What cannot be sent now was never sent.
            tabletist_access::operations::params(&params).map_err(|_| Unavailable::Unverified)?;
            Ok(Request::Query {
                connection: name.to_owned(),
                sql: entry.sql.clone().ok_or(Unavailable::Unverified)?,
                params,
                asked: opened.asked,
            })
        }
        Kind::Run => {
            let ran = ran_of(entry)?;
            Ok(Request::Run(RunAsked {
                connection: name.to_owned(),
                query: ran.query,
                publication: ran.publication,
                values: opened.values.clone().ok_or(Unavailable::Unverified)?,
                asked: opened.asked,
            }))
        }
    }
}

fn ran_of(entry: &Entry) -> Result<RanOf, Unavailable> {
    entry
        .request
        .as_deref()
        .and_then(|request| serde_json::from_str(request).ok())
        .ok_or(Unavailable::Unverified)
}

/// A query's values, each number the one that was written.
fn values_of(entry: &Entry) -> Result<Vec<Json>, Unavailable> {
    let Some(params) = entry.params.as_deref() else {
        return Ok(Vec::new());
    };
    // Cut values are written as an object.
    let raw: Vec<&RawValue> = serde_json::from_str(params).map_err(|_| Unavailable::ValuesCut)?;
    raw.into_iter()
        .map(|raw| super::seal::exact_json(raw).ok_or(Unavailable::Unverified))
        .collect()
}

/// `entry` as the tab shows it; nothing where it does not read.
fn shown(
    reference: &Reference,
    entry: &Entry,
    opened: &OpenedCall,
    served: Option<&Listed>,
) -> Option<Replayable> {
    let what = match Kind::of(entry)? {
        Kind::Query => What::Query {
            sql: entry.sql.clone()?,
            values: values_of(entry).ok()?.iter().map(Shown::of).collect(),
        },
        Kind::Run => {
            let ran = ran_of(entry).ok()?;
            What::Run {
                name: ran.query,
                revision: ran.revision,
                values: opened
                    .values
                    .as_ref()?
                    .0
                    .iter()
                    .map(|(name, given)| {
                        let value = match given {
                            Given::Text(text) => Shown {
                                kind: ShownKind::Param,
                                text: text.clone(),
                            },
                            Given::Json(json) => Shown::of(json),
                        };
                        (name.clone(), value)
                    })
                    .collect(),
            }
        }
    };
    Some(Replayable {
        reference: reference.clone(),
        connection_id: entry.connection_id.clone()?,
        connection: match served {
            Some(listed) => listed.name.clone(),
            None => entry.connection.clone().unwrap_or_default(),
        },
        investigation: entry.tracking.investigation.clone(),
        agent: entry.agent.clone(),
        at_ms: entry.at_ms,
        what,
    })
}

impl Shown {
    fn of(value: &Json) -> Self {
        let (kind, text) = match value {
            Json::Null => (ShownKind::Null, "NULL".to_owned()),
            Json::Bool(value) => (ShownKind::Bool, value.to_string()),
            Json::Number(number) => (ShownKind::Number, number.to_string()),
            Json::String(text) => (ShownKind::Text, text.clone()),
            // A parameter is one value; a published query's contract takes
            // no list and no object either.
            other @ (Json::Array(_) | Json::Object(_)) => (ShownKind::Param, other.to_string()),
        };
        Self { kind, text }
    }
}

#[cfg(test)]
mod tests;
