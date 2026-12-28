//! The command line's front end, the same for the desktop's commands and
//! the standalone ones: how a command's values and statement are read, how
//! a run is pinned, how its answer and its failure are written, and what
//! it exits with ([`exit`]). What it asks goes through an [`Asker`]: the
//! running app's endpoint (the desktop crate's `cli`), or a service in this
//! process (standalone).
//!
//! stdout has the answer and nothing else; why a command failed goes to
//! stderr.

use std::io::{IsTerminal, Write};
use std::path::PathBuf;
use std::process::ExitCode;

/// The program's name, set once as it starts: what its notes and errors on
/// stderr begin with. `tabletist` until a program says otherwise.
static PROGRAM: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();

/// The name the running program's notes and errors begin with.
pub fn program() -> &'static str {
    PROGRAM.get().copied().unwrap_or("tabletist")
}

/// Names the running program, once, before anything is said.
pub fn set_program(name: &'static str) {
    let _ = PROGRAM.set(name);
}

use tabletist_access::wire::{self, Request, Response};

use crate::called::{Called, Tracking};
use crate::output;

/// How an answer is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// Aligned columns for a person.
    Table,
    /// One JSON document.
    Json,
    /// JSON Lines: one value per line.
    Jsonl,
    /// RFC 4180 CSV.
    Csv,
}

impl Format {
    /// What a command writes when it is not told: a table to a terminal,
    /// JSON to anything else.
    pub fn default_for(terminal: bool) -> Self {
        match terminal {
            true => Self::Table,
            false => Self::Json,
        }
    }
}

/// The exit codes. None of them ever changes.
pub mod exit {
    pub const OK: u8 = 0;
    /// The app's answer could not be read, or the connection to it broke.
    pub const INTERNAL: u8 = 1;
    /// What was asked is not a command (clap's own code for it), or a
    /// value it takes is wrong.
    pub const USAGE: u8 = 2;
    /// Tabletist is not running, programmatic access is off in it, or it could not be
    /// reached.
    pub const UNAVAILABLE: u8 = 3;
    /// No connection, schema or table of that name that the caller may
    /// use: one it may not use is not told apart.
    pub const UNKNOWN: u8 = 4;
    /// Refused: the statement is not one an agent may run, or it reads
    /// what is hidden or masked.
    pub const REFUSED: u8 = 5;
    /// The database refused the statement.
    pub const QUERY_FAILED: u8 = 6;
    pub const TIMEOUT: u8 = 7;
    /// Cancelled, or stopped by the person in Tabletist.
    pub const CANCELLED: u8 = 8;
    /// The connection could not be opened, or another call held it.
    pub const CONNECTION: u8 = 9;
    /// Ctrl+C.
    pub const INTERRUPTED: u8 = 130;

    /// Each code and what it means, for `tabletist help --json` and the
    /// help's own words.
    pub const ALL: [(u8, &str); 11] = [
        (OK, "success"),
        (INTERNAL, "internal"),
        (USAGE, "invalid arguments"),
        (UNAVAILABLE, "Tabletist unavailable"),
        (UNKNOWN, "unknown connection"),
        (REFUSED, "refused"),
        (QUERY_FAILED, "query failed"),
        (TIMEOUT, "timeout"),
        (CANCELLED, "cancelled"),
        (CONNECTION, "connection unavailable"),
        (INTERRUPTED, "interrupted"),
    ];
}

/// The exit code of a refusal's or a failure's code.
pub fn exit_code(code: &str) -> u8 {
    match code {
        "transport" | "internal" | "startup_incomplete" => exit::INTERNAL,
        "invalid_arguments" | "invalid_params" | "invalid_statement" | "too_large"
        | "not_supported" | "not_in_standalone" => exit::USAGE,
        "not_running"
        | "not_proven"
        | "endpoint_busy"
        | "no_answer"
        | "app_too_old"
        | "app_too_new"
        | "unknown_profile"
        | "profile_untrusted"
        | "profile_invalid"
        | "profile_not_allowed"
        | "administrator_forbids"
        | "already_running"
        | "desktop_serving"
        | "incompatible"
        | "inaccessible"
        | "unavailable"
        | "service_stopping"
        | "startup_unavailable"
        | "audit_unavailable" => exit::UNAVAILABLE,
        "unknown_connection"
        | "unknown_schema"
        | "unknown_table"
        | "unknown_query"
        | "unknown_proposal"
        | "unknown_row"
        | "unknown_continuation" => exit::UNKNOWN,
        "query_changed" | "operations_only" | "key_not_allowed" | "keys_only" => exit::REFUSED,
        "query_failed" | "denied_by_server" | "reply_too_large" => exit::QUERY_FAILED,
        "timeout" | "start_timeout" | "stop_timeout" => exit::TIMEOUT,
        "interrupted" => exit::INTERRUPTED,
        "cancelled" | "server_stopped" => exit::CANCELLED,
        "connection_unavailable" | "busy" | "operations_paused" | "key_changed" => exit::CONNECTION,
        // The check's own codes (`not_read_only`, `table_hidden`,
        // `masked_column_used`, …), and any it comes to have.
        _ => exit::REFUSED,
    }
}

