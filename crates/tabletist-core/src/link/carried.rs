//! What a link carries of the types the desktop shows. Each is written out
//! here and nowhere else: they are no part of what programs are told, and
//! a field one of them gains does not compile until it is decided here.
//! None has a `Debug`: a call holds what a program sent.

use std::time::{Duration, SystemTime};

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use tabletist_access::proposals::{DatabaseCode, Outcome, ProposalId, Status};
use tabletist_access::tracked::Tracking;
use tabletist_access::{Call, Entry, LogFilter, Logged, Page, Reference, SessionInfo, Transport};
use tabletist_db::ObjectRef;

use crate::proposals::Operation;
use crate::proposals::review::{Card, Claimed};

#[derive(Serialize, Deserialize)]
#[serde(remote = "Transport", rename_all = "snake_case")]
enum TransportDef {
    Mcp,
    Cli,
    Standalone,
    App,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "SessionInfo", deny_unknown_fields)]
struct SessionDef {
    id: String,
    agent: Option<String>,
    project: Option<String>,
    #[serde(with = "TransportDef")]
    transport: Transport,
    connected_at: SystemTime,
    calls: u64,
    connections: Vec<String>,
    last_call_at: Option<SystemTime>,
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct SessionLine(#[serde(with = "SessionDef")] pub SessionInfo);

#[derive(Serialize, Deserialize)]
#[serde(remote = "Call", deny_unknown_fields)]
struct CallDef {
    at: SystemTime,
    session: String,
    agent: String,
    connection: Option<String>,
    tool: String,
    statement: bool,
    logged: Option<i64>,
    request: Option<String>,
    result: String,
    message: Option<String>,
    rows: Option<u64>,
    columns: Option<u64>,
    took: Duration,
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct CallLine(#[serde(with = "CallDef")] pub Call);

#[derive(Serialize, Deserialize)]
#[serde(remote = "LogFilter", deny_unknown_fields)]
struct FilterDef {
    connection: Option<String>,
    agent: Option<String>,
    result: Option<String>,
    search: Option<String>,
    investigation: Option<String>,
    reference: Option<Reference>,
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct FilterLine(#[serde(with = "FilterDef")] pub LogFilter);

#[derive(Serialize, Deserialize)]
#[serde(remote = "Entry", deny_unknown_fields)]
struct EntryDef {
    at_ms: i64,
    session: String,
    agent: String,
    project: Option<String>,
    transport: String,
    connection_id: Option<String>,
    connection: Option<String>,
    tool: String,
    sql: Option<String>,
    params: Option<String>,
    request: Option<String>,
    result: String,
    code: Option<String>,
    message: Option<String>,
    ran_as: Option<String>,
    rows: Option<i64>,
    matched: Option<i64>,
    columns: Option<i64>,
    bytes: Option<i64>,
    masked: Option<String>,
    took_ms: Option<i64>,
    #[serde(with = "tracking")]
    tracking: Tracking,
}

/// A tracked call's reference and label. What a replay needs, and its seal,
/// are never read with a page, and are not carried.
mod tracking {
    use super::*;

    #[derive(Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Line {
        reference: Option<String>,
        investigation: Option<String>,
    }

    pub fn serialize<S: Serializer>(tracking: &Tracking, to: S) -> Result<S::Ok, S::Error> {
        let Tracking {
            reference,
            investigation,
            replay: _,
            seal: _,
        } = tracking.clone();
        Line {
            reference,
            investigation,
        }
        .serialize(to)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Tracking, D::Error> {
        let Line {
            reference,
            investigation,
        } = Line::deserialize(from)?;
        Ok(Tracking {
            reference,
            investigation,
            ..Tracking::default()
        })
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LoggedLine {
    id: i64,
    #[serde(with = "EntryDef")]
    entry: Entry,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PageLine {
    calls: Vec<LoggedLine>,
    total: u64,
    more: bool,
    agents: Vec<String>,
    elsewhere: bool,
}

impl From<Page> for PageLine {
    fn from(page: Page) -> Self {
        let Page {
            calls,
            total,
            more,
            agents,
            elsewhere,
        } = page;
        let line = |Logged { id, entry }| LoggedLine { id, entry };
        Self {
            calls: calls.into_iter().map(line).collect(),
            total,
            more,
            agents,
            elsewhere,
        }
    }
}

impl From<PageLine> for Page {
    fn from(line: PageLine) -> Self {
        let PageLine {
            calls,
            total,
            more,
            agents,
            elsewhere,
        } = line;
        let logged = |LoggedLine { id, entry }| Logged { id, entry };
        Self {
            calls: calls.into_iter().map(logged).collect(),
            total,
            more,
            agents,
            elsewhere,
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "Status", rename_all = "snake_case")]
enum StatusDef {
    Pending,
    Executing,
    Committing,
    Committed,
    Rejected,
    Expired,
    Revoked,
    Stale,
    Failed,
    Uncertain,
}

/// A database's code, by the rule that keeps words out of it.
mod code {
    use super::*;

    pub fn serialize<S: Serializer>(code: &DatabaseCode, to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(code.as_str())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<DatabaseCode, D::Error> {
        let text = String::deserialize(from)?;
        DatabaseCode::parse(&text).ok_or_else(|| serde::de::Error::custom("no database code"))
    }
}

/// A proposal's id, by the form every id has.
mod id {
    use super::*;

    pub fn serialize<S: Serializer>(id: &ProposalId, to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(id.as_str())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<ProposalId, D::Error> {
        let text = String::deserialize(from)?;
        ProposalId::parse(&text).ok_or_else(|| serde::de::Error::custom("no proposal's id"))
    }
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "Outcome", rename_all = "snake_case")]
enum OutcomeDef {
    RowsChanged,
    TableChanged,
    PolicyChanged,
    Busy,
    Timeout,
    Cancelled,
    UnexpectedEffect,
    Database(#[serde(with = "code")] DatabaseCode),
    NoAnswer,
}

#[derive(Clone, Serialize, Deserialize)]
struct OutcomeLine(#[serde(with = "OutcomeDef")] Outcome);

#[derive(Serialize, Deserialize)]
#[serde(remote = "ObjectRef", deny_unknown_fields)]
struct ObjectDef {
    schema: String,
    name: String,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ClaimedLine {
    agent: String,
    project: Option<String>,
}

/// A proposal's card: neither its SQL nor a value of it.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CardLine {
    #[serde(with = "id")]
    id: ProposalId,
    digest: String,
    connection: String,
    connection_name: String,
    environment: Option<String>,
    #[serde(with = "ObjectDef")]
    table: ObjectRef,
    operations: Vec<(Operation, u64)>,
    rows: u64,
    #[serde(with = "StatusDef")]
    status: Status,
    outcome: Option<OutcomeLine>,
    rows_written: Option<u64>,
    created: SystemTime,
    expires: SystemTime,
    by: Option<ClaimedLine>,
}

impl From<Card> for CardLine {
    fn from(card: Card) -> Self {
        let Card {
            id,
            digest,
            connection,
            connection_name,
            environment,
            table,
            operations,
            rows,
            status,
            outcome,
            rows_written,
            created,
            expires,
            by,
        } = card;
        Self {
            id,
            digest,
            connection,
            connection_name,
            environment,
            table,
            operations,
            rows,
            status,
            outcome: outcome.map(OutcomeLine),
            rows_written,
            created,
            expires,
            by: by.map(|Claimed { agent, project }| ClaimedLine { agent, project }),
        }
    }
}

impl From<CardLine> for Card {
    fn from(line: CardLine) -> Self {
        let CardLine {
            id,
            digest,
            connection,
            connection_name,
            environment,
            table,
            operations,
            rows,
            status,
            outcome,
            rows_written,
            created,
            expires,
            by,
        } = line;
        Self {
            id,
            digest,
            connection,
            connection_name,
            environment,
            table,
            operations,
            rows,
            status,
            outcome: outcome.map(|OutcomeLine(outcome)| outcome),
            rows_written,
            created,
            expires,
            by: by.map(|ClaimedLine { agent, project }| Claimed { agent, project }),
        }
    }
}
