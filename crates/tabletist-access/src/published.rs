//! Published queries: what a program may list, inspect and run on a
//! connection that offers them ([`Gateway::offered`]). A program names a
//! query and the publication it was shown, gives values by name, and is
//! answered rows: it never sends a statement, and is never told one, nor a
//! hash of one.
//!
//! A run is checked again at each step it awaits: when it finds the
//! publication, once its session is open (the gateway opens it only while
//! the publication is offered, and ends it once it is not), and once the
//! read is over. A publication that moved, was replaced or withdrawn in
//! between answers [`code::QUERY_CHANGED`] or [`code::UNKNOWN_QUERY`],
//! never another publication's rows.

use serde::{Deserialize, Serialize};
use serde_json::json;
use tabletist_db::agent::{self, Limits};
use tabletist_db::{Dialect, Error};

use crate::MAX_ANSWER_BYTES;
use crate::answer;
use crate::contract::Parameter;
use crate::gateway::{Approved, ApprovedColumn, Failure, Gateway, Level, Listed, Offered};
use crate::operations::{Capabilities, within};
use crate::refusal::{Refused, code};
use crate::service::Note;
use crate::stop::{Stop, Why};
use crate::wire::{InspectAsked, QueriesAsked, Response, RunAsked};

/// The most characters of a caller's name a refusal repeats.
const MAX_ECHO_CHARS: usize = 80;

/// A connection that offers programs its published queries and nothing
/// else, as a session of revision 3 is told of it: no placeholder style,
/// no way it runs a statement, nothing of what it hides or masks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublishedInfo {
    pub name: String,
    pub engine: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub environment: Option<String>,
    /// Always `published`.
    pub access: String,
    /// `queries` only while it offers a publication: one whose last was
    /// withdrawn offers nothing, and says so, as a Read connection does.
    /// Its access stays `published`.
    pub capabilities: Capabilities,
    pub rows: u32,
    pub timeout_ms: u64,
}

impl PublishedInfo {
    pub fn of(offered: &Offered) -> Self {
        let listed = &offered.listed;
        Self {
            name: listed.name.clone(),
            engine: listed.dialect.agent_support().engine.to_owned(),
            environment: listed.environment.clone(),
            access: "published".to_owned(),
            capabilities: Capabilities {
                list_schemas: false,
                list_tables: false,
                describe_tables: false,
                query: false,
                parameters: false,
                explain: false,
                write: false,
                queries: (!offered.operations.is_empty()).then_some(true),
            },
            rows: listed.limits.rows,
            timeout_ms: millis(listed.limits),
        }
    }
}

/// A published query as a program may know it: its name, its words, its
/// parameters and the columns it answers. Never its statement.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueryInfo {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    pub revision: u64,
    pub publication: String,
    pub parameters: Vec<Parameter>,
    pub columns: Vec<ApprovedColumn>,
    /// Its limits now, where one query is asked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
}

impl QueryInfo {
    fn of(approved: &Approved) -> Self {
        Self {
            name: approved.name.clone(),
            title: approved.title.clone(),
            description: approved.description.clone(),
            revision: approved.revision,
            publication: approved.publication.clone(),
            parameters: approved.parameters.clone(),
            columns: approved.columns.clone(),
            rows: None,
            timeout_ms: None,
        }
    }
}

/// Which publication a run ran.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ran {
    pub name: String,
    pub revision: u64,
    pub publication: String,
}

/// The columns of an answer as a publication keeps them: each one's name,
/// and the database's word for its type, or the answer's kind where it
/// gives none. The preview that is approved and every run are read by
/// this one rule.
pub fn columns_of(answer: &agent::Answer) -> Vec<ApprovedColumn> {
    answer
        .columns
        .iter()
        .map(|column| ApprovedColumn {
            name: column.name.clone(),
            kind: match column.type_name.is_empty() {
                true => format!("{:?}", column.kind).to_lowercase(),
                false => column.type_name.to_lowercase(),
            },
        })
        .collect()
}

/// Whether `answer`'s columns are `approved`: the same names in the same
/// order, and the same kind where the database names the column's type.
/// Where it names none (an expression on SQLite), the kind follows the
/// values the run read, a NULL's among them, and is not compared.
pub fn columns_match(approved: &[ApprovedColumn], answer: &agent::Answer) -> bool {
    let now = columns_of(answer);
    approved.len() == now.len()
        && approved
            .iter()
            .zip(&now)
            .zip(&answer.columns)
            .all(|((approved, now), column)| {
                approved.name == now.name
                    && (column.type_name.is_empty() || approved.kind == now.kind)
            })
}

