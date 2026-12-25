//! What a command asks, as both programs read it from its arguments: the
//! request, its format and its pins, with a statement or values read from
//! a file or stdin first. `mcp`, `help`, `doctor`, `completions`, `serve`
//! and `service` are each program's own, and are handed back.

use std::io::IsTerminal;
use std::process::ExitCode;

use tabletist_access::wire::{self, Request};

use crate::commands::{Common, Sub};
use crate::front::{self, Format, Invocation, Pins, Source, ValuesFrom};

/// What a command comes to before it is asked.
#[derive(Debug)]
pub enum Built {
    /// A request to ask.
    Ask(Invocation),
    /// It failed before anything was asked: said, with its code.
    Done(ExitCode),
    /// A command the program answers in its own way.
    Own(Sub),
}

/// The format `sub` writes in: the one it was given, else a table to a
/// terminal and JSON to anything else. For what is said before anything is
/// read.
pub fn format_of(sub: &Sub) -> Format {
    let given = match sub {
        Sub::Connections { common }
        | Sub::Capabilities { common, .. }
        | Sub::Schemas { common, .. }
        | Sub::Tables { common, .. }
        | Sub::Describe { common, .. }
        | Sub::Search { common, .. }
        | Sub::Query { common, .. }
        | Sub::Queries { common, .. }
        | Sub::Run { common, .. }
        | Sub::Propose { common, .. }
        | Sub::Proposal { common, .. } => common.format.map(Into::into),
        Sub::Doctor { format, .. } | Sub::Serve { format, .. } => format.map(Into::into),
        Sub::Service { command } => command.given().0.map(Into::into),
        Sub::Mcp { .. } | Sub::Completions { .. } | Sub::Help { .. } => None,
    };
    given.unwrap_or_else(|| Format::default_for(std::io::stdout().is_terminal()))
}

/// The `--endpoint` `sub` was given, where it takes one: never with
/// standalone mode.
pub fn endpoint_of(sub: &Sub) -> Option<&std::path::Path> {
    match sub {
        Sub::Connections { common }
        | Sub::Capabilities { common, .. }
        | Sub::Schemas { common, .. }
        | Sub::Tables { common, .. }
        | Sub::Describe { common, .. }
        | Sub::Search { common, .. }
        | Sub::Query { common, .. }
        | Sub::Queries { common, .. }
        | Sub::Run { common, .. }
        | Sub::Propose { common, .. }
        | Sub::Proposal { common, .. } => common.endpoint.as_deref(),
        Sub::Mcp { endpoint } | Sub::Doctor { endpoint, .. } | Sub::Serve { endpoint, .. } => {
            endpoint.as_deref()
        }
        Sub::Service { command } => command.given().1,
        Sub::Completions { .. } | Sub::Help { .. } => None,
    }
}