/// A command, as the arguments gave it.
#[derive(Debug, Clone, PartialEq)]
pub struct Invocation {
    pub request: Request,
    /// None: [`Format::default_for`] where stdout is.
    pub format: Option<Format>,
    /// The folder of the app's endpoint, for tests: the app's own
    /// (`AppDirs::agents_dir`) without it.
    pub endpoint: Option<PathBuf>,
    /// For a run: the revision and the publication the caller was shown.
    pub pins: Pins,
    /// Whether the JSON is the compact one.
    pub compact: bool,
    /// What the log is to keep the call under, and to say of it.
    pub tracking: Option<Tracking>,
}

/// What `tabletist run` pins: the run is refused `query_changed` where
/// the publication in force is not the one given.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Pins {
    pub revision: Option<u64>,
    pub publication: Option<String>,
}

impl Pins {
    /// The pins as given, where they pin anything they say: a revision
    /// only beside its publication token. A revision's number is counted
    /// in the approvals file, which a lost or restored record counts again
    /// from an older number, so the same number can come to name another
    /// publication, with other SQL; the token never names two. No pin at
    /// all runs what is in force, as `tabletist queries` shows it.
    pub fn checked(self) -> Result<Self, Failed> {
        match (&self.revision, &self.publication) {
            (Some(_), None) => Err(Failed::new(
                "invalid_arguments",
                format!(
                    "--revision needs --publication: a revision number alone may name another \
                     publication after the approvals are lost or restored. Pin the publication \
                     token `{} queries` gives, with or without its revision.",
                    program()
                ),
            )),
            _ => Ok(self),
        }
    }
}

/// Where a run's values come from: one of them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValuesFrom {
    /// `--param NAME=VALUE`, each.
    Params(Vec<String>),
    /// `--params-json`.
    Json(String),
    /// `--params-stdin`.
    Stdin,
}

/// The values of a run, read before anything is asked. Never a value in a
/// refusal: a parameter's name at most, and only where it is one a query
/// could have.
pub fn values(from: ValuesFrom, stdin: &mut dyn std::io::Read) -> Result<wire::Values, Failed> {
    use std::io::Read;
    use tabletist_access::contract::{MAX_PARAMETERS, MAX_VALUES_BYTES, valid_name};
    let invalid = |message: &str| Failed::new("invalid_params", message);
    let unread = |why: wire::ValuesUnread| invalid(why.message());
    match from {
        ValuesFrom::Params(given) => {
            if given.len() > MAX_PARAMETERS {
                return Err(unread(wire::ValuesUnread::TooMany));
            }
            if given.iter().map(String::len).sum::<usize>() > MAX_VALUES_BYTES {
                return Err(unread(wire::ValuesUnread::TooLarge));
            }
            let mut values = std::collections::BTreeMap::new();
            for one in given {
                let Some((name, value)) = one.split_once('=') else {
                    return Err(invalid("--param takes NAME=VALUE."));
                };
                if !valid_name(name) {
                    return Err(invalid(&format!(
                        "--param takes NAME=VALUE, and NAME is a parameter's name, as `{} \
                         queries` lists it.",
                        program()
                    )));
                }
                let given = wire::Given::Text(value.to_owned());
                if values.insert(name.to_owned(), given).is_some() {
                    return Err(invalid(&format!("--param gives {name} twice.")));
                }
            }
            Ok(wire::Values(values))
        }
        ValuesFrom::Json(text) => wire::read_values(text.as_bytes()).map_err(unread),
        ValuesFrom::Stdin => {
            let mut bytes = Vec::new();
            stdin
                .take(MAX_VALUES_BYTES as u64 + 1)
                .read_to_end(&mut bytes)
                .map_err(|_| invalid("The values could not be read from stdin."))?;
            wire::read_values(&bytes).map_err(unread)
        }
    }
}

/// Why the publication in force is not the one `pins` names, if it is
/// not: the current revision is said, never anything of what changed.
fn unpinned(pins: &Pins, now: &tabletist_access::published::QueryInfo) -> Option<Failed> {
    let revision = pins
        .revision
        .is_some_and(|revision| revision != now.revision);
    let publication = pins
        .publication
        .as_ref()
        .is_some_and(|publication| *publication != now.publication);
    (revision || publication).then(|| {
        Failed::new(
            "query_changed",
            format!(
                "{} is published as revision {} ({}) now, not the one you gave. Inspect it \
                 again with `{} queries`, then run it.",
                output::plain(&now.name),
                now.revision,
                output::plain(&now.publication),
                program(),
            ),
        )
    })
}

/// Why a command has no answer to write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failed {
    /// Stable: see [`exit_code`].
    pub code: String,
    pub message: String,
    /// More of it, by name: one key beside `error`, in JSON alone.
    pub beside: Option<(&'static str, serde_json::Value)>,
}

impl Failed {
    pub fn with(self, name: &'static str, more: serde_json::Value) -> Self {
        Self {
            beside: Some((name, more)),
            ..self
        }
    }

    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_owned(),
            message: message.into(),
            beside: None,
        }
    }
}

/// The key an argument names: as it is typed, or in base64. What was
/// typed is never said back.
pub fn key(given: String, base64: bool) -> Result<tabletist_db::redis::bytes::KeyBytes, Failed> {
    use tabletist_db::redis::bytes::KeyBytes;
    match base64 {
        false => Ok(KeyBytes::Text(given)),
        true => KeyBytes::from_base64(&given).ok_or_else(|| {
            Failed::new(
                "invalid_arguments",
                "With --base64 the key is written in standard base64, with its padding.",
            )
        }),
    }
}