/// The connection that offers its published queries under `name`, or the
/// refusal a name nothing offers gets: the same as for a connection that
/// is Off. One that is read and can have none (ClickHouse) offers none.
fn find_offered<G: Gateway>(gateway: &G, name: &str) -> Result<Offered, Refused> {
    gateway
        .offered()
        .into_iter()
        .find(|offered| offered.listed.name == name)
        .or_else(|| none_of(gateway, name))
        .ok_or_else(|| {
            let name = echo(name);
            Refused::new(
                code::UNKNOWN_CONNECTION,
                format!("No connection named {name}. `tabletist connections` lists the names."),
            )
        })
}

/// The connection called `name`, with no published query, where it is read
/// on an engine that has none.
fn none_of<G: Gateway>(gateway: &G, name: &str) -> Option<Offered> {
    let listed = gateway
        .connections()
        .into_iter()
        .find(|listed| listed.name == name)?;
    match listed.dialect {
        Dialect::ClickHouse => Some(Offered {
            listed,
            level: Level::Read,
            operations: Vec::new(),
        }),
        Dialect::Postgres
        | Dialect::MySql
        | Dialect::Sqlite
        | Dialect::BigQuery
        | Dialect::DuckDb => None,
    }
}

/// Whether a connection is offered for its published queries only.
pub fn published_only<G: Gateway>(gateway: &G, name: &str) -> Option<Offered> {
    gateway
        .offered()
        .into_iter()
        .find(|offered| offered.listed.name == name && offered.level == Level::Published)
}

/// The published queries of a connection.
pub fn queries<G: Gateway>(
    gateway: &G,
    asked: &QueriesAsked,
    note: &mut Note,
) -> Result<Response, Refused> {
    let offered = find_offered(gateway, &asked.connection)?;
    note.connection = Some((offered.listed.id.clone(), offered.listed.name.clone()));
    let queries: Vec<QueryInfo> = offered.operations.iter().map(QueryInfo::of).collect();
    note.rows = Some(queries.len() as u64);
    Ok(Response::Queries {
        connection: offered.listed.name,
        queries,
    })
}

/// One published query, with the limits it runs within now.
pub fn inspect<G: Gateway>(
    gateway: &G,
    asked: &InspectAsked,
    note: &mut Note,
) -> Result<Response, Refused> {
    let offered = find_offered(gateway, &asked.connection)?;
    note.connection = Some((offered.listed.id.clone(), offered.listed.name.clone()));
    note.request = Some(json!({ "query": echo(&asked.query) }).to_string());
    let approved = offered
        .operations
        .iter()
        .find(|approved| approved.name == asked.query)
        .ok_or_else(|| unknown_query(&asked.query, &offered.listed.name))?;
    note.request = Some(logged(approved));
    note.rows = Some(1);
    let limits = least(approved.limits, offered.listed.limits);
    let mut query = QueryInfo::of(approved);
    query.rows = Some(limits.rows);
    query.timeout_ms = Some(millis(limits));
    Ok(Response::Inspected { query })
}

