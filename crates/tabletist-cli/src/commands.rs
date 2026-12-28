//! The commands both programs take, `tabletist` and the standalone
//! `tabletist-cli`: one definition, so their flags, help and completions
//! never differ. The window's own flags are `tabletist`'s alone.

use std::path::PathBuf;

use clap::{ArgGroup, Args, Subcommand, ValueEnum};

use crate::help;

/// What `tabletist` can be asked to do besides opening its window.
#[derive(Debug, Subcommand)]
pub enum Sub {
    /// Connect an MCP agent to the running Tabletist, over stdin and
    /// stdout: deprecated, as the help says.
    #[command(
        about = "[deprecated] Connect an MCP agent to the running Tabletist, over stdin and stdout.",
        long_about = help::MCP_DEPRECATED
    )]
    Mcp {
        /// The folder of the app's socket and key, for tests.
        #[arg(long, hide = true)]
        endpoint: Option<PathBuf>,
    },
    /// List the connections you may use: their names, engines, access and limits.
    Connections {
        #[command(flatten)]
        common: Common,
    },
    /// Show what you may do on a connection, and its limits.
    Capabilities {
        /// The connection's name, as `tabletist connections` lists it.
        connection: String,
        #[command(flatten)]
        common: Common,
    },
    /// List a connection's schemas.
    Schemas {
        /// The connection's name, as `tabletist connections` lists it.
        connection: String,
        #[command(flatten)]
        tracking: TrackingArgs,
        #[command(flatten)]
        common: Common,
    },
    /// List the tables and views of a schema: the connection's own without --schema.
    Tables {
        /// The connection's name, as `tabletist connections` lists it.
        connection: String,
        /// The schema to list.
        #[arg(long)]
        schema: Option<String>,
        #[command(flatten)]
        tracking: TrackingArgs,
        #[command(flatten)]
        common: Common,
    },
    /// Describe a table or view: its columns, keys and indexes, and the
    /// descriptions the person shared with programs.
    #[command(after_help = help::DESCRIBE_EXAMPLES)]
    Describe {
        /// The connection's name, as `tabletist connections` lists it.
        connection: String,
        /// The table, or schema.table for one of another schema.
        #[arg(required_unless_present = "guidance")]
        table: Option<String>,
        /// List the guidance the person shared with programs about the
        /// connection's data (business definitions, joins), instead of a
        /// table.
        #[arg(long, conflicts_with = "table")]
        guidance: bool,
        #[command(flatten)]
        tracking: TrackingArgs,
        #[command(flatten)]
        common: Common,
    },
    /// Find tables, views and columns whose names hold a piece of text, or
    /// whose descriptions the person shared with programs do.
    #[command(after_help = help::SEARCH_EXAMPLES)]
    Search {
        /// The connection's name, as `tabletist connections` lists it.
        connection: String,
        /// A piece of a name, matched without case: no wildcards.
        pattern: String,
        /// Search this schema only: every schema but the system's without it.
        #[arg(long)]
        schema: Option<String>,
        /// Find only tables, views or columns.
        #[arg(long = "type", value_enum, value_name = "TYPE")]
        kind: Option<KindArg>,
        /// Return at most this many matches.
        #[arg(
            long,
            value_name = "MATCHES",
            default_value_t = tabletist_access::search::DEFAULT_LIMIT,
            value_parser = clap::value_parser!(u32).range(1..=i64::from(tabletist_access::search::MAX_LIMIT))
        )]
        limit: u32,
        /// Look in the descriptions the person shared with programs,
        /// instead of in names.
        #[arg(long)]
        descriptions: bool,
        #[command(flatten)]
        tracking: TrackingArgs,
        #[command(flatten)]
        common: Common,
    },
    /// Run one statement that reads, with its values bound as parameters.
    #[command(
        group(ArgGroup::new("input").required(true).args(["sql", "file", "stdin"])),
        after_help = help::QUERY_EXAMPLES
    )]
    Query {
        /// The connection's name, as `tabletist connections` lists it.
        connection: String,
        /// The statement: one SELECT, WITH, VALUES or EXPLAIN of one.
        sql: Option<String>,
        /// Read the statement from this file.
        #[arg(long, value_name = "PATH")]
        file: Option<PathBuf>,
        /// Read the statement from standard input.
        #[arg(long)]
        stdin: bool,
        /// The statement's parameters, as a JSON array: '[42, "Dune", null]'.
        #[arg(long, value_name = "JSON")]
        params: Option<String>,
        /// Return at most this many rows (never more than the connection allows).
        #[arg(long, value_name = "ROWS", value_parser = clap::value_parser!(u32).range(1..))]
        limit: Option<u32>,
        /// Stop the statement after this many seconds (never later than the connection allows).
        #[arg(long, value_name = "SECONDS", value_parser = parse_seconds)]
        timeout: Option<u64>,
        #[command(flatten)]
        tracking: TrackingArgs,
        #[command(flatten)]
        common: Common,
    },
    /// List the queries published on a connection, or show one: its parameters, columns and revision.
    #[command(after_help = help::QUERIES_EXAMPLES)]
    Queries {
        /// The connection's name, as `tabletist connections` lists it.
        connection: String,
        /// One query's name: show it alone, with its limits.
        query: Option<String>,
        #[command(flatten)]
        tracking: TrackingArgs,
        #[command(flatten)]
        common: Common,
    },
    /// Run a published query with its values: never a statement of your own.
    #[command(
        group(ArgGroup::new("values").multiple(false).args(["param", "params_json", "params_stdin"])),
        after_help = help::RUN_EXAMPLES
    )]
    Run {
        /// The connection's name, as `tabletist connections` lists it.
        connection: String,
        /// The query's name, as `tabletist queries` lists it.
        query: String,
        /// One value, as NAME=VALUE; repeat it for each parameter.
        #[arg(long, value_name = "NAME=VALUE")]
        param: Vec<String>,
        /// The values as one JSON object: '{"month": "2026-12-01"}'.
        #[arg(long, value_name = "JSON")]
        params_json: Option<String>,
        /// Read the values as one JSON object from standard input.
        #[arg(long)]
        params_stdin: bool,
        /// Run only if this is the query's revision now; only with --publication.
        #[arg(long, value_name = "N")]
        revision: Option<u64>,
        /// Run only if this is the query's publication now.
        #[arg(long, value_name = "TOKEN")]
        publication: Option<String>,
        /// Return at most this many rows (never more than the query allows).
        #[arg(long, value_name = "ROWS", value_parser = clap::value_parser!(u32).range(1..))]
        limit: Option<u32>,
        /// Stop the query after this many seconds (never later than the query allows).
        #[arg(long, value_name = "SECONDS", value_parser = parse_seconds)]
        timeout: Option<u64>,
        #[command(flatten)]
        tracking: TrackingArgs,
        #[command(flatten)]
        common: Common,
    },
    /// Propose changes to a connection's rows, or one statement, read from
    /// standard input: nothing is written until a person approves them in Tabletist.
    #[command(
        group(ArgGroup::new("input").required(true).args(["json_stdin", "sql_stdin"])),
        after_help = help::PROPOSE_EXAMPLES
    )]
    Propose {
        /// The connection's name, as `tabletist connections` lists it.
        connection: String,
        /// Read the proposal as one JSON object from standard input: keyed
        /// changes, or a statement with its values.
        #[arg(long)]
        json_stdin: bool,
        /// Read one INSERT, UPDATE or DELETE from standard input, its values
        /// with --params and why with --reason.
        #[arg(long, visible_alias = "stdin", requires = "reason")]
        sql_stdin: bool,
        /// Why, for the person who approves it: with --sql-stdin.
        #[arg(long, value_name = "TEXT", requires = "sql_stdin")]
        reason: Option<String>,
        /// The statement's values as one JSON list: '[3, "x", null]'. They
        /// are in the process list: --json-stdin keeps them out of it.
        #[arg(long, value_name = "JSON", requires = "sql_stdin")]
        params: Option<String>,
        #[command(flatten)]
        common: Common,
    },
    /// Show where a proposal stands: pending, approved and written, or why not.
    Proposal {
        /// The proposal's id, as `tabletist propose` gave it.
        id: String,
        #[command(flatten)]
        common: Common,
    },
    /// List the keys of a Redis connection, a page at a time: only those under the prefixes the person lets programs read.
    #[command(after_help = help::KEYS_EXAMPLES)]
    Keys {
        /// The Redis connection's name, as `tabletist connections` lists it.
        connection: String,
        /// List only the keys this glob matches: *, ?, [a-z] and \ to escape one.
        #[arg(long, value_name = "GLOB")]
        pattern: Option<String>,
        /// Give the page after the one that gave this continuation.
        #[arg(long = "continue", value_name = "TOKEN", conflicts_with = "pattern")]
        continuation: Option<String>,
        /// Return at most this many keys (never more than the connection allows).
        #[arg(long, value_name = "KEYS", value_parser = clap::value_parser!(u32).range(1..))]
        limit: Option<u32>,
        /// Stop after this many seconds (never later than the connection allows).
        #[arg(long, value_name = "SECONDS", value_parser = parse_seconds)]
        timeout: Option<u64>,
        #[command(flatten)]
        common: Common,
    },
    /// Show one Redis key: its type, length and expiry, and a part of its value where the person allows values.
    #[command(after_help = help::INSPECT_EXAMPLES)]
    Inspect {
        /// The Redis connection's name, as `tabletist connections` lists it.
        connection: String,
        /// The key's exact name.
        key: String,
        /// KEY is written in base64: for a name that is not UTF-8.
        #[arg(long)]
        base64: bool,
        /// Stop after this many seconds (never later than the connection allows).
        #[arg(long, value_name = "SECONDS", value_parser = parse_seconds)]
        timeout: Option<u64>,
        #[command(flatten)]
        common: Common,
    },
    /// Show when one Redis key expires, if it does.
    #[command(after_help = help::TTL_EXAMPLES)]
    Ttl {
        /// The Redis connection's name, as `tabletist connections` lists it.
        connection: String,
        /// The key's exact name.
        key: String,
        /// KEY is written in base64: for a name that is not UTF-8.
        #[arg(long)]
        base64: bool,
        /// Stop after this many seconds (never later than the connection allows).
        #[arg(long, value_name = "SECONDS", value_parser = parse_seconds)]
        timeout: Option<u64>,
        #[command(flatten)]
        common: Common,
    },
    /// Serve the connections you opened to programs with no window, until it
    /// is stopped: Ctrl+C, or `tabletist service stop`.
    #[command(after_help = help::SERVE_AFTER)]
    Serve {
        /// How to say that it is ready. Default: table on a terminal, json otherwise.
        #[arg(long, value_enum)]
        format: Option<ReportFormat>,
        /// Leave the terminal, and say one line to the start that launched it.
        #[arg(long, hide = true)]
        detached: bool,
        /// Started by the system at login: stay, paused, while the keyring
        /// gives nothing without asking, and serve once it does.
        #[arg(long, hide = true, conflicts_with_all = ["detached", "check"])]
        at_login: bool,
        /// Say in one line whether a service could verify what was approved,
        /// and serve and write nothing.
        #[arg(long, hide = true, conflicts_with = "detached")]
        check: bool,
        /// Where that start waits for the line: Windows hands a detached
        /// program no output to write it on.
        #[cfg(windows)]
        #[arg(long, hide = true, requires = "detached", value_name = "TOKEN")]
        line: Option<String>,
        /// The folder of the app's socket and key, for tests.
        #[arg(long, hide = true)]
        endpoint: Option<PathBuf>,
    },
    /// Start, look at or stop the background service, which serves the
    /// connections you opened to programs with no window, or have it start
    /// at login.
    #[command(after_help = help::SERVICE_AFTER)]
    Service {
        #[command(subcommand)]
        command: ServiceSub,
    },
    /// Check that the command line can read through the running Tabletist, and say what to do where it cannot.
    #[command(after_help = help::DOCTOR_AFTER)]
    Doctor {
        /// How to write the report. Default: table on a terminal, json otherwise.
        #[arg(long, value_enum)]
        format: Option<ReportFormat>,
        /// The folder of the app's socket and key, for tests.
        #[arg(long, hide = true)]
        endpoint: Option<PathBuf>,
    },
    /// Print a shell's completion script for these commands.
    Completions {
        /// bash, zsh, fish, powershell or elvish.
        shell: clap_complete::Shell,
    },
    /// Print this help, or a command's; as JSON for a program with --json.
    Help {
        /// The command to explain.
        command: Option<String>,
        /// Write the help as JSON, from the same definitions.
        #[arg(long)]
        json: bool,
    },
}