/// What `tabletist propose --json-stdin` reads: one proposal of at most
/// [`tabletist_access::proposed::MAX_PROPOSAL_BYTES`], read and checked
/// as the app reads and checks it, before anything is sent. What it holds
/// is never said back.
pub fn proposal(
    stdin: &mut dyn std::io::Read,
) -> Result<tabletist_access::proposed::Proposed, Failed> {
    use std::io::Read;
    use tabletist_access::proposed::{MAX_PROPOSAL_BYTES, read_proposed};
    let mut bytes = Vec::new();
    stdin
        .take(MAX_PROPOSAL_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Failed::new("invalid_arguments", "Standard input could not be read."))?;
    let refused = |refused: tabletist_access::Refused| Failed::new(refused.code, refused.message);
    let proposed = read_proposed(&bytes).map_err(refused)?;
    proposed.check().map_err(refused)?;
    Ok(proposed)
}

/// What `tabletist propose --sql-stdin` reads: one statement from `stdin`,
/// its values from `params` (one JSON list) and why from `reason`, checked
/// as the app checks them before anything is sent. What it holds is never
/// said back.
pub fn sql_proposal(
    stdin: &mut dyn std::io::Read,
    reason: String,
    params: Option<&str>,
) -> Result<tabletist_access::proposed::Proposed, Failed> {
    use std::io::Read;
    use tabletist_db::proposal::sql::MAX_SQL_BYTES;
    let mut bytes = Vec::new();
    stdin
        .take(MAX_SQL_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Failed::new("invalid_arguments", "Standard input could not be read."))?;
    if bytes.len() > MAX_SQL_BYTES {
        return Err(Failed::new(
            "too_large",
            "A proposal's statement is at most 20 kB.",
        ));
    }
    let sql = String::from_utf8(bytes)
        .map_err(|_| Failed::new("invalid_arguments", "The statement is not UTF-8 text."))?;
    let params = match params {
        None => None,
        // An object in the list is refused by the check, whatever its keys.
        Some(text) => {
            Some(serde_json::from_str::<Vec<serde_json::Value>>(text).map_err(|_| {
                Failed::new(
                    "invalid_arguments",
                    "--params is one JSON list of the statement's values: integers, strings or null.",
                )
            })?)
        }
    };
    let proposed = tabletist_access::proposed::Proposed {
        reason,
        changes: None,
        sql: Some(sql),
        params,
    };
    let refused = |refused: tabletist_access::Refused| Failed::new(refused.code, refused.message);
    proposed.check().map_err(refused)?;
    Ok(proposed)
}

/// Where `tabletist query` takes its statement from: one of them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    Text(String),
    File(PathBuf),
    Stdin,
}

/// The statement `source` holds, read from `stdin` where it says so. More
/// than a statement may be is not read on: the app would refuse it.
pub fn statement(source: Source, stdin: &mut dyn std::io::Read) -> Result<String, Failed> {
    use std::io::Read;
    let max = tabletist_db::agent::MAX_SQL_BYTES;
    let too_large = || {
        Failed::new(
            "too_large",
            format!("The statement is larger than {} kB.", max / 1_000),
        )
    };
    let read = |from: &mut dyn std::io::Read, what: &str| {
        let mut bytes = Vec::new();
        from.take(max as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| {
                Failed::new(
                    "invalid_arguments",
                    format!("could not read {what}: {error}"),
                )
            })?;
        if bytes.len() > max {
            return Err(too_large());
        }
        String::from_utf8(bytes)
            .map_err(|_| Failed::new("invalid_arguments", format!("{what} is not UTF-8 text.")))
    };
    let text = match source {
        Source::Text(text) if text.len() > max => return Err(too_large()),
        Source::Text(text) => text,
        Source::File(path) => {
            let shown = path.display().to_string();
            let mut file = std::fs::File::open(&path).map_err(|error| {
                Failed::new(
                    "invalid_arguments",
                    format!("could not open {shown}: {error}"),
                )
            })?;
            read(&mut file, &shown)?
        }
        Source::Stdin => read(stdin, "stdin")?,
    };
    if text.trim().is_empty() {
        return Err(Failed::new("invalid_arguments", "The statement is empty."));
    }
    Ok(text)
}

/// The values `--params` gives: a JSON array of strings, numbers, true,
/// false and null, in the order of the statement's parameters.
pub fn params(text: &str) -> Result<Vec<serde_json::Value>, Failed> {
    match serde_json::from_str(text) {
        Ok(serde_json::Value::Array(values)) => Ok(values),
        Ok(_) | Err(_) => Err(Failed::new(
            "invalid_params",
            "--params is a JSON array, as in '[42, \"Dune\", null]'.",
        )),
    }
}

/// What became of the request.
#[derive(Debug)]
pub enum Outcome {
    Answered(Box<Response>),
    /// The app was not reached, or did not prove it holds the key.
    Failed(Failed),
    /// The app proved its key, then the call came to nothing: a version
    /// that does not fit, a refusal, or a connection lost.
    Broke(Failed),
    /// Ctrl+C: the connection to the app was let go, which stops the call.
    Interrupted,
}

/// `why`, of a request whose answer did not reach its caller. One that
/// `proposes` may be held by then, under an id its caller was never told:
/// sent again it would be another.
pub fn unanswered(proposes: bool, why: &str) -> String {
    match proposes {
        true => format!(
            "{}. The proposal may already be waiting in Tabletist. Do not send it again. Ask \
             a person to check in Tabletist.",
            why.trim_end_matches('.')
        ),
        false => why.to_owned(),
    }
}

