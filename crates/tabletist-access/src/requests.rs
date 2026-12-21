//! The command line's operations: each [`crate::wire::Request`] run
//! through [`crate::operations`], as the tools run theirs, and answered as
//! a [`crate::wire::Response`].

use crate::gateway::Gateway;
use crate::operations::{self, Described, Listing, kept, kept_values};
use crate::refusal::{Refused, code};
use crate::service::Note;
use crate::stop::Stop;
use crate::wire::{Request, Response};

/// The most characters of a name a refusal repeats.
const MAX_ECHO_CHARS: usize = 80;

/// Runs `request`, and says what the log keeps of it.
pub async fn run<G: Gateway>(
    gateway: &G,
    stop: &Stop,
    request: &Request,
) -> (Result<Response, Refused>, Note) {
    let mut note = Note::default();
    let answer = answer(gateway, stop, request, &mut note)
        .await
        .map_err(|refused| refused.reworded(in_its_words));
    (answer, note)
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
) -> Result<Response, Refused> {
    // The connection a request names, found as a tool finds it, and
    // refused in the command line's words.
    let mut find = |connection: &str| {
        let listed = operations::find(gateway, connection).map_err(|_| {
            let name: String = connection.chars().take(MAX_ECHO_CHARS).collect();
            Refused::new(
                code::UNKNOWN_CONNECTION,
                format!("No connection named {name}. `tabletist connections` lists the names."),
            )
        })?;
        note.connection = Some((listed.id.clone(), listed.name.clone()));
        Ok::<_, Refused>(listed)
    };
    match request {
        Request::Connections => {
            let connections = operations::connections(gateway);
            note.rows = Some(connections.len() as u64);
            Ok(Response::Connections { connections })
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
            let described =
                operations::describe(gateway, stop, &listed, &asked, "describe", |_| true)
                    .await?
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
        }),
    }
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