/// What `tabletist service` does.
#[derive(Debug, Subcommand)]
pub enum ServiceSub {
    /// Start the background service, and wait until it serves. Nothing where it runs already.
    Start(Served),
    /// Say who serves programs: the background service, an open Tabletist, or nothing.
    Status(Served),
    /// Stop the background service, never an open Tabletist. Nothing where none runs.
    Stop(Served),
    /// Stop the background service and start it again. Refused while a program's call is running or a proposed change waits for approval.
    Restart(Served),
    /// At login: prepare the system's entry that starts the service, turned off. Installs no program and starts nothing.
    Install(AtLogin),
    /// At login: have the system start the service from now on, preparing or repairing its entry. Starts nothing now.
    Enable(AtLogin),
    /// At login: no longer start the service. One that runs goes on, and the entry stays, turned off.
    Disable(AtLogin),
    /// At login: turn it off and remove the system's entry. One that runs goes on, and no program is removed.
    Uninstall(Removed),
}

/// What a command to the service itself takes. Shared, and not written out in
/// each: a debug build would hold every flag of all of them on the main
/// thread's stack at once, which Windows makes small.
#[derive(Debug, Clone, Args)]
pub struct Served {
    /// How to write the answer. Default: table on a terminal, json otherwise.
    #[arg(long, value_enum)]
    pub format: Option<ReportFormat>,
    /// The folder of the app's socket and key, for tests.
    #[arg(long, hide = true)]
    pub endpoint: Option<PathBuf>,
}