/// Reads what `sub` asks: its statement, its values, its proposal and its
/// pins, before anything is asked.
pub fn build(sub: Sub) -> Built {
    let invocation = |request: Request, common: Common| Invocation {
        request,
        format: common.format.map(Into::into),
        endpoint: common.endpoint,
        pins: Pins::default(),
    };
    let format = format_of(&sub);
    let invocation = match sub {
        sub @ (Sub::Mcp { .. }
        | Sub::Help { .. }
        | Sub::Doctor { .. }
        | Sub::Serve { .. }
        | Sub::Service { .. }
        | Sub::Completions { .. }) => return Built::Own(sub),
        Sub::Search {
            connection,
            pattern,
            schema,
            kind,
            limit,
            descriptions,
            common,
        } => invocation(
            Request::Search {
                connection,
                asked: tabletist_access::search::Asked {
                    pattern,
                    schema,
                    kind: kind.map(Into::into),
                    limit: Some(limit),
                    descriptions,
                },
            },
            common,
        ),
        Sub::Connections { common } => invocation(Request::Connections, common),
        Sub::Queries {
            connection,
            query,
            common,
        } => {
            let request = match query {
                None => Request::Queries(wire::QueriesAsked { connection }),
                Some(query) => Request::Inspect(wire::InspectAsked { connection, query }),
            };
            invocation(request, common)
        }
        Sub::Run {
            connection,
            query,
            param,
            params_json,
            params_stdin,
            revision,
            publication,
            limit,
            timeout,
            common,
        } => {
            // Before anything is read or asked.
            let pins = match (Pins {
                revision,
                publication,
            })
            .checked()
            {
                Ok(pins) => pins,
                Err(failed) => return Built::Done(front::failed(format, &failed)),
            };
            // clap lets one of the three through, or none: no values.
            let from = match (params_json, params_stdin) {
                (Some(json), _) => ValuesFrom::Json(json),
                (None, true) => ValuesFrom::Stdin,
                (None, false) => ValuesFrom::Params(param),
            };
            let values = match front::values(from, &mut std::io::stdin().lock()) {
                Ok(values) => values,
                Err(failed) => return Built::Done(front::failed(format, &failed)),
            };
            let request = Request::Run(wire::RunAsked {
                connection,
                query,
                // The one `inspect` names, once the command has asked.
                publication: String::new(),
                values,
                asked: tabletist_access::Asked {
                    rows: limit,
                    timeout_ms: timeout,
                },
            });
            let mut invocation = invocation(request, common);
            invocation.pins = pins;
            invocation
        }
        Sub::Propose {
            connection,
            json_stdin: _,
            sql_stdin,
            reason,
            params,
            common,
        } => {
            let stdin = &mut std::io::stdin().lock();
            let read = match (sql_stdin, reason) {
                (true, Some(reason)) => front::sql_proposal(stdin, reason, params.as_deref()),
                // clap asks for the reason beside --sql-stdin.
                (true, None) | (false, _) => front::proposal(stdin),
            };
            let proposal = match read {
                Ok(proposal) => proposal,
                Err(failed) => return Built::Done(front::failed(format, &failed)),
            };
            invocation(
                Request::Propose(tabletist_access::proposed::ProposeAsked {
                    connection,
                    proposal,
                }),
                common,
            )
        }
        Sub::Proposal { id, common } => invocation(
            Request::Proposal(tabletist_access::proposed::ProposalAsked { id }),
            common,
        ),
        Sub::Capabilities { connection, common } => {
            invocation(Request::Capabilities { connection }, common)
        }
        Sub::Schemas { connection, common } => invocation(Request::Schemas { connection }, common),
        Sub::Tables {
            connection,
            schema,
            common,
        } => invocation(Request::Tables { connection, schema }, common),
        Sub::Describe {
            connection,
            table,
            guidance,
            common,
        } => {
            // clap lets one of the two through.
            let request = match (guidance, table) {
                (false, Some(table)) => Request::Describe { connection, table },
                (true, _) | (false, None) => Request::Guidance(wire::GuidanceAsked { connection }),
            };
            invocation(request, common)
        }
        Sub::Query {
            connection,
            sql,
            file,
            stdin,
            params,
            limit,
            timeout,
            common,
        } => {
            // clap lets exactly one of the three through.
            let source = match (sql, file, stdin) {
                (Some(sql), _, _) => Source::Text(sql),
                (None, Some(file), _) => Source::File(file),
                (None, None, _) => Source::Stdin,
            };
            let read = front::statement(source, &mut std::io::stdin().lock()).and_then(|sql| {
                let params = match params {
                    Some(text) => front::params(&text)?,
                    None => Vec::new(),
                };
                Ok((sql, params))
            });
            let (sql, params) = match read {
                Ok(read) => read,
                Err(failed) => return Built::Done(front::failed(format, &failed)),
            };
            let asked = tabletist_access::Asked {
                rows: limit,
                timeout_ms: timeout,
            };
            invocation(
                Request::Query {
                    connection,
                    sql,
                    params,
                    asked,
                },
                common,
            )
        }
    };
    Built::Ask(invocation)
}
