//! `tabletist connections`, `schemas`, `tables`, `describe`, `search`,
//! `capabilities` and `query`: the connections agents may use, from a
//! terminal or a script.
//!
//! Each command is a client of the running app, as `tabletist mcp` is: it
//! reaches the app's endpoint (`crate::endpoint`), proves the key, asks
//! one [`Request`] and reads one [`Response`]. It never reads a password,
//! the connections file or a database itself, and it has an agent's
//! rights, no more: the app's agent server answers it as it answers an
//! agent, and writes each call to the same log.
//!
//! It runs before the logger, the settings and the window. stdout has the
//! answer and nothing else; why a command failed goes to stderr, and its
//! exit code says what kind of failure it was ([`exit`]).

pub mod doctor;
pub mod output;

/// The Agent Skill that teaches the command line, whose marked part is
/// what Settings' Copy agent instructions copies.
const SKILL: &str = include_str!("../../../skills/tabletist/SKILL.md");

/// The skill's agent instructions, with `word` (see
/// `endpoint::CommandLine`) for each `tabletist` that names the program:
/// one source for the skill and the button.
pub fn agent_instructions(word: &str) -> String {
    let marked = SKILL
        .split_once("<!-- agent-instructions:start -->")
        .and_then(|(_, rest)| rest.split_once("<!-- agent-instructions:end -->"))
        .map_or("", |(marked, _)| marked)
        .trim();
    if word == "tabletist" {
        return marked.to_owned();
    }
    marked
        .replace("`tabletist`", &format!("`{word}`"))
        .replace("`tabletist ", &format!("`{word} "))
}

use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use tabletist_access::wire::{self, Request, Response};

use crate::endpoint::reach::Unreached;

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
        "transport" | "internal" => exit::INTERNAL,
        "invalid_arguments" | "invalid_params" | "invalid_statement" | "too_large"
        | "not_supported" => exit::USAGE,
        "not_running" | "not_proven" | "endpoint_busy" | "no_answer" | "app_too_old"
        | "app_too_new" => exit::UNAVAILABLE,
        "unknown_connection" | "unknown_schema" | "unknown_table" | "unknown_query"
        | "unknown_proposal" | "unknown_row" => exit::UNKNOWN,
        "query_changed" | "operations_only" => exit::REFUSED,
        "query_failed" => exit::QUERY_FAILED,
        "timeout" => exit::TIMEOUT,
        "cancelled" | "server_stopped" => exit::CANCELLED,
        "connection_unavailable" | "busy" | "operations_paused" => exit::CONNECTION,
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
                "--revision needs --publication: a revision number alone may name another \
                 publication after the approvals are lost or restored. Pin the publication \
                 token `tabletist queries` gives, with or without its revision.",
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
                    return Err(invalid(
                        "--param takes NAME=VALUE, and NAME is a parameter's name, as \
                         `tabletist queries` lists it.",
                    ));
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
                 again with `tabletist queries`, then run it.",
                output::plain(&now.name),
                now.revision,
                output::plain(&now.publication),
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
}

impl Failed {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_owned(),
            message: message.into(),
        }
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

/// How long a command tries the endpoint: the app may be starting.
const REACH_TIME: Duration = Duration::from_millis(500);

/// The most bytes of the app's answer: an answer is kept under 256 kB of
/// JSON, which the wire writes in more words.
const MAX_RESPONSE: u64 = 64 * 1024 * 1024;

/// What became of the request.
#[derive(Debug)]
enum Outcome {
    Answered(Box<Response>),
    /// The app was not reached, or did not prove it holds the key.
    Failed(Failed),
    /// The app proved its key, then the call came to nothing: a version
    /// that does not fit, a refusal, or a connection lost.
    Broke(Failed),
    /// Ctrl+C: the connection to the app was let go, which stops the call.
    Interrupted,
}

/// Runs a command to its end, and says how it ended.
pub fn main(invocation: Invocation) -> ExitCode {
    let format = invocation
        .format
        .unwrap_or_else(|| Format::default_for(std::io::stdout().is_terminal()));
    let dir = invocation
        .endpoint
        .clone()
        .unwrap_or_else(|| crate::paths::AppDirs::discover().agents_dir());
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
    let code = runtime.block_on(async {
        let outcome = tokio::select! {
            outcome = asked(&dir, &invocation) => outcome,
            // Whatever the request had got to is let go: the app reads the
            // end of the connection as the end of the call, and has the
            // database stop the statement.
            _ = tokio::signal::ctrl_c() => Outcome::Interrupted,
        };
        match outcome {
            Outcome::Answered(response) => match *response {
                Response::Refused { code, message } => report(format, &Failed { code, message }),
                // Written on a thread of its own, while Ctrl+C is still
                // heard: a reader that stops reading holds the write, and
                // the command must still end when it is asked to.
                response => {
                    let writing = tokio::task::spawn_blocking(move || written(&response, format));
                    tokio::select! {
                        code = writing => code.unwrap_or(exit::INTERNAL),
                        _ = tokio::signal::ctrl_c() => {
                            let failed = Failed::new(
                                "cancelled",
                                "Interrupted while the answer was written.",
                            );
                            report(format, &failed);
                            exit::INTERRUPTED
                        }
                    }
                }
            },
            Outcome::Failed(failed) | Outcome::Broke(failed) => report(format, &failed),
            Outcome::Interrupted => {
                let failed = Failed::new("cancelled", "Cancelled. Tabletist stopped the call.");
                report(format, &failed);
                exit::INTERRUPTED
            }
        }
    });
    // A write that Ctrl+C left blocked is not waited for.
    runtime.shutdown_background();
    ExitCode::from(code)
}