/// What a command on start at login takes.
#[derive(Debug, Clone, Args)]
pub struct AtLogin {
    /// How to write the answer. Default: table on a terminal, json otherwise.
    #[arg(long, value_enum)]
    pub format: Option<ReportFormat>,
}

/// What `tabletist service uninstall` takes.
#[derive(Debug, Clone, Args)]
pub struct Removed {
    #[command(flatten)]
    pub of: AtLogin,
    /// Only an entry that starts this very program, for its uninstaller.
    /// Another copy's is no failure, and stays.
    #[arg(long, hide = true)]
    pub of_this_copy: bool,
}

impl ServiceSub {
    /// Its `--format` and its `--endpoint`.
    pub fn given(&self) -> (Option<ReportFormat>, Option<&std::path::Path>) {
        match self {
            Self::Start(of) | Self::Status(of) | Self::Stop(of) | Self::Restart(of) => {
                (of.format, of.endpoint.as_deref())
            }
            Self::Install(of)
            | Self::Enable(of)
            | Self::Disable(of)
            | Self::Uninstall(Removed { of, .. }) => (of.format, None),
        }
    }
}

/// `search --type`.
#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum KindArg {
    Table,
    View,
    Column,
}

impl From<KindArg> for tabletist_access::search::Kind {
    fn from(kind: KindArg) -> Self {
        match kind {
            KindArg::Table => Self::Table,
            KindArg::View => Self::View,
            KindArg::Column => Self::Column,
        }
    }
}