/// Runs the publication `asked` names, with its values, within the least
/// of what it asks, the connection's limits now and the publication's.
pub async fn run<G: Gateway>(
    gateway: &G,
    stop: &Stop,
    asked: &RunAsked,
    note: &mut Note,
) -> Result<Response, Refused> {
    let offered = find_offered(gateway, &asked.connection)?;
    let listed = offered.listed.clone();
    note.connection = Some((listed.id.clone(), listed.name.clone()));
    note.request = Some(
        json!({ "query": echo(&asked.query), "publication": echo(&asked.publication) }).to_string(),
    );
    note.holds(&listed)?;
    let approved = pinned(&offered, asked)?;
    note.request = Some(logged(&approved));
    if asked.asked.rows == Some(0) || asked.asked.timeout_ms == Some(0) {
        return Err(Refused::new(
            code::INVALID_ARGUMENTS,
            "A limit of rows or of time is more than 0.",
        ));
    }
    let limits = asked.asked.within(least(approved.limits, listed.limits));
    // Its values, read by its parameters' types, in its placeholders'
    // order: a problem names the parameter, never the value.
    let params: Vec<agent::Param> =
        crate::contract::bind(&approved.parameters, &approved.slots, &asked.values.given())
            .map_err(|problem| Refused::new(problem.code(), problem.to_string()))?
            .into_iter()
            .map(crate::contract::Bound::param)
            .collect();
    // An engine that cannot keep what is hidden reads nothing while
    // anything is.
    if agent::unguarded(listed.dialect, &listed.sources).is_some() {
        return Err(paused(&approved.name));
    }
    // The statement is checked again, as it was when it was approved.
    let (dialect, sql) = (approved.dialect, approved.sql.clone());
    let read = tokio::task::spawn_blocking(move || agent::check_read(dialect, &sql, &params))
        .await
        .map_err(|_| paused(&approved.name))?
        .map_err(|refusal| {
            rounded(&refusal, &approved).unwrap_or_else(|| paused(&approved.name))
        })?;
    // Boxed, with the read after it, as a statement's are.
    let session =
        Box::pin(gateway.open_operation(&listed.id, &approved.publication, stop.token())).await;
    let session = settled(session, stop, &listed, limits)?;
    // What waited for its turn, or opened, is checked again: the
    // publication is still the one in force, on the connection as it was.
    still(gateway, &offered, &approved, asked)?;
    note.ran_as = Some(dialect.agent_support().execution.ran_as());
    let reading = Box::pin(crate::operations::read_in(
        &session,
        &read,
        limits,
        &listed.sources,
        note,
    ));
    let (schema, answer) = within(stop, limits, reading).await;
    // And once more after the read, whatever it came to: a run whose
    // publication was withdrawn while it ran answers nothing of it, and
    // says that rather than how its read ended.
    if stop.why() != Some(Why::Stopped) {
        still(gateway, &offered, &approved, asked)?;
    }
    let answer = settled(answer, stop, &listed, limits)?;
    if !columns_match(&approved.columns, &answer) {
        return Err(Refused::new(
            code::OPERATIONS_PAUSED,
            format!(
                "The result's columns changed since {} was published: it is paused until it is \
                 published again in Tabletist.",
                approved.name
            ),
        ));
    }
    note.took = Some(answer.elapsed);
    let rows = answer::bound(&answer, MAX_ANSWER_BYTES).map_err(|_| {
        Refused::new(
            code::TOO_LARGE,
            "The answer's columns alone are more than an answer may hold.",
        )
    })?;
    note.rows = Some(rows.rows.len() as u64);
    note.columns = Some(rows.columns.len() as u64);
    note.matched = rows.cut.is_none().then_some(rows.rows.len() as u64);
    let masked: Vec<&str> = rows
        .columns
        .iter()
        .filter(|column| column.masked)
        .map(|column| column.name.as_str())
        .collect();
    note.masked = (!masked.is_empty()).then(|| json!(masked).to_string());
    // Its values go with the note to be sealed, or dropped, as the
    // service decides: never into the entry's own columns.
    note.pins = note.tracked.then(|| crate::tracked::Pins {
        target: listed.target.clone(),
        schema,
        asked: asked.asked,
        values: Some(asked.values.clone()),
    });
    Ok(Response::Ran {
        query: Ran {
            name: approved.name.clone(),
            revision: approved.revision,
            publication: approved.publication.clone(),
        },
        rows,
    })
}

/// The publication `asked` pins, on the connection it names: its token,
/// under the name asked, on that connection. Another publication of the
/// name in force is [`code::QUERY_CHANGED`], none [`code::UNKNOWN_QUERY`].
fn pinned(offered: &Offered, asked: &RunAsked) -> Result<Approved, Refused> {
    let current = offered
        .operations
        .iter()
        .find(|approved| approved.name == asked.query);
    let found = offered.operations.iter().find(|approved| {
        approved.publication == asked.publication
            && approved.name == asked.query
            && approved.connection == offered.listed.id
    });
    match (found, current) {
        (Some(found), _) => Ok(found.clone()),
        (None, Some(current)) => Err(changed(current)),
        (None, None) => Err(unknown_query(&asked.query, &offered.listed.name)),
    }
}

/// Whether the connection and the publication are what the run began
/// with: the refusal where either is not.
fn still<G: Gateway>(
    gateway: &G,
    offered: &Offered,
    approved: &Approved,
    asked: &RunAsked,
) -> Result<(), Refused> {
    let now = gateway
        .offered()
        .into_iter()
        .find(|now| now.listed.id == offered.listed.id);
    let Some(now) = now else {
        return Err(unknown_query(&asked.query, &offered.listed.name));
    };
    let same = now.listed == offered.listed && now.operations.iter().any(|now| now == approved);
    if same {
        return Ok(());
    }
    match now
        .operations
        .iter()
        .find(|approved| approved.name == asked.query)
    {
        Some(current) if now.listed.name == offered.listed.name => Err(changed(current)),
        _ => Err(unknown_query(&asked.query, &offered.listed.name)),
    }
}

