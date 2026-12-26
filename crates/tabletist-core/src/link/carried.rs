//! What a link carries of the types the desktop shows. Each is written out
//! here and nowhere else: they are no part of what programs are told, and
//! a field one of them gains does not compile until it is decided here.
//! None has a `Debug`: a call holds what a program sent.

use std::time::{Duration, SystemTime};

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use tabletist_access::proposals::{DatabaseCode, Outcome, ProposalId, Status};
use tabletist_access::tracked::Tracking;
use tabletist_access::{
    Call, Entry, LogFilter, Logged, Page, Reference, Rows, SessionInfo, Transport,
};
use tabletist_db::{ObjectRef, Value};

use crate::backend::replay::{
    Answer, Checked, NotReplayed, Replayable, Shown, ShownKind, Unavailable, What,
};
use crate::backend::{Answered, NotApproved};
use crate::proposals::Operation;
use crate::proposals::review::{
    AsSent, Card, Claimed, Column, Placeholders, Review, Row, Sent, Statement, Step, Target,
};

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
pub(crate) mod id {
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

/// A value, whole: a float by its bits, since JSON has neither every float
/// nor a word for what is not a number, and bytes in hex.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum ValueLine {
    Null,
    Bool(bool),
    Int(i64),
    Float(u64),
    Text(Box<str>),
    #[serde(with = "hex")]
    Bytes(Box<[u8]>),
}

mod hex {
    use super::*;