/// What a command that reads one connection takes for a person to find its
/// call in Tabletist.
#[derive(Debug, Clone, Default, Args)]
pub struct TrackingArgs {
    /// Keep the call under this label in Tabletist's activity log, with the investigation's other calls.
    ///
    /// 1 to 64 ASCII letters, digits, `.`, `_` and `-`, a letter or a digit
    /// first. Each command is a call of its own; give the same label to
    /// those that belong together. It opens nothing, and no command reads
    /// it back.
    // Read by `dispatch::checked`: clap's words for a value it refuses
    // repeat it.
    #[arg(long, value_name = "LABEL", allow_hyphen_values = true)]
    pub investigation: Option<String>,
    /// Say the call's reference, by which the person finds it in Tabletist's activity log.
    ///
    /// The JSON answer's `call` has it, and JSON Lines' last line of
    /// `query` and `run`; otherwise a line on stderr. It is no key: it
    /// opens nothing, and no command reads it back. A `run` refused before
    /// its query is run has none.
    #[arg(long)]
    pub reference: bool,
}

impl TrackingArgs {
    /// Whether either was given.
    pub fn given(&self) -> bool {
        self.reference || self.investigation.is_some()
    }
}

/// What every command that reads takes.
#[derive(Debug, Args)]
pub struct Common {
    /// How to write the answer. Default: table on a terminal, json otherwise.
    #[arg(long, value_enum)]
    pub format: Option<FormatArg>,
    /// Write smaller JSON on one line, saying each thing once. Implies --format json.
    ///
    /// An answer's rows have `columns`, `types` and `kinds` as lists in the
    /// columns' order, and in `masked`, where one is masked, their places from
    /// 0. A description leaves out a column's `nullable` and an index's
    /// `unique` where they are false. The row count and the time taken are
    /// left out; every value is the full form's. `compact` is the form's
    /// version.
    #[arg(long)]
    pub compact: bool,
    /// The folder of the app's socket and key, for tests.
    #[arg(long, hide = true)]
    pub endpoint: Option<PathBuf>,
}

