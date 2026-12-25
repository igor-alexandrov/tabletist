//! The command line's operations: each [`crate::wire::Request`] run
//! through [`crate::operations`], as the tools run theirs, and answered as
//! a [`crate::wire::Response`].

use std::sync::Arc;

use crate::gateway::{Gateway, Level, Listed};
use crate::keys;
use crate::notes::Notes;
use crate::operations::{self, Described, Listing, kept, kept_values};
use crate::published::{self, PublishedInfo};
use crate::refusal::{Refused, code};
use crate::service::{MAX_MESSAGE_BYTES, Note};
use crate::stop::Stop;
use crate::wire::{self, Request, Response};

/// The most characters of a name a refusal repeats.
const MAX_ECHO_CHARS: usize = 80;

/// How many times an answer that tells the person's descriptions is read,
/// where what programs get changed while it was read, before it is given
/// up (and told without them, or refused).
const NOTED_TRIES: usize = 2;

/// Whether the descriptions `taken` before an answer was read are still
/// the very ones served for `listed`, and `listed` is still served as it
/// was: nothing was unshared, masked, hidden or moved since.
fn still_noted<G: Gateway>(gateway: &G, listed: &Listed, taken: &Arc<Notes>) -> bool {
    gateway
        .notes(listed)
        .is_some_and(|now| Arc::ptr_eq(&now, taken))
}

/// What an answer read with the person's descriptions came to.
enum Noted<T> {
    /// Read with the descriptions served before and after.
    Told(T),
    /// None are served for the connection.
    None,
    /// What programs get changed each time it was read.
    Changed,
}

/// Reads `$read` with the descriptions served for `$listed` now, bound
/// to `$notes`, and answers it only where the same are served once it is
/// read, trying [`NOTED_TRIES`] times. A macro, not a function taking a
/// closure: the server's tasks must stay `Send`.
macro_rules! noted_read {
    ($gateway:expr, $listed:expr, |$notes:ident| $read:expr) => {{
        let mut noted = Noted::Changed;
        for _ in 0..NOTED_TRIES {
            let Some($notes) = $gateway.notes($listed) else {
                noted = Noted::None;
                break;
            };
            let answer = $read;
            if still_noted($gateway, $listed, &$notes) {
                noted = Noted::Told(answer);
                break;
            }
        }
        noted
    }};
}

/// `table` described as `describe` tells it, with the descriptions of
/// `notes` where they may be told.
async fn described<G: Gateway>(
    gateway: &G,
    stop: &Stop,
    listed: &Listed,
    asked: &[String],
    notes: Option<&Notes>,
) -> Result<Vec<(String, Described)>, Refused> {
    // Boxed: tried up to three times in one request, its future would
    // make the request's too large for the thread it runs on.
    Box::pin(operations::describe_noted(
        gateway,
        stop,
        listed,
        asked,
        "describe",
        notes,
        |_| true,
    ))
    .await
}

/// What programs get changed each time the answer was read.
fn changed_while_read() -> Refused {
    Refused::new(
        code::BUSY,
        "What programs may be told of this connection changed while it was read. Run the \
         command again.",
    )
}

/// Runs `request` for a command line of protocol revision `revision`,
/// and says what the log keeps of it.
///
/// A session below [`wire::OPERATIONS_REVISION`] (and every MCP session)
/// is a Read-only session: a connection that offers only its published
/// queries does not exist to it, and it cannot ask for one. A session of
/// that revision or above is told of such connections, and may list,
/// inspect and run published queries; on one, any other request is
/// refused `operations_only`.
pub async fn run<G: Gateway>(
    gateway: &G,
    stop: &Stop,
    request: &Request,
    revision: u32,
) -> (Result<Response, Refused>, Note) {
    run_noting(gateway, stop, request, revision, Note::default()).await
}