/// How a command's request is asked: of the running app through its
/// endpoint, or, standalone, of a service in this process.
pub trait Asker {
    /// Asks `request`, and says what became of it.
    fn ask(&self, request: &Request) -> impl Future<Output = Outcome>;

    /// Ctrl+C was pressed while a request was asked, and [`Self::ask`]'s
    /// future was let go. The app ends a call whose connection went away,
    /// so the desktop's asker has nothing to do; the standalone one stops
    /// the call in this process and waits, bounded, for it to be recorded.
    fn interrupted(&self) -> impl Future<Output = ()> {
        async {}
    }

    /// What the person is told after `response`, on standard error, where
    /// there is more to it than the answer has.
    fn note(&self, _response: &Response) -> impl Future<Output = Option<String>> {
        async { None }
    }

    /// Whether the answers come from a provisioned profile, not the app:
    /// an empty answer then says what the administrator can do, not what
    /// to do in the app.
    fn standalone(&self) -> bool {
        false
    }
}

/// Runs a command to its end through `asker`, and says how it ended.
pub fn main(invocation: Invocation, asker: impl Asker) -> ExitCode {
    let format = invocation
        .format
        .unwrap_or_else(|| Format::default_for(std::io::stdout().is_terminal()));
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            let failed = Failed::new("internal", format!("could not start: {error}"));
            return ExitCode::from(report(format, &failed));
        }
    };
    let proposes = matches!(invocation.request, Request::Propose(_));
    let code = runtime.block_on(async {
        let outcome = tokio::select! {
            outcome = asked(&asker, &invocation) => outcome,
            // Whatever the request had got to is let go: the app reads the
            // end of the connection as the end of the call, and has the
            // database stop the statement.
            _ = tokio::signal::ctrl_c() => Outcome::Interrupted,
        };
        match outcome {
            Outcome::Answered(response) => match told(*response) {
                (Response::Refused { code, message }, told) => {
                    let call = say(invocation.tracking.as_ref(), told.as_ref());
                    report_call(format, &Failed::new(&code, message), call)
                }
                // Written on a thread of its own, while Ctrl+C is still
                // heard: a reader that stops reading holds the write, and
                // the command must still end when it is asked to.
                (response, told) => {
                    let style = output::Style {
                        color: format == Format::Table && colors(),
                        standalone: asker.standalone(),
                        compact: invocation.compact,
                    };
                    let tracking = invocation.tracking.clone();
                    let note = asker.note(&response).await;
                    let writing = tokio::task::spawn_blocking(move || {
                        let call = say(tracking.as_ref(), told.as_ref());
                        let code = written(proposes, &response, call, format, style);
                        // An answer that was not written ends with its error.
                        if let Some(note) = note.filter(|_| code == exit::OK) {
                            let _ = writeln!(std::io::stderr(), "{note}");
                        }
                        code
                    });
                    tokio::select! {
                        code = writing => code.unwrap_or(exit::INTERNAL),
                        _ = tokio::signal::ctrl_c() => {
                            let failed = Failed::new(
                                "cancelled",
                                unanswered(proposes, "Interrupted while the answer was written."),
                            );
                            report(format, &failed);
                            exit::INTERRUPTED
                        }
                    }
                }
            },
            Outcome::Failed(failed) | Outcome::Broke(failed) => report(format, &failed),
            Outcome::Interrupted => {
                asker.interrupted().await;
                let why = match proposes {
                    // Whether it was stopped in time is not known.
                    true => "Interrupted before the answer came.",
                    false => "Cancelled. Tabletist stopped the call.",
                };
                let failed = Failed::new("cancelled", unanswered(proposes, why));
                report(format, &failed);
                exit::INTERRUPTED
            }
        }
    });
    // A write that Ctrl+C left blocked is not waited for.
    runtime.shutdown_background();
    ExitCode::from(code)
}

/// An answer, and what the log has of its call where the app said it.
fn told(response: Response) -> (Response, Option<wire::CallTold>) {
    match response {
        Response::Tracked { call, response } => (*response, Some(call)),
        response => (response, None),
    }
}

/// What the command says of its call: where it asked for something, and
/// the app told of it.
fn say<'a>(tracking: Option<&'a Tracking>, told: Option<&'a wire::CallTold>) -> Option<Called<'a>> {
    tracking?.say(told?)
}

/// Writes `response`, to a request that `proposes` or not, to stdout, its
/// notes to stderr. A reader that went away (`| head`) is no failure: what
/// it read was the answer.
fn written(
    proposes: bool,
    response: &Response,
    call: Option<Called<'_>>,
    format: Format,
    style: output::Style,
) -> u8 {
    let stdout = std::io::stdout();
    let mut out = std::io::BufWriter::new(stdout.lock());
    let mut notes = std::io::stderr();
    let done = output::write_called(response, call, format, style, &mut out, &mut notes)
        .and_then(|()| out.flush());
    match done {
        Ok(()) => exit::OK,
        Err(error) if error.kind() == std::io::ErrorKind::BrokenPipe => exit::OK,
        Err(error) => {
            let why = format!("could not write the answer: {error}");
            let why = unanswered(proposes, &why);
            report(format, &Failed::new("internal", why))
        }
    }
}