    pub fn serialize<S: Serializer>(bytes: &[u8], to: S) -> Result<S::Ok, S::Error> {
        const DIGITS: &[u8; 16] = b"0123456789abcdef";
        let mut text = String::with_capacity(bytes.len() * 2);
        for byte in bytes {
            text.push(char::from(DIGITS[usize::from(byte >> 4)]));
            text.push(char::from(DIGITS[usize::from(byte & 15)]));
        }
        to.serialize_str(&text)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Box<[u8]>, D::Error> {
        let text = String::deserialize(from)?;
        let digit = |byte: u8| char::from(byte).to_digit(16);
        text.as_bytes()
            .chunks(2)
            .map(|pair| match pair {
                [high, low] => u8::try_from(digit(*high)? * 16 + digit(*low)?).ok(),
                _ => None,
            })
            .collect::<Option<_>>()
            .ok_or_else(|| serde::de::Error::custom("no bytes"))
    }
}

impl From<Value> for ValueLine {
    fn from(value: Value) -> Self {
        match value {
            Value::Null => Self::Null,
            Value::Bool(value) => Self::Bool(value),
            Value::Int(value) => Self::Int(value),
            Value::Float(value) => Self::Float(value.to_bits()),
            Value::Text(value) => Self::Text(value),
            Value::Bytes(value) => Self::Bytes(value),
        }
    }
}

impl From<ValueLine> for Value {
    fn from(line: ValueLine) -> Self {
        match line {
            ValueLine::Null => Self::Null,
            ValueLine::Bool(value) => Self::Bool(value),
            ValueLine::Int(value) => Self::Int(value),
            ValueLine::Float(bits) => Self::Float(f64::from_bits(bits)),
            ValueLine::Text(value) => Self::Text(value),
            ValueLine::Bytes(value) => Self::Bytes(value),
        }
    }
}

type Named = Vec<(String, ValueLine)>;

fn all<A, B: From<A>>(all: Vec<A>) -> Vec<B> {
    all.into_iter().map(B::from).collect()
}

fn named<A, B: From<A>, N>(all: Vec<(N, A)>) -> Vec<(N, B)> {
    all.into_iter()
        .map(|(name, value)| (name, value.into()))
        .collect()
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ColumnLine {
    name: String,
    key: bool,
    changed: bool,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RowLine {
    operation: Operation,
    before: Option<Vec<ValueLine>>,
    after: Option<Vec<ValueLine>>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum SentLine {
    Update { key: Named, set: Named },
    Delete { key: Named },
    Insert { values: Named },
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct AsSentLine {
    text: String,
    params: Vec<(ValueLine, Vec<String>)>,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "Step", rename_all = "snake_case")]
enum StepDef {
    Begin,
    Lock,
    Check,
    Reread,
    Absent,
    Write,
    ReadBack,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "Placeholders", rename_all = "snake_case")]
enum PlaceholdersDef {
    Numbered,
    Positional,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StatementLine {
    #[serde(with = "StepDef")]
    step: Step,
    text: String,
    params: Vec<ValueLine>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TargetLine {
    engine: String,
    database: Option<String>,
    role: Option<String>,
    #[serde(with = "ObjectDef")]
    table: ObjectRef,
}

/// A pending proposal, whole: sent only to the desktop whose person opened
/// it.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ReviewLine {
    card: CardLine,
    reason: String,
    target: TargetLine,
    columns: Vec<ColumnLine>,
    rows: Vec<RowLine>,
    sent: Vec<SentLine>,
    sql: Option<AsSentLine>,
    #[serde(with = "PlaceholdersDef")]
    placeholders: Placeholders,
    statements: Vec<StatementLine>,
}

impl From<Review> for ReviewLine {
    fn from(review: Review) -> Self {
        let Review {
            card,
            reason,
            target:
                Target {
                    engine,
                    database,
                    role,
                    table,
                },
            columns,
            rows,
            sent,
            sql,
            placeholders,
            statements,
        } = review;
        let column = |Column { name, key, changed }| ColumnLine { name, key, changed };
        let row = |Row {
                       operation,
                       before,
                       after,
                   }| RowLine {
            operation,
            before: before.map(all),
            after: after.map(all),
        };
        let change = |sent| match sent {
            Sent::Update { key, set } => SentLine::Update {
                key: named(key),
                set: named(set),
            },
            Sent::Delete { key } => SentLine::Delete { key: named(key) },
            Sent::Insert { values } => SentLine::Insert {
                values: named(values),
            },
        };
        let statement = |Statement { step, text, params }| StatementLine {
            step,
            text,
            params: all(params),
        };
        Self {
            card: card.into(),
            reason,
            target: TargetLine {
                engine,
                database,
                role,
                table,
            },
            columns: columns.into_iter().map(column).collect(),
            rows: rows.into_iter().map(row).collect(),
            sent: sent.into_iter().map(change).collect(),
            sql: sql.map(|AsSent { text, params }| AsSentLine {
                text,
                params: params
                    .into_iter()
                    .map(|(value, columns)| (value.into(), columns))
                    .collect(),
            }),
            placeholders,
            statements: statements.into_iter().map(statement).collect(),
        }
    }
}

impl From<ReviewLine> for Review {
    fn from(line: ReviewLine) -> Self {
        let ReviewLine {
            card,
            reason,
            target:
                TargetLine {
                    engine,
                    database,
                    role,
                    table,
                },
            columns,
            rows,
            sent,
            sql,
            placeholders,
            statements,
        } = line;
        let column = |ColumnLine { name, key, changed }| Column { name, key, changed };
        let row = |RowLine {
                       operation,
                       before,
                       after,
                   }| Row {
            operation,
            before: before.map(all),
            after: after.map(all),
        };
        let change = |sent| match sent {
            SentLine::Update { key, set } => Sent::Update {
                key: named(key),
                set: named(set),
            },
            SentLine::Delete { key } => Sent::Delete { key: named(key) },
            SentLine::Insert { values } => Sent::Insert {
                values: named(values),
            },
        };
        let statement = |StatementLine { step, text, params }| Statement {
            step,
            text,
            params: all(params),
        };
        Self {
            card: card.into(),
            reason,
            target: Target {
                engine,
                database,
                role,
                table,
            },
            columns: columns.into_iter().map(column).collect(),
            rows: rows.into_iter().map(row).collect(),
            sent: sent.into_iter().map(change).collect(),
            sql: sql.map(|AsSentLine { text, params }| AsSent {
                text,
                params: params
                    .into_iter()
                    .map(|(value, columns)| (value.into(), columns))
                    .collect(),
            }),
            placeholders,
            statements: statements.into_iter().map(statement).collect(),
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "NotApproved", rename_all = "snake_case")]
enum NotApprovedDef {
    Unknown,
    NotNow,
    Expired,
    Revoked,
    Queue,
    Unverified,
    NotShown,
}

/// What came of an answer, as the service says it: never that it is not
/// known, which only the desktop can find.
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum AnswerLine {
    Approved,
    Rejected,
    NotTaken(#[serde(with = "NotApprovedDef")] NotApproved),
}

impl From<AnswerLine> for Answered {
    fn from(line: AnswerLine) -> Self {
        match line {
            AnswerLine::Approved => Self::Approved,
            AnswerLine::Rejected => Self::Rejected,
            AnswerLine::NotTaken(why) => Self::NotTaken(why),
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "Unavailable", rename_all = "snake_case")]
enum UnavailableDef {
    NotInLog,
    LogUnread,
    NotReplayable,
    NoAnswer,
    Untracked,
    ValuesNotAsked,
    ValuesNotAllowed,
    ValuesCut,
    NoKey,
    Unpinned,
    Unverified,
    AccessOff,
    NotServed,
    ConnectionGone,
    NoLongerAllowed,
    TargetChanged,
    ContextChanged,
    PublicationChanged,
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct UnavailableLine(#[serde(with = "UnavailableDef")] Unavailable);

#[derive(Serialize, Deserialize)]
#[serde(remote = "ShownKind", rename_all = "snake_case")]
enum ShownKindDef {
    Null,
    Bool,
    Number,
    Text,
    Param,
}

/// A value as it was sent, already its text: no number is read again.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ShownLine {
    #[serde(with = "ShownKindDef")]
    kind: ShownKind,
    text: String,
}

impl From<Shown> for ShownLine {
    fn from(Shown { kind, text }: Shown) -> Self {
        Self { kind, text }
    }
}

impl From<ShownLine> for Shown {
    fn from(ShownLine { kind, text }: ShownLine) -> Self {
        Self { kind, text }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum WhatLine {
    Query {
        sql: String,
        values: Vec<ShownLine>,
    },
    /// As in the window: it has no statement to say.
    Run {
        name: String,
        revision: u64,
        values: Vec<(String, ShownLine)>,
    },
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ReplayableLine {
    reference: Reference,
    connection_id: String,
    connection: String,
    investigation: Option<String>,
    agent: String,
    at_ms: i64,
    what: WhatLine,
}

/// What a check of a call found.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CheckedLine {
    call: Option<Box<ReplayableLine>>,
    unavailable: Option<UnavailableLine>,
}

impl From<Checked> for CheckedLine {
    fn from(Checked { call, unavailable }: Checked) -> Self {
        let line = |call: Replayable| {
            let Replayable {
                reference,
                connection_id,
                connection,
                investigation,
                agent,
                at_ms,
                what,
            } = call;
            ReplayableLine {
                reference,
                connection_id,
                connection,
                investigation,
                agent,
                at_ms,
                what: match what {
                    What::Query { sql, values } => WhatLine::Query {
                        sql,
                        values: all(values),
                    },
                    What::Run {
                        name,
                        revision,
                        values,
                    } => WhatLine::Run {
                        name,
                        revision,
                        values: named(values),
                    },
                },
            }
        };
        Self {
            call: call.map(|call| Box::new(line(*call))),
            unavailable: unavailable.map(UnavailableLine),
        }
    }
}

impl From<CheckedLine> for Checked {
    fn from(CheckedLine { call, unavailable }: CheckedLine) -> Self {
        let read = |line: ReplayableLine| {
            let ReplayableLine {
                reference,
                connection_id,
                connection,
                investigation,
                agent,
                at_ms,
                what,
            } = line;
            Replayable {
                reference,
                connection_id,
                connection,
                investigation,
                agent,
                at_ms,
                what: match what {
                    WhatLine::Query { sql, values } => What::Query {
                        sql,
                        values: all(values),
                    },
                    WhatLine::Run {
                        name,
                        revision,
                        values,
                    } => What::Run {
                        name,
                        revision,
                        values: named(values),
                    },
                },
            }
        };
        Self {
            call: call.map(|line| Box::new(read(*line))),
            unavailable: unavailable.map(|UnavailableLine(why)| why),
        }
    }
}

/// What a replay came to. The rows are an answer as programs get it, in the
/// form their own protocol has for it, which keeps every value exactly.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ReplayedLine {
    Answered(Rows),
    Unavailable(UnavailableLine),
    Cancelled,
    Refused(String),
}

impl From<Result<Answer, NotReplayed>> for ReplayedLine {
    fn from(result: Result<Answer, NotReplayed>) -> Self {
        match result {
            Ok(Answer(rows)) => Self::Answered(rows),
            Err(NotReplayed::Unavailable(why)) => Self::Unavailable(UnavailableLine(why)),
            Err(NotReplayed::Cancelled) => Self::Cancelled,
            Err(NotReplayed::Refused(why)) => Self::Refused(why),
        }
    }
}

impl From<ReplayedLine> for Result<Answer, NotReplayed> {
    fn from(line: ReplayedLine) -> Self {
        match line {
            ReplayedLine::Answered(rows) => Ok(Answer(rows)),
            ReplayedLine::Unavailable(UnavailableLine(why)) => Err(NotReplayed::Unavailable(why)),
            ReplayedLine::Cancelled => Err(NotReplayed::Cancelled),
            ReplayedLine::Refused(why) => Err(NotReplayed::Refused(why)),
        }
    }
}