/// [`run`], with the note it begins with.
async fn run_noting<G: Gateway>(
    gateway: &G,
    stop: &Stop,
    request: &Request,
    revision: u32,
    mut note: Note,
) -> (Result<Response, Refused>, Note) {
    let answer = match request {
        // A proposal is made by someone: [`run_by`]. The service takes a
        // tracked request apart first.
        Request::Propose(_) | Request::Proposal(_) | Request::Tracked(_) => Err(unreadable()),
        Request::Keys(_) | Request::InspectKey(_) | Request::KeyTtl(_)
            if revision < wire::KEYS_REVISION =>
        {
            Err(unreadable())
        }
        // Boxed, as each of the reads below is.
        Request::Keys(asked) => {
            Box::pin(keys::answer(
                gateway,
                stop,
                keys::Asked::List(asked),
                &mut note,
            ))
            .await
        }
        Request::InspectKey(asked) => {
            Box::pin(keys::answer(
                gateway,
                stop,
                keys::Asked::Inspect(asked),
                &mut note,
            ))
            .await
        }
        Request::KeyTtl(asked) => {
            Box::pin(keys::answer(
                gateway,
                stop,
                keys::Asked::Ttl(asked),
                &mut note,
            ))
            .await
        }
        Request::Connections
        | Request::Capabilities { .. }
        | Request::Schemas { .. }
        | Request::Tables { .. }
        | Request::Describe { .. }
        | Request::Query { .. }
        | Request::Search { .. }
        | Request::Status
        | Request::Queries(_)
        | Request::Inspect(_)
        | Request::Run(_)
        | Request::Guidance(_) => match revision >= wire::OPERATIONS_REVISION {
            true => operations(gateway, stop, request, revision, &mut note)
                .await
                .and_then(within_a_message),
            false => old(gateway, stop, request, &mut note).await,
        },
    };
    let answer = answer.map_err(|refused| refused.reworded(in_its_words));
    (answer, note)
}

/// [`run`], for a command line of a known session, `by`: from
/// [`wire::PROPOSALS_REVISION`] on, it may propose changes and ask where
/// one stands. With `tracked`, a read also notes what it ran against
/// ([`Note::pins`]).
pub async fn run_by<G: Gateway>(
    gateway: &G,
    stop: &Stop,
    request: &Request,
    revision: u32,
    by: &crate::proposals::By,
    tracked: bool,
) -> (Result<Response, Refused>, Note) {
    let proposing = match request {
        Request::Propose(_) | Request::Proposal(_) => revision >= wire::PROPOSALS_REVISION,
        _ => false,
    };
    if !proposing {
        let note = Note {
            tracked,
            ..Note::default()
        };
        return run_noting(gateway, stop, request, revision, note).await;
    }
    let mut note = Note::default();
    let answer = match request {
        Request::Propose(asked) => match published::published_only(gateway, &asked.connection) {
            Some(offered) => {
                note.connection = Some((offered.listed.id.clone(), offered.listed.name.clone()));
                Err(published::operations_only(&offered.listed.name))
            }
            None => match redis_named(gateway, Some(&asked.connection), revision) {
                Some(listed) => Err(keys_only(&listed, &mut note)),
                None => propose(gateway, stop, asked, by, &mut note).await,
            },
        },
        Request::Proposal(asked) => crate::proposals::ProposalId::parse(&asked.id)
            .ok_or_else(crate::proposed::unknown_proposal)
            .and_then(|id| gateway.proposal(&id))
            .map(|proposal| Response::Proposal { proposal }),
        _ => Err(unreadable()),
    };
    (answer, note)
}

/// Runs `request`, a call of the log's, again for the person, held to
/// `held` ([`Service::replay`](crate::Service::replay)): as a command line
/// of this version is answered now. Only what reads may be run again.
pub(crate) async fn replay<G: Gateway>(
    gateway: &G,
    stop: &Stop,
    request: &Request,
    held: &crate::tracked::HeldTo,
) -> (Result<Response, Refused>, Note) {
    let note = Note {
        held: Some(held.clone()),
        ..Note::default()
    };
    match request {
        Request::Query { .. } | Request::Run(_) => {
            run_noting(gateway, stop, request, wire::REVISION, note).await
        }
        Request::Status
        | Request::Connections
        | Request::Capabilities { .. }
        | Request::Schemas { .. }
        | Request::Tables { .. }
        | Request::Describe { .. }
        | Request::Search { .. }
        | Request::Queries(_)
        | Request::Inspect(_)
        | Request::Guidance(_)
        | Request::Propose(_)
        | Request::Proposal(_)
        // The log keeps no key, so there is none to read again.
        | Request::Keys(_)
        | Request::InspectKey(_)
        | Request::KeyTtl(_)
        | Request::Tracked(_) => (Err(unreadable()), note),
    }
}