/// Whether a table may be coloured: stdout is a terminal that has
/// colours, and `NO_COLOR` is not set (<https://no-color.org>).
fn colors() -> bool {
    let no_color = std::env::var_os("NO_COLOR").is_some_and(|value| !value.is_empty());
    let dumb = std::env::var_os("TERM").is_some_and(|term| term == "dumb");
    std::io::stdout().is_terminal() && !no_color && !dumb
}

/// Says why a command failed before it asked the app, and how it ends.
pub fn failed(format: Format, failed: &Failed) -> ExitCode {
    ExitCode::from(report(format, failed))
}

/// Says why a command failed, on stderr: JSON where the answer would have
/// been JSON. Its exit code.
fn report(format: Format, failed: &Failed) -> u8 {
    report_call(format, failed, None)
}

/// [`report`], for a call the app refused and told of.
fn report_call(format: Format, failed: &Failed, call: Option<Called<'_>>) -> u8 {
    // Nothing comes of a stderr that is closed.
    let _ = writeln!(std::io::stderr(), "{}", said(format, failed, call));
    exit_code(&failed.code)
}

/// `message` with the commands it names, which the service names as
/// `tabletist`'s, named as the running program's.
fn as_this_program(message: &str) -> std::borrow::Cow<'_, str> {
    match program() {
        "tabletist" => message.into(),
        other => message.replace("`tabletist ", &format!("`{other} ")).into(),
    }
}

/// What says why a command failed, and of its call: in JSON one line, with
/// a `call` beside the `error`, so that stderr is one JSON value as ever;
/// else a line for each.
fn said(format: Format, failed: &Failed, call: Option<Called<'_>>) -> String {
    let message = as_this_program(&failed.message);
    match format {
        Format::Json | Format::Jsonl => {
            let mut json = serde_json::json!({
                "error": { "code": failed.code, "message": message }
            });
            if let Some((name, more)) = &failed.beside {
                json[*name] = more.clone();
            }
            if let Some(call) = call {
                json["call"] = call.json();
            }
            json.to_string()
        }
        // A database's error can quote a row's value: written as text,
        // never as what a terminal would act on.
        Format::Table | Format::Csv => {
            let error = format!(
                "{}: {} ({})",
                program(),
                output::plain(&message),
                failed.code
            );
            match call {
                Some(call) => format!("{error}\n{}: {}", program(), call.said()),
                None => error,
            }
        }
    }
}

/// Asks what `invocation` asks. A run is pinned first: `inspect` names
/// the publication in force, which is checked against the caller's pins
/// and is the only one the run may run. The service refuses the run where
/// another is in force by then. What the log is to keep the call under
/// goes with the run alone, or with the one request of any other command.
pub async fn asked(asker: &impl Asker, invocation: &Invocation) -> Outcome {
    let tracking = invocation.tracking.as_ref();
    let Request::Run(run) = &invocation.request else {
        return ask_tracked(asker, &invocation.request, tracking).await;
    };
    let inspect = Request::Inspect(wire::InspectAsked {
        connection: run.connection.clone(),
        query: run.query.clone(),
    });
    let now = match asker.ask(&inspect).await {
        Outcome::Answered(response) => match *response {
            Response::Inspected { query } => query,
            refused @ Response::Refused { .. } => return Outcome::Answered(Box::new(refused)),
            _ => {
                return Outcome::Broke(Failed::new(
                    "transport",
                    "Tabletist's answer was not the query's. Run the tabletist that came with \
                     the app.",
                ));
            }
        },
        other => return other,
    };
    if let Some(failed) = unpinned(&invocation.pins, &now) {
        return Outcome::Failed(failed);
    }
    let mut run = run.clone();
    run.publication = now.publication;
    ask_tracked(asker, &Request::Run(run), tracking).await
}

/// Asks `request`, with what the log is to keep it under where the caller
/// said so. An answer that says nothing of the call is then no answer:
/// what the caller asked for is never left out without a word.
async fn ask_tracked(
    asker: &impl Asker,
    request: &Request,
    tracking: Option<&Tracking>,
) -> Outcome {
    let Some(tracking) = tracking else {
        return asker.ask(request).await;
    };
    match asker.ask(&tracking.of(request.clone())).await {
        Outcome::Answered(response)
            if !matches!(
                *response,
                Response::Tracked { .. } | Response::Refused { .. }
            ) =>
        {
            Outcome::Broke(Failed::new(
                "transport",
                "Tabletist's answer said nothing of the call. Run the tabletist that came with \
                 the app.",
            ))
        }
        outcome => outcome,
    }
}

