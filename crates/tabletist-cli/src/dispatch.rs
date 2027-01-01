//! What a command asks, as both programs read it from its arguments: the
//! request, its format and its pins, with a statement or values read from
//! a file or stdin first. `mcp`, `help`, `doctor`, `completions`, `serve`
//! and `service` are each program's own, and are handed back.

use std::io::IsTerminal;
use std::process::ExitCode;

use tabletist_access::Investigation;
use tabletist_access::tracked::MAX_INVESTIGATION_CHARS;
use tabletist_access::wire::{self, Request};
use tabletist_db::redis::bytes::KeyBytes;

use crate::called::Tracking;
use crate::commands::{
    Common, KeyArgs, KeysArgs, ProposeArgs, QueryArgs, RunArgs, SearchArgs, ServeArgs, Sub,
    TrackingArgs,
};
use crate::front::{self, Failed, Format, Invocation, Pins, Source, ValuesFrom};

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

/// What every command that reads takes, of `sub` where it is one.
fn common_of(sub: &Sub) -> Option<&Common> {
    match sub {
        Sub::Connections { common }
        | Sub::Capabilities { common, .. }
        | Sub::Schemas { common, .. }
        | Sub::Tables { common, .. }
        | Sub::Describe { common, .. }
        | Sub::Search(SearchArgs { common, .. })
        | Sub::Query(QueryArgs { common, .. })
        | Sub::Queries { common, .. }
        | Sub::Run(RunArgs { common, .. })
        | Sub::Propose(ProposeArgs { common, .. })
        | Sub::Proposal { common, .. }
        | Sub::Keys(KeysArgs { common, .. })
        | Sub::Inspect(KeyArgs { common, .. })
        | Sub::Ttl(KeyArgs { common, .. }) => Some(common),
        Sub::Mcp { .. }
        | Sub::Doctor { .. }
        | Sub::Serve { .. }
        | Sub::Service { .. }
        | Sub::Completions { .. }
        | Sub::Help { .. } => None,
    }
}

/// The format `sub` writes in: the one it was given, JSON where it is to
/// be compact, else a table to a terminal and JSON to anything else. For
/// what is said before anything is read.
pub fn format_of(sub: &Sub) -> Format {
    let given = match sub {
        Sub::Doctor { format, .. } | Sub::Serve(ServeArgs { format, .. }) => format.map(Into::into),
        Sub::Service { command } => command.given().0.map(Into::into),
        sub => common_of(sub).and_then(given_format),
    };
    given.unwrap_or_else(|| Format::default_for(std::io::stdout().is_terminal()))
}

/// The format `common` asks for, if any.
fn given_format(common: &Common) -> Option<Format> {
    let format = common.format.map(Into::into);
    format.or(common.compact.then_some(Format::Json))
}

/// The `--endpoint` `sub` was given, where it takes one: never with
/// standalone mode.
pub fn endpoint_of(sub: &Sub) -> Option<&std::path::Path> {
    match sub {
        Sub::Mcp { endpoint }
        | Sub::Doctor { endpoint, .. }
        | Sub::Serve(ServeArgs { endpoint, .. }) => endpoint.as_deref(),
        Sub::Service { command } => command.given().1,
        sub => common_of(sub).and_then(|common| common.endpoint.as_deref()),
    }
}

/// `--investigation` and `--reference`, where `sub` was given either.
pub fn tracking_of(sub: &Sub) -> Option<&TrackingArgs> {
    let given = match sub {
        Sub::Schemas { tracking, .. }
        | Sub::Tables { tracking, .. }
        | Sub::Describe { tracking, .. }
        | Sub::Search(SearchArgs { tracking, .. })
        | Sub::Query(QueryArgs { tracking, .. })
        | Sub::Queries { tracking, .. }
        | Sub::Run(RunArgs { tracking, .. }) => tracking,
        Sub::Connections { .. }
        | Sub::Capabilities { .. }
        | Sub::Propose { .. }
        | Sub::Proposal { .. }
        // What a reference is for, running a call again, no key's can have.
        | Sub::Keys { .. }
        | Sub::Inspect { .. }
        | Sub::Ttl { .. }
        | Sub::Mcp { .. }
        | Sub::Doctor { .. }
        | Sub::Serve { .. }
        | Sub::Service { .. }
        | Sub::Completions { .. }
        | Sub::Help { .. } => return None,
    };
    given.given().then_some(given)
}