/// A program's proposal: checked as it came, then previewed and held by
/// the app. The log keeps its connection and its count of changes, never
/// a value, a name or its reason.
async fn propose<G: Gateway>(
    gateway: &G,
    stop: &Stop,
    asked: &crate::proposed::ProposeAsked,
    by: &crate::proposals::By,
    note: &mut Note,
) -> Result<Response, Refused> {
    let listed = operations::find(gateway, &asked.connection)
        .map_err(|_| unknown_connection(&asked.connection))?;
    note.connection = Some((listed.id.clone(), listed.name.clone()));
    let crate::proposed::Checked { reason, proposal } = asked.proposal.check()?;
    // A statement's rows are counted by the preview, not here.
    note.rows = match &proposal {
        tabletist_db::proposal::Proposal::Changes(request) => Some(request.changes.len() as u64),
        tabletist_db::proposal::Proposal::Sql(_) => None,
    };
    let proposal = gateway
        .propose(&listed, &reason, &proposal, by, stop.token())
        .await?;
    Ok(Response::Proposal { proposal })
}

/// What a Read-only session is answered: as before, and nothing of
/// published queries, which its client cannot ask for.
async fn old<G: Gateway>(
    gateway: &G,
    stop: &Stop,
    request: &Request,
    note: &mut Note,
) -> Result<Response, Refused> {
    match request {
        Request::Queries(_)
        | Request::Inspect(_)
        | Request::Run(_)
        | Request::Guidance(_)
        | Request::Propose(_)
        | Request::Proposal(_)
        | Request::Keys(_)
        | Request::InspectKey(_)
        | Request::KeyTtl(_)
        | Request::Tracked(_) => Err(unreadable()),
        // A field its client cannot send.
        Request::Search { asked, .. } if asked.descriptions => Err(unreadable()),
        _ => answer(gateway, stop, request, note, false).await,
    }
}

/// The Redis connection of that name, to a session told of them.
fn redis_named<G: Gateway>(
    gateway: &G,
    name: Option<&str>,
    revision: u32,
) -> Option<keys::RedisListed> {
    match revision >= wire::KEYS_REVISION {
        true => keys::named(gateway, name?),
        false => None,
    }
}

/// What a request for SQL is answered on a Redis connection.
fn keys_only(listed: &keys::RedisListed, note: &mut Note) -> Refused {
    note.connection = Some((listed.id.clone(), listed.name.clone()));
    keys::keys_only(&listed.name)
}