/// `request` as the line it is sent on: its JSON, in which serde escapes
/// every line end, and `\n`. The app reads at most
/// [`tabletist_access::MAX_MESSAGE_BYTES`] before the line's end: a
/// longer request is `too_large`, never sent.
pub fn line(request: &Request) -> Result<Vec<u8>, Failed> {
    let mut line = serde_json::to_vec(request)
        .map_err(|_| Failed::new("internal", "The request could not be written."))?;
    if line.len() > tabletist_access::MAX_MESSAGE_BYTES {
        return Err(Failed::new(
            "too_large",
            "The request is larger than Tabletist reads, 1 MB as sent: propose fewer or \
             smaller changes.",
        ));
    }
    line.push(b'\n');
    Ok(line)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A request is sent whole up to the most the app reads before the
    /// line's end, and one byte more is `too_large`, not a broken
    /// connection.
    #[test]
    fn a_request_longer_than_the_app_reads_is_too_large_and_never_sent() {
        use tabletist_access::proposed::{ProposeAsked, Proposed};
        let request = |statement: usize| {
            Request::Propose(ProposeAsked {
                connection: "Shop".into(),
                proposal: Proposed {
                    reason: "x".into(),
                    changes: None,
                    sql: Some("x".repeat(statement)),
                    params: None,
                },
            })
        };
        let around = serde_json::to_vec(&request(0)).unwrap().len();
        let most = tabletist_access::MAX_MESSAGE_BYTES - around;
        let sent = line(&request(most)).unwrap();
        assert_eq!(sent.len(), tabletist_access::MAX_MESSAGE_BYTES + 1);
        assert_eq!(sent.last(), Some(&b'\n'));
        let over = line(&request(most + 1)).unwrap_err();
        assert_eq!(over.code, "too_large");
        assert_eq!(exit_code(&over.code), exit::USAGE);
    }

    fn tracking() -> Tracking {
        Tracking {
            investigation: tabletist_access::Investigation::parse(&"x".repeat(64)),
            reference: true,
        }
    }

    /// What a tracked request adds counts towards the most the app reads:
    /// said here, and never sent to be cut.
    #[test]
    fn a_tracked_request_is_measured_with_its_envelope() {
        let request = |statement: usize| {
            tracking().of(Request::Query {
                connection: "Shop".into(),
                sql: "x".repeat(statement),
                params: Vec::new(),
                asked: tabletist_access::Asked::default(),
            })
        };
        let around = serde_json::to_vec(&request(0)).unwrap().len();
        let most = tabletist_access::MAX_MESSAGE_BYTES - around;
        let sent = line(&request(most)).unwrap();
        assert_eq!(sent.len(), tabletist_access::MAX_MESSAGE_BYTES + 1);
        assert!(wire::read_request(&sent[..sent.len() - 1]).is_ok());
        assert_eq!(line(&request(most + 1)).unwrap_err().code, "too_large");
    }

    /// Answers a run's two requests, and remembers what it was asked.
    #[derive(Default)]
    struct Remembering {
        requests: std::sync::Mutex<Vec<Request>>,
        /// Answers as an app that says nothing of the call.
        forgets: bool,
    }

    impl Asker for Remembering {
        async fn ask(&self, request: &Request) -> Outcome {
            self.requests.lock().unwrap().push(request.clone());
            let status = Response::Status {
                version: "1".into(),
                connections: 0,
                proposals: None,
                redis: None,
            };
            Outcome::Answered(Box::new(match request {
                Request::Inspect(_) => Response::Inspected {
                    query: tabletist_access::published::QueryInfo {
                        name: "monthly_revenue".into(),
                        title: String::new(),
                        description: String::new(),
                        revision: 1,
                        publication: "pub_1".into(),
                        parameters: Vec::new(),
                        columns: Vec::new(),
                        rows: None,
                        timeout_ms: None,
                    },
                },
                Request::Tracked(_) if !self.forgets => Response::Tracked {
                    call: wire::CallTold {
                        reference: None,
                        investigation: None,
                        recorded: false,
                        replayable: false,
                    },
                    response: Box::new(status),
                },
                _ => status,
            }))
        }
    }

    fn invocation(request: Request, tracking: Option<Tracking>) -> Invocation {
        Invocation {
            request,
            format: Some(Format::Json),
            endpoint: None,
            pins: Pins::default(),
            compact: false,
            tracking,
        }
    }

    #[tokio::test]
    async fn only_the_run_is_tracked_not_its_inspect() {
        let run = Request::Run(wire::RunAsked {
            connection: "Shop".into(),
            query: "monthly_revenue".into(),
            publication: String::new(),
            values: wire::Values::default(),
            asked: tabletist_access::Asked::default(),
        });
        for tracked in [false, true] {
            let asker = Remembering::default();
            let invocation = invocation(run.clone(), tracked.then(tracking));
            let outcome = asked(&asker, &invocation).await;
            assert!(matches!(outcome, Outcome::Answered(_)), "{outcome:?}");
            let sent = asker.requests.into_inner().unwrap();
            assert_eq!(sent.len(), 2);
            assert!(matches!(sent[0], Request::Inspect(_)));
            match (&sent[1], tracked) {
                (Request::Run(run), false) => assert_eq!(run.publication, "pub_1"),
                (Request::Tracked(asked), true) => {
                    assert!(matches!(&*asked.request, Request::Run(run)
                        if run.publication == "pub_1"));
                    assert!(asked.reference);
                }
                (other, _) => panic!("{other:?}"),
            }
        }
    }

    /// An answer that says nothing of a tracked call is no answer.
    #[tokio::test]
    async fn an_answer_that_forgot_the_call_is_refused() {
        let asker = Remembering {
            forgets: true,
            ..Remembering::default()
        };
        let read = Request::Schemas {
            connection: "Shop".into(),
        };
        let outcome = asked(&asker, &invocation(read.clone(), Some(tracking()))).await;
        assert!(
            matches!(&outcome, Outcome::Broke(failed) if failed.code == "transport"),
            "{outcome:?}"
        );
        let outcome = asked(&asker, &invocation(read, None)).await;
        assert!(matches!(outcome, Outcome::Answered(_)), "{outcome:?}");
    }

    /// A refusal keeps its `error` and its code, with the call beside it.
    #[test]
    fn a_refusal_keeps_its_error_and_names_its_call() {
        let failed = Failed::new("query_failed", "no such table: x");
        let tracking = tracking();
        let told = wire::CallTold {
            reference: Some(tabletist_access::Reference::new()),
            investigation: tracking.investigation.clone(),
            recorded: true,
            replayable: true,
        };
        let reference = told.reference.clone().unwrap();
        for format in [Format::Json, Format::Jsonl] {
            let plain: serde_json::Value =
                serde_json::from_str(&said(format, &failed, None)).unwrap();
            let mut with: serde_json::Value =
                serde_json::from_str(&said(format, &failed, tracking.say(&told))).unwrap();
            let call = with.as_object_mut().unwrap().remove("call").unwrap();
            assert_eq!(call["reference"], reference.as_str());
            assert_eq!(with, plain);
        }
        let plain = said(Format::Table, &failed, None);
        assert_eq!(
            said(Format::Table, &failed, tracking.say(&told)),
            format!("{plain}\n{}: reference {}", program(), reference.as_str())
        );
    }

    fn param_values(given: &[&str]) -> Result<wire::Values, Failed> {
        let given = given.iter().map(|one| (*one).to_owned()).collect();
        values(ValuesFrom::Params(given), &mut std::io::empty())
    }

    #[test]
    fn a_param_is_its_name_and_its_text_and_says_no_value_back() {
        let read = param_values(&["month=2026-12-01", "note=a=b", "empty="]).unwrap();
        let text = |name: &str| match &read.0[name] {
            wire::Given::Text(text) => text.clone(),
            wire::Given::Json(_) => panic!("{name}"),
        };
        assert_eq!(text("month"), "2026-12-01");
        // Split at the first `=`: the rest is the value's.
        assert_eq!(text("note"), "a=b");
        assert_eq!(text("empty"), "");
        let secret = "s3cret-customer-42";
        for (given, code) in [
            (vec![secret.to_owned()], "invalid_params"),
            (vec![format!("={secret}")], "invalid_params"),
            (vec![format!("Bad Name={secret}")], "invalid_params"),
            (
                vec![format!("month={secret}"), format!("month={secret}")],
                "invalid_params",
            ),
        ] {
            let given: Vec<&str> = given.iter().map(String::as_str).collect();
            let failed = param_values(&given).unwrap_err();
            assert_eq!(failed.code, code);
            assert!(!failed.message.contains(secret), "{}", failed.message);
        }
        assert_eq!(
            param_values(&["month=1", "month=2"]).unwrap_err().message,
            "--param gives month twice."
        );
        let many: Vec<String> = (0..=tabletist_access::contract::MAX_PARAMETERS)
            .map(|n| format!("p{n}=1"))
            .collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        assert_eq!(param_values(&many).unwrap_err().code, "invalid_params");
    }

    #[test]
    fn json_values_are_one_object_read_strictly_from_an_argument_or_stdin() {
        let json = |text: &str| values(ValuesFrom::Json(text.into()), &mut std::io::empty());
        let read =
            json(r#"{"month":"2026-12-01","n":9007199254740993,"note":null,"ok":true}"#).unwrap();
        assert_eq!(read.0.len(), 4);
        assert!(matches!(
            &read.0["n"],
            wire::Given::Json(value) if value.as_i64() == Some(9_007_199_254_740_993)
        ));
        let secret = "s3cret-customer-42";
        for text in [
            format!(r#"{{"month":"{secret}","month":"{secret}"}}"#),
            format!(r#"["{secret}"]"#),
            format!(r#"{{"month":["{secret}"]}}"#),
            format!(r#"{{"month":{{"text":"{secret}"}}}}"#),
            format!("{{\"month\": \"{secret}"),
            "{}".to_owned() + &" ".repeat(tabletist_access::contract::MAX_VALUES_BYTES),
        ] {
            let failed = json(&text).unwrap_err();
            assert_eq!(failed.code, "invalid_params", "{text:.40}");
            assert!(!failed.message.contains(secret));
        }
        let mut stdin = std::io::Cursor::new(br#"{"month":"2026-12-01"}"#.to_vec());
        let read = values(ValuesFrom::Stdin, &mut stdin).unwrap();
        assert_eq!(read.0.len(), 1);
        // More than a run's values may be: not read on.
        let mut endless = std::io::repeat(b' ');
        let failed = values(ValuesFrom::Stdin, &mut endless).unwrap_err();
        assert_eq!(failed.message, wire::ValuesUnread::TooLarge.message());
    }

    #[test]
    fn a_pin_that_is_not_the_publication_in_force_says_the_one_that_is() {
        let now = tabletist_access::published::QueryInfo {
            name: "monthly_revenue".into(),
            title: String::new(),
            description: String::new(),
            revision: 3,
            publication: "pub_new".into(),
            parameters: Vec::new(),
            columns: Vec::new(),
            rows: None,
            timeout_ms: None,
        };
        assert_eq!(unpinned(&Pins::default(), &now), None);
        let pins = |revision, publication: Option<&str>| Pins {
            revision,
            publication: publication.map(str::to_owned),
        };
        assert_eq!(unpinned(&pins(Some(3), Some("pub_new")), &now), None);
        for stale in [
            pins(Some(2), None),
            pins(None, Some("pub_old")),
            pins(Some(3), Some("pub_old")),
        ] {
            let failed = unpinned(&stale, &now).unwrap();
            assert_eq!(failed.code, "query_changed");
            assert!(
                failed.message.contains("revision 3 (pub_new)"),
                "{}",
                failed.message
            );
        }
    }

    #[test]
    fn a_revision_pins_a_run_only_beside_its_publication_token() {
        let pins = |revision, publication: Option<&str>| Pins {
            revision,
            publication: publication.map(str::to_owned),
        };
        let alone = pins(Some(3), None).checked().unwrap_err();
        assert_eq!(alone.code, "invalid_arguments");
        assert_eq!(exit_code(&alone.code), exit::USAGE);
        assert!(alone.message.contains("--publication"), "{}", alone.message);
        assert!(!alone.message.contains("  "), "{}", alone.message);
        for fine in [
            pins(None, None),
            pins(None, Some("pub_new")),
            pins(Some(3), Some("pub_new")),
        ] {
            assert_eq!(fine.clone().checked(), Ok(fine));
        }
    }

    #[test]
    fn each_kind_of_failure_has_its_exit_code() {
        let cases = [
            ("transport", 1),
            ("invalid_arguments", 2),
            ("invalid_params", 2),
            ("too_large", 2),
            ("not_running", 3),
            ("not_proven", 3),
            ("endpoint_busy", 3),
            ("app_too_old", 3),
            ("unknown_connection", 4),
            ("unknown_schema", 4),
            ("unknown_table", 4),
            ("not_read_only", 5),
            ("too_many_statements", 5),
            ("table_hidden", 5),
            ("masked_column_used", 5),
            ("system_catalog", 5),
            ("function_not_allowed", 5),
            ("query_failed", 6),
            ("timeout", 7),
            ("cancelled", 8),
            ("server_stopped", 8),
            ("connection_unavailable", 9),
            ("busy", 9),
            ("not_supported", 2),
            ("not_in_standalone", 2),
            ("unknown_query", 4),
            ("query_changed", 5),
            ("operations_only", 5),
            ("operations_paused", 9),
            ("unknown_continuation", 4),
            ("key_not_allowed", 5),
            ("keys_only", 5),
            ("denied_by_server", 6),
            ("reply_too_large", 6),
            ("key_changed", 9),
            ("unknown_profile", 3),
            ("profile_untrusted", 3),
            ("profile_invalid", 3),
            ("profile_not_allowed", 3),
            ("administrator_forbids", 3),
            ("audit_unavailable", 3),
        ];
        for (code, exit) in cases {
            assert_eq!(exit_code(code), exit, "{code}");
        }
        assert_eq!(exit::INTERRUPTED, 130);
    }

    #[test]
    fn a_statement_comes_from_the_argument_a_file_or_stdin() {
        let mut nothing = std::io::empty();
        assert_eq!(
            statement(Source::Text("SELECT 1".into()), &mut nothing).unwrap(),
            "SELECT 1"
        );
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("report.sql");
        std::fs::write(&file, "SELECT 'é'\n").unwrap();
        assert_eq!(
            statement(Source::File(file), &mut nothing).unwrap(),
            "SELECT 'é'\n"
        );
        let mut piped = std::io::Cursor::new(b"SELECT 2".to_vec());
        assert_eq!(statement(Source::Stdin, &mut piped).unwrap(), "SELECT 2");
        let missing = statement(Source::File(dir.path().join("none.sql")), &mut nothing);
        assert_eq!(missing.unwrap_err().code, "invalid_arguments");
        let mut empty = std::io::Cursor::new(b"  \n".to_vec());
        assert_eq!(
            statement(Source::Stdin, &mut empty).unwrap_err().message,
            "The statement is empty."
        );
        let mut binary = std::io::Cursor::new(vec![0xff, 0xfe]);
        assert_eq!(
            statement(Source::Stdin, &mut binary).unwrap_err().code,
            "invalid_arguments"
        );
        let mut long = std::io::Cursor::new(vec![b' '; tabletist_db::agent::MAX_SQL_BYTES + 1]);
        assert_eq!(
            statement(Source::Stdin, &mut long).unwrap_err().code,
            "too_large"
        );
    }

    #[test]
    fn params_are_a_json_array() {
        assert_eq!(
            params(r#"[42, "it's", null, true, 1.5]"#).unwrap(),
            vec![
                serde_json::json!(42),
                serde_json::json!("it's"),
                serde_json::Value::Null,
                serde_json::json!(true),
                serde_json::json!(1.5)
            ]
        );
        for wrong in ["42", "{\"a\": 1}", "[1,", ""] {
            assert_eq!(params(wrong).unwrap_err().code, "invalid_params", "{wrong}");
        }
    }

    #[test]
    fn a_failure_is_said_as_text_a_terminal_does_not_act_on() {
        let failed = Failed::new("query_failed", "invalid input: \"\x1b]0;owned\x07\"");
        let line = said(Format::Table, &failed, None);
        assert!(!line.contains('\x1b') && !line.contains('\x07'), "{line:?}");
        assert!(line.ends_with("(query_failed)"), "{line:?}");
        let json: serde_json::Value =
            serde_json::from_str(&said(Format::Json, &failed, None)).unwrap();
        assert_eq!(json["error"]["message"], failed.message);
        assert!(!said(Format::Json, &failed, None).contains('\x1b'));
    }

    #[test]
    fn a_terminal_gets_a_table_and_anything_else_json() {
        assert_eq!(Format::default_for(true), Format::Table);
        assert_eq!(Format::default_for(false), Format::Json);
    }
}