/// What the gateway's answer is to the caller. A database's error is its
/// code alone: its words can quote the statement, a value or a row.
fn settled<T>(
    result: Result<T, Failure>,
    stop: &Stop,
    listed: &Listed,
    limits: Limits,
) -> Result<T, Refused> {
    match (result, stop.why()) {
        (_, Some(Why::Stopped)) => Err(Refused::stopped()),
        (Ok(done), _) => Ok(done),
        (Err(Failure::Database(Error::Query { code: coded, .. })), _) => {
            let coded = coded
                .filter(|coded| {
                    coded.len() <= 12 && coded.chars().all(|c| c.is_ascii_alphanumeric())
                })
                .map(|coded| format!(" (SQLSTATE {coded})"))
                .unwrap_or_default();
            Err(Refused::new(
                code::QUERY_FAILED,
                format!("The query failed on the database{coded}."),
            ))
        }
        (Err(Failure::Database(Error::Agent(_))), _) => Err(Refused::new(
            code::OPERATIONS_PAUSED,
            "The query no longer passes Tabletist's checks on this connection: it is paused \
             until it is published again.",
        )),
        (Err(failure), why) => {
            let refused = Refused::failed(failure, &listed.name, limits, why);
            match refused.code == code::TIMEOUT && limits.timeout < listed.limits.timeout {
                true => Err(Refused::timeout_asked(limits.timeout)),
                false => Err(refused),
            }
        }
    }
}

fn least(a: Limits, b: Limits) -> Limits {
    Limits {
        rows: a.rows.min(b.rows),
        timeout: a.timeout.min(b.timeout),
    }
}

fn millis(limits: Limits) -> u64 {
    u64::try_from(limits.timeout.as_millis()).unwrap_or(u64::MAX)
}

fn echo(text: &str) -> String {
    text.chars().take(MAX_ECHO_CHARS).collect()
}

/// What the log keeps of a call on a publication: its name, token and
/// revision. Never its statement, and never a value.
fn logged(approved: &Approved) -> String {
    json!({
        "query": approved.name,
        "publication": approved.publication,
        "revision": approved.revision,
    })
    .to_string()
}

fn unknown_query(query: &str, connection: &str) -> Refused {
    let query = echo(query);
    Refused::new(
        code::UNKNOWN_QUERY,
        format!(
            "No published query named {query} on {connection}. `tabletist queries` lists them."
        ),
    )
}

fn changed(current: &Approved) -> Refused {
    Refused::new(
        code::QUERY_CHANGED,
        format!(
            "{} changed: revision {} is in force now. Inspect it, then run it again.",
            current.name, current.revision
        ),
    )
}

/// A value its engine would round, said by its parameter's name, never
/// its value: SQLite's numbers, or the DECIMAL a MySQL placeholder casts it
/// to. `None` for any other refusal.
fn rounded(refusal: &agent::Refusal, approved: &Approved) -> Option<Refused> {
    use agent::{ParamFault, Refusal};
    let name = |position: usize| {
        approved
            .slots
            .get(position.checked_sub(1)?)
            .and_then(|slot| approved.parameters.get(*slot))
            .map(|parameter| parameter.name.clone())
    };
    let message = match refusal {
        Refusal::InvalidParams(ParamFault::Inexact(position)) => format!(
            "Parameter {} is a decimal SQLite would lose significant digits of: SQLite has no \
             decimal type, and keeps a number as a 64-bit integer or a binary floating-point \
             double. Give fewer significant digits, or whole minor units (cents) as an integer.",
            name(*position)?
        ),
        Refusal::InvalidParams(ParamFault::DecimalDoesNotFit {
            position,
            precision,
            scale,
        }) => format!(
            "Parameter {} has more digits than DECIMAL({precision},{scale}) holds, which would \
             round it: at most {} before the point and {scale} after it.",
            name(*position)?,
            precision - scale
        ),
        _ => return None,
    };
    Some(Refused::new(code::INVALID_PARAMS, message))
}

fn paused(name: &str) -> Refused {
    Refused::new(
        code::OPERATIONS_PAUSED,
        format!(
            "{name} is paused: it no longer passes Tabletist's checks on this connection. It \
             runs again once it is published again."
        ),
    )
}

/// What a session of revision 3 is answered for a request that reads a
/// connection's schema or runs a statement, on a connection that offers
/// its published queries only.
pub(crate) fn operations_only(name: &str) -> Refused {
    let name = echo(name);
    Refused::new(
        code::OPERATIONS_ONLY,
        format!("{name} offers its published queries only. `tabletist queries {name}` lists them."),
    )
}