/// What a session of revision 3 or above is answered, but for proposals
/// and keys.
async fn operations<G: Gateway>(
    gateway: &G,
    stop: &Stop,
    request: &Request,
    revision: u32,
    note: &mut Note,
) -> Result<Response, Refused> {
    if let Some(listed) = redis_named(gateway, request.connection(), revision) {
        return match request {
            Request::Capabilities { .. } => {
                note.connection = Some((listed.id.clone(), listed.name.clone()));
                let connection = keys::RedisInfo::of(&listed);
                note.redis = Some(listed);
                Ok(Response::KeysOffered { connection })
            }
            _ => Err(keys_only(&listed, note)),
        };
    }
    let only = request
        .connection()
        .and_then(|name| published::published_only(gateway, name));
    match (request, only) {
        (Request::Queries(asked), _) => published::queries(gateway, asked, note),
        (Request::Inspect(asked), _) => published::inspect(gateway, asked, note),
        (Request::Run(asked), _) => published::run(gateway, stop, asked, note).await,
        (Request::Connections, _) => {
            let mut connections = operations::connections(gateway);
            // Said only where it is so: a Read connection that offers no
            // publication is told as it always was.
            for connection in &mut connections {
                connection.capabilities.queries = gateway
                    .offered()
                    .iter()
                    .any(|offered| {
                        offered.listed.name == connection.name && !offered.operations.is_empty()
                    })
                    .then_some(true);
            }
            let published: Vec<PublishedInfo> = gateway
                .offered()
                .iter()
                .filter(|offered| offered.level == Level::Published)
                .map(PublishedInfo::of)
                .collect();
            let redis: Vec<keys::RedisInfo> = match revision >= wire::KEYS_REVISION {
                true => gateway.redis().iter().map(keys::RedisInfo::of).collect(),
                false => Vec::new(),
            };
            note.rows = Some((connections.len() + published.len() + redis.len()) as u64);
            Ok(Response::Connections {
                connections,
                published,
                redis,
            })
        }
        (Request::Capabilities { .. }, Some(offered)) => {
            note.connection = Some((offered.listed.id.clone(), offered.listed.name.clone()));
            Ok(Response::Offered {
                connection: PublishedInfo::of(&offered),
            })
        }
        (Request::Capabilities { connection }, None) => {
            let answered = answer(gateway, stop, request, note, true).await?;
            Ok(match answered {
                Response::Capabilities {
                    connection: mut info,
                } => {
                    info.capabilities.queries = gateway
                        .offered()
                        .iter()
                        .any(|offered| {
                            offered.listed.name == *connection && !offered.operations.is_empty()
                        })
                        .then_some(true);
                    Response::Capabilities { connection: info }
                }
                other => other,
            })
        }
        (_, Some(offered)) => {
            note.connection = Some((offered.listed.id.clone(), offered.listed.name.clone()));
            Err(published::operations_only(&offered.listed.name))
        }
        (Request::Guidance(asked), None) => {
            let listed = operations::find(gateway, &asked.connection)
                .map_err(|_| unknown_connection(&asked.connection))?;
            note.connection = Some((listed.id.clone(), listed.name.clone()));
            let guidance = noted_read!(gateway, &listed, |notes| match notes.guidance.is_empty() {
                true => (Vec::new(), false),
                false => Box::pin(operations::guidance(gateway, stop, &listed, &notes)).await?,
            });
            let (guidance, cut) = match guidance {
                Noted::Told(told) => told,
                Noted::None => (Vec::new(), false),
                Noted::Changed => return Err(changed_while_read()),
            };
            note.rows = Some(guidance.len() as u64);
            Ok(Response::Guidance {
                connection: listed.name,
                guidance,
                cut,
            })
        }
        (_, None) => answer(gateway, stop, request, note, true).await,
    }
}

/// A discovery answer of a revision 3 session, refused where its line, as
/// the service writes it (each escape counted, and its newline), would be
/// longer than [`MAX_MESSAGE_BYTES`]: a client is never sent a line it
/// cannot be expected to read whole, and nothing of the answer is sent.
/// A run's rows are bounded on their own ([`crate::MAX_ANSWER_BYTES`]).
fn within_a_message(response: Response) -> Result<Response, Refused> {
    let response = described_within_a_message(response);
    let discovery = match &response {
        Response::Connections { .. }
        | Response::Capabilities { .. }
        | Response::Offered { .. }
        | Response::Queries { .. }
        | Response::Inspected { .. }
        | Response::KeysOffered { .. }
        | Response::Guidance { .. } => true,
        Response::Ran { .. }
        | Response::Schemas { .. }
        | Response::Tables { .. }
        | Response::Described { .. }
        | Response::Rows { .. }
        | Response::Found { .. }
        | Response::Status { .. }
        | Response::Proposal { .. }
        // Bounded as they are made ([`crate::MAX_ANSWER_BYTES`]).
        | Response::Keys { .. }
        | Response::KeyInspected { .. }
        | Response::KeyTtl { .. }
        | Response::Refused { .. }
        | Response::Tracked { .. } => false,
    };
    if !discovery {
        return Ok(response);
    }
    let bytes = serde_json::to_vec(&response).map_or(usize::MAX, |line| line.len() + 1);
    if bytes > MAX_MESSAGE_BYTES {
        return Err(Refused::new(
            code::TOO_LARGE,
            "The answer is larger than one message may be (1 MB). Ask for one connection or one \
             query.",
        ));
    }
    Ok(response)
}