/// `--format`.
#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum FormatArg {
    Table,
    Json,
    Jsonl,
    Csv,
}

/// `doctor`'s `--format`: a report is one object, or lines for a person.
#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum ReportFormat {
    Table,
    Json,
}

impl From<ReportFormat> for crate::front::Format {
    fn from(format: ReportFormat) -> Self {
        match format {
            ReportFormat::Table => Self::Table,
            ReportFormat::Json => Self::Json,
        }
    }
}

impl From<FormatArg> for crate::front::Format {
    fn from(format: FormatArg) -> Self {
        match format {
            FormatArg::Table => Self::Table,
            FormatArg::Json => Self::Json,
            FormatArg::Jsonl => Self::Jsonl,
            FormatArg::Csv => Self::Csv,
        }
    }
}

/// `--timeout`: whole or fractional seconds, more than none, as
/// milliseconds.
pub fn parse_seconds(text: &str) -> Result<u64, String> {
    let seconds: f64 = text
        .trim()
        .parse()
        .map_err(|_| format!("not a number of seconds: {text:?}"))?;
    if !seconds.is_finite() || seconds <= 0.0 {
        return Err("the timeout is more than 0 seconds".into());
    }
    let millis = (seconds * 1_000.0).ceil();
    Ok(if millis >= u64::MAX as f64 {
        u64::MAX
    } else {
        millis as u64
    })
}

/// The commands whose arguments may hold what is the caller's to keep: a
/// value of `run`, a proposal's JSON or reason given where `propose` takes
/// none, an id followed by anything to `proposal`, a Redis key or a
/// pattern. Clap's words for their mistakes repeat the argument; theirs
/// are said redacted.
pub const KEEPING: [&str; 6] = ["run", "propose", "proposal", "keys", "inspect", "ttl"];

/// Which of [`KEEPING`] `arguments` may ask for: see [`asks_for`].
pub fn keeps_values(cli: &clap::Command, arguments: &[std::ffi::OsString]) -> Option<&'static str> {
    KEEPING
        .into_iter()
        .find(|command| asks_for(cli, arguments, command))
}

/// Whether `arguments` may ask for `tabletist run`: see [`asks_for`].
pub fn runs(cli: &clap::Command, arguments: &[std::ffi::OsString]) -> bool {
    asks_for(cli, arguments, "run")
}

/// Whether `arguments` may ask for `tabletist {name}`: its name is the
/// first word that is neither an option nor the value of one
/// (`--demo-shot shot.png run …`). Past an option clap does not know,
/// whose value it cannot tell, any later `name` counts: a value is never
/// said for a command that was not one.
pub fn asks_for(cli: &clap::Command, arguments: &[std::ffi::OsString], name: &str) -> bool {
    let command = cli;
    let takes_value = |name: &str| {
        command
            .get_arguments()
            .find(|argument| {
                argument.get_long() == Some(name) || name.chars().eq(argument.get_short())
            })
            .map(|argument| argument.get_action().takes_values())
    };
    let mut words = arguments.iter().skip(1).map(|word| word.to_string_lossy());
    while let Some(word) = words.next() {
        if word == "--" {
            return words.next().is_some_and(|word| word == name);
        }
        let Some(option) = word.strip_prefix("--").or_else(|| word.strip_prefix('-')) else {
            return word == name;
        };
        if option.contains('=') {
            continue;
        }
        match takes_value(option) {
            Some(true) => {
                words.next();
            }
            Some(false) => {}
            None => return words.any(|word| word == name),
        }
    }
    false
}

/// What `command`, one of [`KEEPING`], says of arguments clap refused:
/// the kind of mistake alone, and where its input goes.
pub fn redacted(program: &str, kind: clap::error::ErrorKind, command: &str) -> String {
    let what = kind.as_str().unwrap_or("the arguments are not right");
    let input = match command {
        "run" => "values go in --param NAME=VALUE, --params-json or --params-stdin",
        "propose" => {
            "the proposal goes on standard input, with --json-stdin, or a statement with \
             --sql-stdin"
        }
        "keys" => "it takes a connection, and a glob with --pattern or a token with --continue",
        "inspect" | "ttl" => {
            "it takes a connection and one key's exact name, after -- where the name begins \
             with a dash"
        }
        _ => "it takes one proposal's id",
    };
    format!(
        "{program}: the arguments of `{command}` are not right: {what}. `{program} help \
         {command}` says what it takes; {input}. (invalid_arguments)"
    )
}