/// What the log is to keep the call of `sub` under. What clap lets through
/// and no command does is refused, before anything is read or asked:
/// `--compact` in another format, what is no label (never said back), and
/// a label or a reference for what is no read of the connection.
pub fn checked(sub: &Sub) -> Result<Option<Tracking>, Failed> {
    let refused = |message: String| Err(Failed::new("invalid_arguments", message));
    if let Some(common) = common_of(sub)
        && common.compact
        && given_format(common) != Some(Format::Json)
    {
        return refused(
            "--compact writes JSON: give it with --format json, or without --format.".to_owned(),
        );
    }
    let Some(given) = tracking_of(sub) else {
        return Ok(None);
    };
    match sub {
        Sub::Describe { guidance: true, .. } => {
            return refused(
                "--investigation and --reference are for a table's description, not for \
                 --guidance."
                    .to_owned(),
            );
        }
        Sub::Queries { query: Some(_), .. } => {
            return refused(
                "--investigation and --reference are for the list of queries and for a run, not \
                 for one query's description."
                    .to_owned(),
            );
        }
        _ => {}
    }
    let investigation = match &given.investigation {
        None => None,
        Some(text) => match Investigation::parse(text) {
            Some(label) => Some(label),
            None => {
                return refused(format!(
                    "--investigation takes a label of 1 to {MAX_INVESTIGATION_CHARS} letters, \
                     digits, `.`, `_` and `-`, a letter or a digit first."
                ));
            }
        },
    };
    Ok(Some(Tracking {
        investigation,
        reference: given.reference,
    }))
}

/// Reads what `sub` asks: its statement, its values, its proposal and its
/// pins, before anything is asked.
pub fn build(sub: Sub) -> Built {
    let format = format_of(&sub);
    let tracking = match checked(&sub) {
        Ok(tracking) => tracking,
        Err(failed) => return Built::Done(front::failed(format, &failed)),
    };
    let invocation = |request: Request, common: Common| Invocation {
        request,
        format: given_format(&common),
        compact: common.compact,
        endpoint: common.endpoint,
        pins: Pins::default(),
        tracking: None,
    };
    let mut invocation = match sub {
        sub @ (Sub::Mcp { .. }
        | Sub::Help { .. }
        | Sub::Doctor { .. }
        | Sub::Serve { .. }
        | Sub::Service { .. }
        | Sub::Completions { .. }) => return Built::Own(sub),
        Sub::Search(SearchArgs {
            connection,
            pattern,
            schema,
            kind,
            limit,
            descriptions,
            tracking: _,
            common,
        }) => invocation(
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
            tracking: _,
            common,
        } => {
            let request = match query {
                None => Request::Queries(wire::QueriesAsked { connection }),
                Some(query) => Request::Inspect(wire::InspectAsked { connection, query }),
            };
            invocation(request, common)
        }
        Sub::Run(RunArgs {
            connection,
            query,
            param,
            params_json,
            params_stdin,
            revision,
            publication,
            limit,
            timeout,
            tracking: _,
            common,
        }) => {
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
        Sub::Propose(ProposeArgs {
            connection,
            json_stdin: _,
            sql_stdin,
            reason,
            params,
            common,
        }) => {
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
        Sub::Keys(KeysArgs {
            connection,
            pattern,
            continuation,
            limit,
            timeout,
            common,
        }) => invocation(
            Request::Keys(wire::KeysAsked {
                connection,
                pattern: pattern.map(KeyBytes::Text),
                continuation,
                limit,
                timeout_ms: timeout,
            }),
            common,
        ),
        Sub::Inspect(KeyArgs {
            connection,
            key,
            base64,
            timeout,
            common,
        }) => match front::key(key, base64) {
            Ok(key) => invocation(
                Request::InspectKey(wire::InspectKeyAsked {
                    connection,
                    key,
                    timeout_ms: timeout,
                }),
                common,
            ),
            Err(failed) => return Built::Done(front::failed(format, &failed)),
        },
        Sub::Ttl(KeyArgs {
            connection,
            key,
            base64,
            timeout,
            common,
        }) => match front::key(key, base64) {
            Ok(key) => invocation(
                Request::KeyTtl(wire::KeyTtlAsked {
                    connection,
                    key,
                    timeout_ms: timeout,
                }),
                common,
            ),
            Err(failed) => return Built::Done(front::failed(format, &failed)),
        },
        Sub::Capabilities { connection, common } => {
            invocation(Request::Capabilities { connection }, common)
        }
        Sub::Schemas {
            connection,
            common,
            tracking: _,
        } => invocation(Request::Schemas { connection }, common),
        Sub::Tables {
            connection,
            schema,
            tracking: _,
            common,
        } => invocation(Request::Tables { connection, schema }, common),
        Sub::Describe {
            connection,
            table,
            guidance,
            tracking: _,
            common,
        } => {
            // clap lets one of the two through.
            let request = match (guidance, table) {
                (false, Some(table)) => Request::Describe { connection, table },
                (true, _) | (false, None) => Request::Guidance(wire::GuidanceAsked { connection }),
            };
            invocation(request, common)
        }
        Sub::Query(QueryArgs {
            connection,
            sql,
            file,
            stdin,
            params,
            limit,
            timeout,
            tracking: _,
            common,
        }) => {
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
    invocation.tracking = tracking;
    Built::Ask(invocation)
}