/// A table's description that, with the person's descriptions, would be
/// longer than one message: told without them, and saying so. Without
/// them it is answered as it always was.
fn described_within_a_message(response: Response) -> Response {
    let Response::Described { mut table } = response else {
        return response;
    };
    let noted = table.description.is_some()
        || table
            .columns
            .iter()
            .any(|column| column.description.is_some());
    let bytes = |table: &crate::operations::TableDescription| {
        serde_json::to_vec(&Response::Described {
            table: table.clone(),
        })
        .map_or(usize::MAX, |line| line.len() + 1)
    };
    if noted && bytes(&table) > MAX_MESSAGE_BYTES {
        table.description = None;
        for column in &mut table.columns {
            column.description = None;
        }
        table.descriptions_cut = true;
    }
    Response::Described { table }
}

/// What a request this session's revision cannot send is answered: as a
/// line that does not read.
pub fn unreadable() -> Refused {
    Refused::new(
        code::INVALID_ARGUMENTS,
        "Tabletist could not read the command's request. Run the same version of tabletist as \
         the app.",
    )
}

/// A refusal's sentence as the command line says it: the check names the
/// MCP tools a statement goes through, and here it went through commands.
fn in_its_words(message: &str) -> String {
    message
        .replace(
            "run_query only runs reads",
            "tabletist query only runs reads",
        )
        .replace("Use describe_schema.", "Use tabletist describe.")
}