/// Writes `response` to stdout, its notes to stderr. A reader that went
/// away (`| head`) is no failure: what it read was the answer.
fn written(response: &Response, format: Format) -> u8 {
    let style = output::Style {
        color: format == Format::Table && colors(),
    };
    let stdout = std::io::stdout();
    let mut out = std::io::BufWriter::new(stdout.lock());
    let mut notes = std::io::stderr();
    let done =
        output::write(response, format, style, &mut out, &mut notes).and_then(|()| out.flush());
    match done {
        Ok(()) => exit::OK,
        Err(error) if error.kind() == std::io::ErrorKind::BrokenPipe => exit::OK,
        Err(error) => report(
            format,
            &Failed::new("internal", format!("could not write the answer: {error}")),
        ),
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
    // Nothing comes of a stderr that is closed.
    let _ = writeln!(std::io::stderr(), "{}", said(format, failed));
    exit_code(&failed.code)
}

/// The line that says why a command failed.
fn said(format: Format, failed: &Failed) -> String {
    match format {
        Format::Json | Format::Jsonl => serde_json::json!({
            "error": { "code": failed.code, "message": failed.message }
        })
        .to_string(),
        // A database's error can quote a row's value: written as text,
        // never as what a terminal would act on.
        Format::Table | Format::Csv => format!(
            "tabletist: {} ({})",
            output::plain(&failed.message),
            failed.code
        ),
    }
}

/// What a command says when the app could not be reached.
fn unreached(unreached: Unreached) -> Failed {
    match unreached {
        Unreached::NotRunning => Failed::new(
            "not_running",
            "Tabletist is not running, or programmatic access is off in it. Open Tabletist \
             and turn on Allow programmatic access in Settings › Agents, then try again.",
        ),
        Unreached::Busy => Failed::new("endpoint_busy", crate::endpoint::BUSY),
        Unreached::NotProven => Failed::new(
            "not_proven",
            "What answered at Tabletist's endpoint did not prove it holds Tabletist's key, and \
             was told nothing. Open Tabletist, then try again.",
        ),
        Unreached::NoAnswer => Failed::new("no_answer", "Tabletist did not answer."),
        // The app's own words: too many agents connected, or stopping.
        Unreached::Refused(said) => Failed::new("endpoint_busy", said),
    }
}

/// The revision of the protocol (`wire::REVISION`) that first had
/// `request`: an app of an older one is not asked it.
fn needs(request: &Request) -> u32 {
    request.revision()
}

/// Asks what `invocation` asks. A run is pinned first: `inspect` names
/// the publication in force, which is checked against the caller's pins
/// and is the only one the run may run. The service refuses the run where
/// another is in force by then.
async fn asked(dir: &Path, invocation: &Invocation) -> Outcome {
    let Request::Run(run) = &invocation.request else {
        return ask(dir, &invocation.request).await;
    };
    let inspect = Request::Inspect(wire::InspectAsked {
        connection: run.connection.clone(),
        query: run.query.clone(),
    });
    let now = match ask(dir, &inspect).await {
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
    ask(dir, &Request::Run(run)).await
}

/// Reaches the app, asks `request`, and reads the answer.
#[cfg(any(unix, windows))]
async fn ask(dir: &Path, request: &Request) -> Outcome {
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt};
    // Too long for the app to read: said before anything is sent.
    let line = match line(request) {
        Ok(line) => line,
        Err(failed) => return Outcome::Failed(failed),
    };
    let (stream, answer) = match crate::endpoint::reach::greet_telling(
        dir,
        Some(crate::endpoint::Client::Cli),
        // Published queries are told to a session of revision 3.
        Some(wire::REVISION),
        REACH_TIME,
    )
    .await
    {
        Ok(greeted) => greeted,
        Err(not) if not.proven => return Outcome::Broke(unreached(not.why)),
        Err(not) => return Outcome::Failed(unreached(not.why)),
    };
    match answer {
        crate::endpoint::Answer::Cli { protocol, revision }
            if protocol == wire::PROTOCOL && revision < needs(request) =>
        {
            return Outcome::Broke(Failed::new(
                "app_too_old",
                "The Tabletist that is running is older than this command, and cannot answer \
                 it. Update Tabletist, or quit it and open it again after an update.",
            ));
        }
        crate::endpoint::Answer::Cli { protocol, .. } if protocol == wire::PROTOCOL => {}
        crate::endpoint::Answer::Cli { .. } => {
            return Outcome::Broke(Failed::new(
                "app_too_new",
                "The Tabletist that is running speaks a later version of the command line's \
                 protocol. Run the tabletist that came with it.",
            ));
        }
        // An app from before the command line: it took this for an agent.
        crate::endpoint::Answer::Ok
        | crate::endpoint::Answer::Prove { .. }
        | crate::endpoint::Answer::Refused(_) => {
            return Outcome::Broke(Failed::new(
                "app_too_old",
                "The Tabletist that is running is older than this command. Quit Tabletist and \
                 open it again, then try again.",
            ));
        }
    }
    let (reader, mut writer) = tokio::io::split(stream);
    let lost = |what: &str| {
        Outcome::Broke(Failed::new(
            "transport",
            format!("The connection to Tabletist {what}."),
        ))
    };
    if writer.write_all(&line).await.is_err() || writer.flush().await.is_err() {
        return lost("closed before the request was sent");
    }
    // The writing half stays open: its end would tell the app that the
    // command is gone, which stops the call.
    let mut reader = tokio::io::BufReader::new(reader).take(MAX_RESPONSE);
    let mut answer = Vec::new();
    match reader.read_until(b'\n', &mut answer).await {
        Ok(0) => return lost("closed before it answered"),
        Ok(_) if answer.last() == Some(&b'\n') => {}
        Ok(_) => return lost("closed half way through its answer"),
        Err(_) => return lost("broke"),
    }
    drop(writer);
    match serde_json::from_slice::<Response>(&answer) {
        Ok(response) => Outcome::Answered(Box::new(response)),
        Err(_) => Outcome::Broke(Failed::new(
            "transport",
            "Tabletist's answer could not be read. Run the tabletist that came with the app.",
        )),
    }
}

/// `request` as the line it is sent on: its JSON, in which serde escapes
/// every line end, and `\n`. The app reads at most
/// [`tabletist_access::MAX_MESSAGE_BYTES`] before the line's end: a
/// longer request is `too_large`, never sent.
fn line(request: &Request) -> Result<Vec<u8>, Failed> {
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

/// Nothing to reach here (`endpoint::AVAILABLE`).
#[cfg(not(any(unix, windows)))]
async fn ask(_dir: &Path, _request: &Request) -> Outcome {
    let _ = (REACH_TIME, MAX_RESPONSE, unreached);
    Outcome::Failed(Failed::new(
        "not_running",
        "Agents cannot reach Tabletist on this system.",
    ))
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

    #[test]
    fn the_agent_instructions_name_the_program_as_a_shell_finds_it() {
        let plain = agent_instructions("tabletist");
        assert!(plain.starts_with("To read a database"), "{plain}");
        assert!(plain.contains("`tabletist doctor --format json`"));
        assert!(!plain.contains("<!--"));
        let path = "'/Users/ada/My Apps/tabletist'";
        let named = agent_instructions(path);
        assert!(named.contains(&format!("`{path} doctor --format json`")));
        assert!(named.contains(&format!("use the `{path}` command")));
        assert!(!named.contains("`tabletist"), "{named}");
        // Tabletist, the app, keeps its name.
        assert!(named.contains("in Tabletist"));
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

    /// A command line greets as revision 3, and asks an app of revision 2
    /// nothing of published queries: `app_too_old`, before a request is
    /// sent. Asked what that app knows, it asks it as before.
    #[cfg(unix)]
    #[tokio::test]
    async fn an_app_of_revision_two_is_asked_no_published_query() {
        for (request, refused) in [
            (
                Request::Run(wire::RunAsked {
                    connection: "Bookshop · dev".into(),
                    query: "monthly_revenue".into(),
                    publication: String::new(),
                    values: wire::Values::default(),
                    asked: tabletist_access::Asked::default(),
                }),
                true,
            ),
            (
                Request::Queries(wire::QueriesAsked {
                    connection: "Bookshop · dev".into(),
                }),
                true,
            ),
            (Request::Connections, false),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let at = dir.path().join("run");
            let app = crate::endpoint::reach::testing::app_of_revision(&at, 2).await;
            let invocation = Invocation {
                request,
                format: Some(Format::Json),
                endpoint: Some(at.clone()),
                pins: Pins::default(),
            };
            let outcome = asked(&at, &invocation).await;
            let (said, sent) = app.await.unwrap();
            assert_eq!(said, Some(wire::REVISION));
            match refused {
                true => {
                    assert!(
                        matches!(&outcome, Outcome::Broke(failed) if failed.code == "app_too_old"),
                        "{outcome:?}"
                    );
                    assert!(!sent);
                }
                false => assert!(sent, "{outcome:?}"),
            }
        }
    }

    /// An app of the first revision is asked what it knows, and never a
    /// search or a status, which it would refuse as a request it cannot
    /// read.
    #[test]
    fn a_request_says_the_revision_it_needs() {
        let asked = tabletist_access::search::Asked {
            pattern: "order".into(),
            ..Default::default()
        };
        assert_eq!(needs(&Request::Connections), 1);
        assert_eq!(
            needs(&Request::Describe {
                connection: "Bookshop".into(),
                table: "orders".into(),
            }),
            1
        );
        assert_eq!(
            needs(&Request::Search {
                connection: "Bookshop".into(),
                asked,
            }),
            2
        );
        assert_eq!(needs(&Request::Status), 2);
        // A published query is asked of an app of revision 3 only: an
        // older one is `app_too_old` before anything is sent.
        let inspect = Request::Inspect(wire::InspectAsked {
            connection: "Bookshop".into(),
            query: "monthly_revenue".into(),
        });
        assert_eq!(needs(&inspect), 3);
        const { assert!(wire::REVISION >= 2) };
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
            ("unknown_query", 4),
            ("query_changed", 5),
            ("operations_only", 5),
            ("operations_paused", 9),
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
        let line = said(Format::Table, &failed);
        assert!(!line.contains('\x1b') && !line.contains('\x07'), "{line:?}");
        assert!(line.ends_with("(query_failed)"), "{line:?}");
        let json: serde_json::Value = serde_json::from_str(&said(Format::Json, &failed)).unwrap();
        assert_eq!(json["error"]["message"], failed.message);
        assert!(!said(Format::Json, &failed).contains('\x1b'));
    }

    #[test]
    fn a_terminal_gets_a_table_and_anything_else_json() {
        assert_eq!(Format::default_for(true), Format::Table);
        assert_eq!(Format::default_for(false), Format::Json);
    }

    /// The command line against the app's own agent server, on an endpoint
    /// of its own: the greeting, the gateway, the log.
    #[cfg(any(unix, windows))]
    mod served {
        use std::path::PathBuf;
        use std::time::{Duration, Instant};

        use serde_json::{Value as Json, json};
        use tabletist_access::wire::{Request, Response};
        use tabletist_access::{Asked, Cell};

        use super::super::{Outcome, ask};
        use crate::backend::{AgentsCommand, AgentsEvent, Backend, Command, Event, Waker};
        use crate::connections::{
            AgentAccess, Agents as AgentSettings, ConnectionId, PasswordMode, SavedConnection,
        };
        use crate::env::Environment;
        use crate::secrets::Keyring;

        const WAIT: Duration = Duration::from_secs(20);

        /// In the database file's name, which nothing a command is told may
        /// hold.
        const MARKER: &str = "PRIVATE-cli-7f3a";

        fn saved(
            id: &str,
            name: &str,
            access: AgentAccess,
            path: &std::path::Path,
        ) -> SavedConnection {
            SavedConnection {
                id: ConnectionId(id.into()),
                name: name.into(),
                group: None,
                environment: Environment::Dev,
                // A person may write here: an agent's session never does.
                read_only: Some(false),
                password: PasswordMode::None,
                ssh_secret: PasswordMode::None,
                password_command: Vec::new(),
                spec: tabletist_db::ConnectSpec::sqlite(path),
                agents: AgentSettings {
                    access,
                    ..AgentSettings::default()
                },
            }
        }

        /// The app's agent server, serving `saved` at an endpoint of its
        /// own.
        struct App {
            backend: Backend,
            dir: tempfile::TempDir,
            runtime: tokio::runtime::Runtime,
        }

        impl App {
            fn start(saved: impl FnOnce(&std::path::Path) -> Vec<SavedConnection>) -> Self {
                Self::start_with(|file| crate::backend::agentable(&saved(file)))
            }

            /// The app, letting agents use `connections`, made for the
            /// Bookshop's file. The file's name is in nothing a command
            /// is told ([`MARKER`]).
            fn start_with(
                connections: impl FnOnce(&std::path::Path) -> Vec<crate::backend::Agentable>,
            ) -> Self {
                let dir = tempfile::tempdir().unwrap();
                let file = dir.path().join(format!("{MARKER}.db"));
                tabletist_db::fixtures::write_sqlite_bookshop(&file).unwrap();
                let mut app = Self {
                    runtime: tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                        .unwrap(),
                    backend: Backend::start_with(Waker::default(), Keyring::memory()),
                    dir,
                };
                app.policy(connections(&file));
                app.backend.send(Command::Agents(AgentsCommand::Start {
                    log: app.dir.path().join("agents.sqlite3"),
                    log_days: 30,
                    endpoint: Some(app.dir.path().join("run")),
                }));
                loop {
                    match app.backend.wait(WAIT) {
                        Some(Event::Agents(AgentsEvent::Started { .. })) => break,
                        Some(Event::Agents(AgentsEvent::Failed(why))) => panic!("{why}"),
                        Some(_) => {}
                        None => panic!("the server did not start"),
                    }
                }
                app
            }

            /// What agents may use from now on.
            fn policy(&mut self, connections: Vec<crate::backend::Agentable>) {
                self.backend.send(Command::Agents(AgentsCommand::Policy {
                    connections,
                    offered: Vec::new(),
                    host_keys: tabletist_db::HostKeys::default(),
                    notes: crate::backend::NotesById::new(),
                }));
            }

            /// The Bookshop's file.
            fn file(&self) -> PathBuf {
                self.dir.path().join(format!("{MARKER}.db"))
            }

            fn endpoint(&self) -> PathBuf {
                self.dir.path().join("run")
            }

            fn ask(&self, request: Request) -> Response {
                asked(&self.endpoint(), &request)
            }

            fn query(&self, sql: &str, params: Vec<Json>, asked: Asked) -> Response {
                self.ask(Request::Query {
                    connection: "Bookshop · dev".into(),
                    sql: sql.into(),
                    params,
                    asked,
                })
            }

            /// The calls in the log, the newest first, once `count` are.
            fn logged(&self, count: usize) -> Vec<tabletist_access::Entry> {
                let path = self.dir.path().join("agents.sqlite3");
                let deadline = Instant::now() + WAIT;
                loop {
                    let calls = self.runtime.block_on(async {
                        let log = tabletist_access::Log::open_to_read(&path).unwrap().unwrap();
                        log.latest(100).await.unwrap()
                    });
                    if calls.len() >= count {
                        return calls;
                    }
                    assert!(
                        Instant::now() < deadline,
                        "{} calls in the log, and {count} were awaited",
                        calls.len()
                    );
                    std::thread::sleep(Duration::from_millis(20));
                }
            }

            /// Speaks MCP on the same endpoint: see [`mcp_on`].
            fn mcp(&self, tool: &str, arguments: Json) -> Json {
                mcp_on(&self.endpoint(), tool, arguments)
            }
        }

        /// What a command is answered at `endpoint`, on a runtime of its
        /// own. Nothing in it names the Bookshop's file.
        fn asked(endpoint: &std::path::Path, request: &Request) -> Response {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            match runtime.block_on(ask(endpoint, request)) {
                Outcome::Answered(response) => {
                    let said = serde_json::to_string(&response).unwrap();
                    assert!(!said.contains(MARKER), "{said}");
                    *response
                }
                other => panic!("{other:?}"),
            }
        }

        /// Speaks MCP at `endpoint`, as `tabletist mcp` relays an agent: one
        /// tool call, its result's JSON, or a refusal's code and sentence.
        fn mcp_on(endpoint: &std::path::Path, tool: &str, arguments: Json) -> Json {
            use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            runtime.block_on(async {
                let (stream, answer) =
                    crate::endpoint::reach::greet(endpoint, None, Duration::from_secs(2))
                        .await
                        .unwrap();
                assert_eq!(answer, crate::endpoint::Answer::Ok);
                let (read, mut write) = tokio::io::split(stream);
                let mut lines = tokio::io::BufReader::new(read).lines();
                let messages = [
                    json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
                        "protocolVersion": "2025-06-18",
                        "capabilities": {},
                        "clientInfo": { "name": "test", "version": "1" },
                    }}),
                    json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
                    json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {
                        "name": tool, "arguments": arguments,
                    }}),
                ];
                let mut last = Json::Null;
                for message in messages {
                    write
                        .write_all(format!("{message}\n").as_bytes())
                        .await
                        .unwrap();
                    if message.get("id").is_some() {
                        let line = lines.next_line().await.unwrap().unwrap();
                        last = serde_json::from_str(&line).unwrap();
                    }
                }
                // A refusal is said in a sentence, with its code beside it.
                if last["result"]["isError"] == json!(true) {
                    return last["result"]["structuredContent"].clone();
                }
                let text = last["result"]["content"][0]["text"]
                    .as_str()
                    .unwrap()
                    .to_owned();
                serde_json::from_str(&text).unwrap()
            })
        }

        fn shop(path: &std::path::Path) -> Vec<SavedConnection> {
            let mut masked = saved("shop", "Bookshop", AgentAccess::Read, path);
            masked.agents.tables =
                tabletist_db::agent::Tables::AllExcept(vec!["book_covers".parse().unwrap()]);
            masked.agents.masked = vec!["customers.email".parse().unwrap()];
            vec![
                masked,
                saved("off", "Ledger", AgentAccess::Off, path),
                saved("other", "Second shop", AgentAccess::Read, path),
            ]
        }

        fn refused(response: &Response) -> (&str, &str) {
            match response {
                Response::Refused { code, message } => (code, message),
                other => panic!("{other:?}"),
            }
        }

        #[test]
        fn the_command_line_reads_what_an_agent_may_and_nothing_more() {
            let app = App::start(shop);
            // Only the connections open to agents, by the names MCP has.
            let Response::Connections { connections, .. } = app.ask(Request::Connections) else {
                panic!()
            };
            let names: Vec<&str> = connections.iter().map(|info| info.name.as_str()).collect();
            assert_eq!(names, ["Bookshop · dev", "Second shop · dev"]);
            assert_eq!(connections[0].person.hidden, ["book_covers"]);
            assert!(!connections[0].capabilities.write);

            // An Off connection and one that is not there answer alike.
            let off = app.ask(Request::Schemas {
                connection: "Ledger · dev".into(),
            });
            let none = app.ask(Request::Schemas {
                connection: "Nothing".into(),
            });
            assert_eq!(refused(&off).0, "unknown_connection");
            assert_eq!(refused(&none).0, "unknown_connection");
            assert_eq!(
                refused(&off).1.replace("Ledger · dev", "X"),
                refused(&none).1.replace("Nothing", "X")
            );

            let Response::Schemas { schemas } = app.ask(Request::Schemas {
                connection: "Bookshop · dev".into(),
            }) else {
                panic!()
            };
            assert_eq!(schemas.home.as_deref(), Some("main"));

            // The hidden table is not listed.
            let Response::Tables { schema, tables } = app.ask(Request::Tables {
                connection: "Bookshop · dev".into(),
                schema: None,
            }) else {
                panic!()
            };
            assert_eq!(schema, "main");
            let listed: Vec<&str> = tables.iter().map(|object| object.name.as_str()).collect();
            assert!(
                listed.contains(&"books") && !listed.contains(&"book_covers"),
                "{listed:?}"
            );
            let unknown = app.ask(Request::Tables {
                connection: "Bookshop · dev".into(),
                schema: Some("elsewhere".into()),
            });
            assert_eq!(refused(&unknown).0, "unknown_schema");

            // Described, the masked column says nothing of its values.
            let Response::Described { table } = app.ask(Request::Describe {
                connection: "Bookshop · dev".into(),
                table: "customers".into(),
            }) else {
                panic!()
            };
            let email = table
                .columns
                .iter()
                .find(|column| column.name == "email")
                .unwrap();
            assert!(email.masked && email.comment.is_none() && email.default.is_none());
            for (table, code) in [
                ("book_covers", "table_hidden"),
                ("nothing", "unknown_table"),
            ] {
                let response = app.ask(Request::Describe {
                    connection: "Bookshop · dev".into(),
                    table: table.into(),
                });
                assert_eq!(refused(&response).0, code, "{table}");
            }

            // A read, its values bound, within the least of the limits.
            let Response::Rows { rows } = app.query(
                "SELECT id, title, price FROM books WHERE id > ? ORDER BY id",
                vec![json!(2)],
                Asked {
                    rows: Some(3),
                    timeout_ms: None,
                },
            ) else {
                panic!()
            };
            assert_eq!(rows.rows.len(), 3);
            assert_eq!(rows.rows[0][0], Cell::Int(3));
            assert_eq!(rows.cut, Some(tabletist_access::Cut::RowLimit));
            // Asking for more than the connection allows is the connection's.
            let Response::Rows { rows } = app.query(
                "SELECT id FROM books",
                Vec::new(),
                Asked {
                    rows: Some(1_000_000),
                    timeout_ms: Some(3_600_000),
                },
            ) else {
                panic!()
            };
            assert_eq!(rows.rows.len(), 12);
            // A masked column answers •••.
            let Response::Rows { rows } = app.query(
                "SELECT name, email FROM customers LIMIT 1",
                Vec::new(),
                Asked::default(),
            ) else {
                panic!()
            };
            assert!(rows.columns[1].masked);
            assert_eq!(
                rows.rows[0][1],
                Cell::Text(tabletist_db::agent::MASKED.into())
            );

            // What an agent may not run, the command line may not either.
            for (sql, code) in [
                ("DELETE FROM books", "not_read_only"),
                ("SELECT 1; SELECT 2", "too_many_statements"),
                ("SELECT * FROM book_covers", "table_hidden"),
                (
                    "SELECT name FROM customers WHERE email = 'a'",
                    "masked_column_used",
                ),
            ] {
                let response = app.query(sql, Vec::new(), Asked::default());
                assert_eq!(refused(&response).0, code, "{sql}");
            }
            let wrong = app.query("SELECT ?", vec![json!([1])], Asked::default());
            assert_eq!(refused(&wrong).0, "invalid_params");
            let nothing = app.query(
                "SELECT 1",
                Vec::new(),
                Asked {
                    rows: Some(0),
                    timeout_ms: None,
                },
            );
            assert_eq!(refused(&nothing).0, "invalid_arguments");

            // Each call is in the log, said to have come by the command
            // line; the statement and its values are there, and no row.
            let logged = app.logged(16);
            assert!(logged.iter().all(|entry| entry.transport == "cli"));
            assert!(
                logged
                    .iter()
                    .all(|entry| entry.agent == tabletist_access::CLI_AGENT)
            );
            let read = logged
                .iter()
                .find(|entry| entry.params.as_deref() == Some("[2]"))
                .unwrap();
            assert_eq!(read.tool, "run_query");
            assert_eq!(read.result, "ok");
            assert_eq!(read.rows, Some(3));
            assert_eq!(read.ran_as.as_deref(), Some("read-only transaction"));
            let operations: std::collections::HashSet<&str> =
                logged.iter().map(|entry| entry.tool.as_str()).collect();
            for operation in [
                "list_connections",
                "list_schemas",
                "list_tables",
                "describe_table",
                "run_query",
            ] {
                assert!(operations.contains(operation), "{operation}");
            }
            let off = logged
                .iter()
                .find(|entry| entry.result == "refused" && entry.connection.is_none())
                .unwrap();
            assert_eq!(off.code.as_deref(), Some("unknown_connection"));
        }

        #[test]
        fn the_command_line_and_mcp_answer_alike() {
            let app = App::start(shop);
            let sql = "SELECT b.id, b.title, b.price, c.email, b.title AS id \
                       FROM books b, customers c WHERE b.id <= ? ORDER BY b.id, c.id LIMIT 4";
            let Response::Rows { rows } = app.query(sql, vec![json!(2)], Asked::default()) else {
                panic!()
            };
            let mcp = app.mcp(
                "run_query",
                json!({ "connection": "Bookshop · dev", "sql": sql, "params": [2] }),
            );
            let mut ours = Json::Object(rows.json());
            let mut theirs = mcp;
            // How long each took is its own.
            ours["took_ms"] = json!(0);
            theirs["took_ms"] = json!(0);
            assert_eq!(ours, theirs);
            // Two columns of one name keep their own values.
            assert_eq!(rows.columns[0].name, rows.columns[4].name);
            assert_ne!(rows.rows[0][0], rows.rows[0][4]);
            // Refused alike.
            let ours = app.query("UPDATE books SET price = 0", Vec::new(), Asked::default());
            let theirs = app.mcp(
                "run_query",
                json!({ "connection": "Bookshop · dev", "sql": "UPDATE books SET price = 0" }),
            );
            assert_eq!(refused(&ours).0, "not_read_only");
            assert_eq!(theirs["refused"], "not_read_only");
            // The same sentence, which names the command for the command
            // line and the tool for MCP.
            assert_eq!(
                refused(&ours).1,
                theirs["message"]
                    .as_str()
                    .unwrap()
                    .replace("run_query", "tabletist query")
            );
            // The same connections, the same entries.
            let Response::Connections { connections, .. } = app.ask(Request::Connections) else {
                panic!()
            };
            let listed = app.mcp("list_connections", json!({}));
            let ours: Vec<Json> = connections
                .iter()
                .map(tabletist_access::ConnectionInfo::json)
                .collect();
            assert_eq!(Json::Array(ours), listed["connections"]);
            let logged = app.logged(6);
            let transports: std::collections::HashSet<&str> = logged
                .iter()
                .map(|entry| entry.transport.as_str())
                .collect();
            assert_eq!(transports, ["cli", "stdio"].into_iter().collect());
        }

        /// Minutes of work: six copies of the forty order items, crossed.
        fn slow() -> String {
            let tables: Vec<String> = (1..=6).map(|n| format!("order_items t{n}")).collect();
            let sum: Vec<String> = (1..=6).map(|n| format!("t{n}.quantity")).collect();
            format!(
                "SELECT count(*) FROM {} WHERE {} < 0",
                tables.join(", "),
                sum.join(" + ")
            )
        }

        fn slow_query() -> Request {
            Request::Query {
                connection: "Bookshop · dev".into(),
                sql: slow(),
                params: Vec::new(),
                asked: Asked::default(),
            }
        }

        /// Waits until a call that came at `since` or after has begun: a
        /// call's events from before do not count.
        fn calling(app: &mut App, since: std::time::SystemTime) {
            let deadline = Instant::now() + WAIT;
            loop {
                if let Some(Event::Agents(AgentsEvent::Sessions(open))) =
                    app.backend.wait(Duration::from_millis(50))
                    && open
                        .iter()
                        .any(|session| session.last_call_at.is_some_and(|at| at >= since))
                {
                    return;
                }
                assert!(Instant::now() < deadline, "no call began");
            }
        }

        /// How a call that began, and whose connection was taken away or
        /// changed, ends without its statement running to its end: as
        /// cancelled where it was running, or, where the change came
        /// first, refused.
        const ENDED: [&str; 4] = [
            "cancelled",
            "connection_unavailable",
            "unknown_connection",
            "table_hidden",
        ];

        #[test]
        fn command_lines_and_agents_read_at_once() {
            let app = App::start(shop);
            let endpoint = app.endpoint();
            let threads: Vec<_> = (0..8)
                .map(|n| {
                    let endpoint = endpoint.clone();
                    std::thread::spawn(move || match n % 4 {
                        // Two connections, each one call at a time: the
                        // others wait their turn.
                        0 => {
                            let read = mcp_on(
                                &endpoint,
                                "run_query",
                                json!({ "connection": "Second shop · dev",
                                        "sql": "SELECT count(*) FROM books" }),
                            );
                            assert_eq!(read["rows"], json!([[12]]));
                        }
                        _ => {
                            let connection = match n % 2 {
                                0 => "Second shop · dev",
                                _ => "Bookshop · dev",
                            };
                            let Response::Rows { rows } = asked(
                                &endpoint,
                                &Request::Query {
                                    connection: connection.into(),
                                    sql: "SELECT count(*) FROM books".into(),
                                    params: Vec::new(),
                                    asked: Asked::default(),
                                },
                            ) else {
                                panic!()
                            };
                            assert_eq!(rows.rows[0][0], Cell::Int(12));
                        }
                    })
                })
                .collect();
            for thread in threads {
                thread.join().unwrap();
            }
            let logged = app.logged(8);
            assert_eq!(logged.len(), 8);
            assert!(
                logged.iter().all(|entry| entry.result == "ok"),
                "{logged:?}"
            );
        }

        #[test]
        fn a_server_that_stops_ends_a_commands_call() {
            let mut app = App::start(shop);
            let endpoint = app.endpoint();
            let since = std::time::SystemTime::now();
            let running = std::thread::spawn(move || asked(&endpoint, &slow_query()));
            calling(&mut app, since);
            app.backend.send(Command::Agents(AgentsCommand::Stop));
            let response = running.join().unwrap();
            assert_eq!(refused(&response).0, "server_stopped");
            assert_eq!(super::super::exit_code("server_stopped"), 8);
            // Agents off: as if Tabletist were not running.
            let outcome = app
                .runtime
                .block_on(ask(&app.endpoint(), &Request::Connections));
            assert!(
                matches!(&outcome, Outcome::Failed(failed) if failed.code == "not_running"),
                "{outcome:?}"
            );
        }

        #[test]
        fn a_connection_turned_off_meanwhile_ends_a_commands_call() {
            let mut app = App::start(shop);
            let endpoint = app.endpoint();
            // Opened once already: the call below goes straight to its statement.
            let Response::Rows { .. } = app.query("SELECT 1", Vec::new(), Asked::default()) else {
                panic!()
            };
            let since = std::time::SystemTime::now();
            let running = std::thread::spawn(move || asked(&endpoint, &slow_query()));
            calling(&mut app, since);
            let started = Instant::now();
            let mut off = shop(&app.file());
            off[0].agents.access = AgentAccess::Off;
            app.policy(crate::backend::agentable(&off));
            // The statement takes minutes: ended, whatever it had got to.
            let response = running.join().unwrap();
            assert!(ENDED.contains(&refused(&response).0), "{response:?}");
            assert!(started.elapsed() < Duration::from_secs(8));
            let next = app.ask(Request::Schemas {
                connection: "Bookshop · dev".into(),
            });
            assert_eq!(refused(&next).0, "unknown_connection");
        }

        #[test]
        fn a_call_that_waited_while_the_rules_changed_runs_nothing() {
            let mut app = App::start(shop);
            let endpoint = app.endpoint();
            let since = std::time::SystemTime::now();
            let holding = std::thread::spawn({
                let endpoint = endpoint.clone();
                move || asked(&endpoint, &slow_query())
            });
            calling(&mut app, since);
            // A call is noted as it comes, before it has the connection: so
            // the slow one is seen reading the file before the next is sent,
            // which then waits its turn behind it.
            let file = app.file();
            assert!(
                crate::fixtures::seen_within(WAIT, || crate::fixtures::sqlite_file_read(&file)),
                "the slow call never read the file"
            );
            // Read under the rules as they are, then waits its turn.
            let since = std::time::SystemTime::now();
            let waiting = std::thread::spawn(move || {
                asked(
                    &endpoint,
                    &Request::Query {
                        connection: "Bookshop · dev".into(),
                        sql: "SELECT count(*) FROM books".into(),
                        params: Vec::new(),
                        asked: Asked::default(),
                    },
                )
            });
            calling(&mut app, since);
            // Books hidden meanwhile: the call holding the connection ends,
            // and the one that waited is not run under the old rules.
            let mut hidden = shop(&app.file());
            hidden[0].agents.tables = tabletist_db::agent::Tables::AllExcept(vec![
                "book_covers".parse().unwrap(),
                "books".parse().unwrap(),
            ]);
            app.policy(crate::backend::agentable(&hidden));
            let held = holding.join().unwrap();
            assert!(ENDED.contains(&refused(&held).0), "{held:?}");
            // Refused as changed where it had read the old rules, or as
            // hidden where it read the new: never run under the old. The
            // first is `access`'s own test's, step by step.
            let waited = waiting.join().unwrap();
            let (code, message) = refused(&waited);
            match code {
                "connection_unavailable" => assert!(message.contains("changed"), "{message}"),
                other => assert_eq!(other, "table_hidden"),
            }
            // Called again, it is the rules as they are now.
            let again = app.query("SELECT count(*) FROM books", Vec::new(), Asked::default());
            assert_eq!(refused(&again).0, "table_hidden");
        }

        #[test]
        fn an_administrators_rule_holds_for_the_command_line() {
            let app = App::start_with(|file| {
                let mut connections = crate::backend::agentable(&[saved(
                    "shop",
                    "Bookshop",
                    AgentAccess::Read,
                    file,
                )]);
                connections[0].sources.administrator = vec![tabletist_db::agent::Source {
                    tables: tabletist_db::agent::Tables::AllExcept(vec![
                        "publishers".parse().unwrap(),
                    ]),
                    masked: vec!["customers.phone".parse().unwrap()],
                }];
                connections
            });
            let Response::Capabilities { connection } = app.ask(Request::Capabilities {
                connection: "Bookshop · dev".into(),
            }) else {
                panic!()
            };
            assert_eq!(connection.administrator.len(), 1);
            assert_eq!(connection.administrator[0].hidden, ["publishers"]);
            assert_eq!(connection.administrator[0].masked, ["customers.phone"]);
            let described = app.ask(Request::Describe {
                connection: "Bookshop · dev".into(),
                table: "publishers".into(),
            });
            assert_eq!(refused(&described).0, "table_hidden");
            let read = app.query("SELECT * FROM publishers", Vec::new(), Asked::default());
            assert_eq!(refused(&read).0, "table_hidden");
            let Response::Rows { rows } = app.query(
                "SELECT name, phone FROM customers LIMIT 1",
                Vec::new(),
                Asked::default(),
            ) else {
                panic!()
            };
            assert!(rows.columns[1].masked);
        }

        #[test]
        fn a_command_that_goes_away_stops_its_statement() {
            let app = App::start(shop);
            // Minutes of work: six copies of the forty order items, crossed.
            let tables: Vec<String> = (1..=6).map(|n| format!("order_items t{n}")).collect();
            let sum: Vec<String> = (1..=6).map(|n| format!("t{n}.quantity")).collect();
            let slow = format!(
                "SELECT count(*) FROM {} WHERE {} < 0",
                tables.join(", "),
                sum.join(" + ")
            );
            let request = Request::Query {
                connection: "Bookshop · dev".into(),
                sql: slow,
                params: Vec::new(),
                asked: Asked::default(),
            };
            let started = Instant::now();
            let gone = app.runtime.block_on(async {
                tokio::time::timeout(Duration::from_millis(500), ask(&app.endpoint(), &request))
                    .await
            });
            assert!(gone.is_err(), "the statement ended by itself");
            let logged = app.logged(1);
            assert_eq!(logged[0].tool, "run_query");
            assert_eq!(logged[0].result, "cancelled");
            assert!(
                started.elapsed() < Duration::from_secs(8),
                "{:?}",
                started.elapsed()
            );
            // And the connection is free for the next.
            let Response::Rows { rows } =
                app.query("SELECT count(*) FROM books", Vec::new(), Asked::default())
            else {
                panic!()
            };
            assert_eq!(rows.rows[0][0], Cell::Int(12));
        }

        #[test]
        fn an_app_that_is_not_there_is_said_to_be_so() {
            let dir = tempfile::tempdir().unwrap();
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            let outcome = runtime.block_on(ask(&dir.path().join("run"), &Request::Connections));
            match outcome {
                Outcome::Failed(failed) => {
                    assert_eq!(failed.code, "not_running");
                    assert_eq!(super::super::exit_code(&failed.code), 3);
                }
                other => panic!("{other:?}"),
            }
        }
    }
}