async fn answer<G: Gateway>(
    gateway: &G,
    stop: &Stop,
    request: &Request,
    note: &mut Note,
    noted: bool,
) -> Result<Response, Refused> {
    // The connection a request names, found as a tool finds it, and
    // refused in the command line's words.
    let mut find = |connection: &str| {
        let listed =
            operations::find(gateway, connection).map_err(|_| unknown_connection(connection))?;
        note.connection = Some((listed.id.clone(), listed.name.clone()));
        Ok::<_, Refused>(listed)
    };
    match request {
        Request::Connections => {
            let connections = operations::connections(gateway);
            note.rows = Some(connections.len() as u64);
            Ok(Response::Connections {
                connections,
                published: Vec::new(),
                redis: Vec::new(),
            })
        }
        Request::Capabilities { connection } => Ok(Response::Capabilities {
            connection: operations::ConnectionInfo::of(&find(connection)?),
        }),
        Request::Schemas { connection } => {
            let listed = find(connection)?;
            let schemas = operations::schemas(gateway, stop, &listed).await?;
            note.rows = Some(schemas.names.len() as u64);
            Ok(Response::Schemas { schemas })
        }
        Request::Tables { connection, schema } => {
            let listed = find(connection)?;
            let Listing { objects, .. } =
                operations::listing(gateway, stop, &listed, schema.as_deref()).await?;
            let Some((schema, tables)) = objects else {
                return Err(Refused::new(
                    code::INVALID_ARGUMENTS,
                    "This connection has no schema of its own to list. Name one with --schema.",
                ));
            };
            note.rows = Some(tables.len() as u64);
            Ok(Response::Tables { schema, tables })
        }
        Request::Describe { connection, table } => {
            let listed = find(connection)?;
            note.request = Some(kept(table));
            let asked = [table.clone()];
            // The person's descriptions, to a session of revision 3 only,
            // and only where they are served still once the table is read.
            let unnoted = async || described(gateway, stop, &listed, &asked, None).await;
            let described = match noted {
                false => unnoted().await?,
                true => match noted_read!(gateway, &listed, |notes| {
                    described(gateway, stop, &listed, &asked, Some(&notes)).await?
                }) {
                    Noted::Told(described) => described,
                    Noted::None => unnoted().await?,
                    // Changed each time it was read: told as it is now,
                    // with none of them.
                    Noted::Changed => unnoted().await?,
                },
            }
            .pop()
            .map(|(_, described)| described);
            let echo: String = table.chars().take(MAX_ECHO_CHARS).collect();
            match described {
                Some(Described::Table(table)) => {
                    note.rows = Some(1);
                    note.columns = Some(table.columns.len() as u64);
                    Ok(Response::Described { table: *table })
                }
                Some(Described::Hidden) => Err(Refused::new(
                    code::TABLE_HIDDEN,
                    format!("{echo} is hidden from agents on this connection."),
                )),
                // One name, and nothing it has to fit: never left out.
                Some(Described::NotFound | Described::LeftOut) | None => Err(Refused::new(
                    code::UNKNOWN_TABLE,
                    format!(
                        "No table or view named {echo}. `tabletist tables` lists them; write \
                         one of another schema as schema.table."
                    ),
                )),
            }
        }
        Request::Query {
            connection,
            sql,
            params,
            asked,
        } => {
            let listed = find(connection)?;
            note.sql = Some(kept(sql));
            note.params = (!params.is_empty()).then(|| kept_values(params));
            let params = operations::params(params)?;
            let rows = operations::read(gateway, stop, &listed, sql, params, *asked, note).await?;
            Ok(Response::Rows { rows })
        }
        Request::Search { connection, asked } if asked.descriptions => {
            if !noted {
                return Err(unreadable());
            }
            let listed = find(connection)?;
            note.request = Some(kept(&asked.pattern));
            let found = noted_read!(gateway, &listed, |notes| {
                Box::pin(crate::search::search_described(
                    gateway, stop, &listed, asked, &notes,
                ))
                .await?
            });
            let found = match found {
                Noted::Told(found) => found,
                Noted::Changed => return Err(changed_while_read()),
                // Nothing shared: an empty answer, after the same checks of
                // the pattern, the schema and the kind.
                Noted::None => {
                    Box::pin(crate::search::search_described(
                        gateway,
                        stop,
                        &listed,
                        asked,
                        &Notes::default(),
                    ))
                    .await?
                }
            };
            note.rows = Some(found.matches.len() as u64);
            Ok(Response::Found { found })
        }
        Request::Search { connection, asked } => {
            let listed = find(connection)?;
            note.request = Some(kept(&asked.pattern));
            let found = crate::search::search(gateway, stop, &listed, asked).await?;
            note.rows = Some(found.matches.len() as u64);
            Ok(Response::Found { found })
        }
        // The service answers it before any session: here only for a
        // caller that runs requests itself.
        Request::Status => Ok(Response::Status {
            version: String::new(),
            connections: gateway.connections().len(),
            proposals: None,
            redis: None,
        }),
        Request::Queries(_)
        | Request::Inspect(_)
        | Request::Run(_)
        | Request::Guidance(_)
        | Request::Propose(_)
        | Request::Proposal(_)
        | Request::Keys(_)
        | Request::InspectKey(_)
        | Request::KeyTtl(_)
        // The service takes it apart first.
        | Request::Tracked(_) => Err(unreadable()),
    }
}

/// No connection of that name, in the command line's words.
pub(crate) fn unknown_connection(connection: &str) -> Refused {
    let name: String = connection.chars().take(MAX_ECHO_CHARS).collect();
    Refused::new(
        code::UNKNOWN_CONNECTION,
        format!("No connection named {name}. `tabletist connections` lists the names."),
    )
}

#[cfg(test)]
mod tests {
    use tabletist_db::Dialect;
    use tabletist_db::agent::{Refusal, check_read};

    use super::*;

    #[test]
    fn a_refusal_names_the_commands_and_not_the_tools() {
        let refused = check_read(Dialect::Sqlite, "DELETE FROM books", &[]).unwrap_err();
        assert_eq!(
            in_its_words(&refused.to_string()),
            "tabletist query only runs reads, and this is a DELETE."
        );
        assert_eq!(
            in_its_words(&Refusal::SystemCatalog.to_string()),
            "The system catalogs are not available on this connection. Use tabletist describe."
        );
        // Anything else is as it was.
        assert_eq!(
            in_its_words("The call was cancelled."),
            "The call was cancelled."
        );
    }
}
