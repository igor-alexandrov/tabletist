//! Command line, logging, and the native window.

pub(crate) mod help;

use std::path::PathBuf;

use clap::{ArgGroup, Args, CommandFactory, Parser, Subcommand, ValueEnum};

/// Command-line flags.
#[derive(Debug, Parser)]
#[command(
    name = "tabletist",
    version,
    about = "A native database client",
    disable_help_subcommand = true,
    after_help = help::after_help()
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<Sub>,
    /// Log at debug level.
    #[arg(long)]
    pub verbose: bool,
    /// Run with sample data in a throwaway profile.
    #[arg(long)]
    pub demo: bool,
    /// With --demo: save a screenshot of the settled window to this PNG, then quit.
    #[arg(long, requires = "demo")]
    pub demo_shot: Option<PathBuf>,
    /// With --demo: the window's inner size, as WIDTHxHEIGHT.
    #[arg(long, requires = "demo", value_parser = parse_size)]
    pub demo_size: Option<[f32; 2]>,
    /// Started by an update's helper after a restart to install it: the
    /// windows of the last quit come back, whatever the launch setting
    /// says, with their SQL editors. Every later release accepts it.
    #[arg(long, hide = true)]
    pub relaunch: bool,
}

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

/// What every command that reads takes.
#[derive(Debug, Args)]
pub struct Common {
    /// How to write the answer. Default: table on a terminal, json otherwise.
    #[arg(long, value_enum)]
    format: Option<FormatArg>,
    /// The folder of the app's socket and key, for tests.
    #[arg(long, hide = true)]
    endpoint: Option<PathBuf>,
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

impl From<ReportFormat> for crate::cli::Format {
    fn from(format: ReportFormat) -> Self {
        match format {
            ReportFormat::Table => Self::Table,
            ReportFormat::Json => Self::Json,
        }
    }
}

impl From<FormatArg> for crate::cli::Format {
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
fn parse_seconds(text: &str) -> Result<u64, String> {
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

/// The arguments, read by clap. Where those of `run`, `propose` or
/// `proposal` are wrong, what is said names the kind of mistake and none of what was typed: a word clap did
/// not expect there may be a value (`month=2026-12-01` without its
/// `--param`), and a value is the caller's to keep. Help, a version and
/// every other command's mistakes are clap's own words.
pub fn parse(arguments: &[std::ffi::OsString]) -> Cli {
    use clap::error::ErrorKind;
    let error = match Cli::try_parse_from(arguments) {
        Ok(cli) => return cli,
        Err(error) => error,
    };
    let said_by_clap = matches!(
        error.kind(),
        ErrorKind::DisplayHelp
            | ErrorKind::DisplayVersion
            | ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand
    );
    let Some(command) = keeps_values(arguments).filter(|_| !said_by_clap) else {
        error.exit();
    };
    eprintln!("{}", redacted(error.kind(), command));
    std::process::exit(i32::from(crate::cli::exit::USAGE));
}

/// The commands whose arguments may hold what is the caller's to keep: a
/// value of `run`, a proposal's JSON or reason given where `propose` takes
/// none, an id followed by anything to `proposal`. Clap's words for their
/// mistakes repeat the argument; theirs are said redacted.
const KEEPING: [&str; 3] = ["run", "propose", "proposal"];

/// Which of [`KEEPING`] `arguments` may ask for: see [`asks_for`].
fn keeps_values(arguments: &[std::ffi::OsString]) -> Option<&'static str> {
    KEEPING
        .into_iter()
        .find(|command| asks_for(arguments, command))
}

/// Whether `arguments` may ask for `tabletist run`: see [`asks_for`].
#[cfg(test)]
fn runs(arguments: &[std::ffi::OsString]) -> bool {
    asks_for(arguments, "run")
}

/// Whether `arguments` may ask for `tabletist {name}`: its name is the
/// first word that is neither an option nor the value of one
/// (`--demo-shot shot.png run …`). Past an option clap does not know,
/// whose value it cannot tell, any later `name` counts: a value is never
/// said for a command that was not one.
fn asks_for(arguments: &[std::ffi::OsString], name: &str) -> bool {
    let command = Cli::command();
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

/// What `command`, one of `run`, `propose` and `proposal`, says of
/// arguments clap refused:
/// the kind of mistake alone, and where its input goes.
pub fn redacted(kind: clap::error::ErrorKind, command: &str) -> String {
    let what = kind.as_str().unwrap_or("the arguments are not right");
    let input = match command {
        "run" => "values go in --param NAME=VALUE, --params-json or --params-stdin",
        "propose" => {
            "the proposal goes on standard input, with --json-stdin, or a statement with \
             --sql-stdin"
        }
        _ => "it takes one proposal's id",
    };
    format!(
        "tabletist: the arguments of `{command}` are not right: {what}. `tabletist help \
         {command}` says what it takes; {input}. (invalid_arguments)"
    )
}

/// Runs a command of `tabletist`'s own, before the logger, the settings
/// and the window: none of them is needed, and stdout is the answer's.
fn command(sub: Sub) -> std::process::ExitCode {
    use crate::cli::{Invocation, Source};
    use tabletist_access::wire::Request;
    let invocation = |request: Request, common: Common| Invocation {
        request,
        format: common.format.map(Into::into),
        endpoint: common.endpoint,
        pins: crate::cli::Pins::default(),
    };
    let invocation = match sub {
        Sub::Mcp { endpoint } => {
            help::mcp_notice();
            return crate::relay::main(endpoint);
        }
        Sub::Help { command, json } => return help::main(command.as_deref(), json),
        Sub::Doctor { format, endpoint } => {
            let format = format.map(Into::into).unwrap_or_else(|| {
                use std::io::IsTerminal;
                crate::cli::Format::default_for(std::io::stdout().is_terminal())
            });
            let mut places = crate::cli::doctor::Places::discover();
            if let Some(endpoint) = endpoint {
                places.endpoint = endpoint;
            }
            return crate::cli::doctor::main(format, places);
        }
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
        Sub::Completions { shell } => {
            let mut stdout = std::io::stdout();
            clap_complete::generate(shell, &mut Cli::command(), "tabletist", &mut stdout);
            return std::process::ExitCode::SUCCESS;
        }
        Sub::Connections { common } => invocation(Request::Connections, common),
        Sub::Queries {
            connection,
            query,
            common,
        } => {
            let request = match query {
                None => Request::Queries(tabletist_access::wire::QueriesAsked { connection }),
                Some(query) => {
                    Request::Inspect(tabletist_access::wire::InspectAsked { connection, query })
                }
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
            let format = common.format.map(Into::into).unwrap_or_else(|| {
                use std::io::IsTerminal;
                crate::cli::Format::default_for(std::io::stdout().is_terminal())
            });
            // Before anything is read or asked.
            let pins = match (crate::cli::Pins {
                revision,
                publication,
            })
            .checked()
            {
                Ok(pins) => pins,
                Err(failed) => return crate::cli::failed(format, &failed),
            };
            // clap lets one of the three through, or none: no values.
            let from = match (params_json, params_stdin) {
                (Some(json), _) => crate::cli::ValuesFrom::Json(json),
                (None, true) => crate::cli::ValuesFrom::Stdin,
                (None, false) => crate::cli::ValuesFrom::Params(param),
            };
            let values = match crate::cli::values(from, &mut std::io::stdin().lock()) {
                Ok(values) => values,
                Err(failed) => return crate::cli::failed(format, &failed),
            };
            let request = Request::Run(tabletist_access::wire::RunAsked {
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
            let format = common.format.map(Into::into).unwrap_or_else(|| {
                use std::io::IsTerminal;
                crate::cli::Format::default_for(std::io::stdout().is_terminal())
            });
            let stdin = &mut std::io::stdin().lock();
            let read = match (sql_stdin, reason) {
                (true, Some(reason)) => crate::cli::sql_proposal(stdin, reason, params.as_deref()),
                // clap asks for the reason beside --sql-stdin.
                (true, None) | (false, _) => crate::cli::proposal(stdin),
            };
            let proposal = match read {
                Ok(proposal) => proposal,
                Err(failed) => return crate::cli::failed(format, &failed),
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
                (true, _) | (false, None) => {
                    Request::Guidance(tabletist_access::wire::GuidanceAsked { connection })
                }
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
            let format = common.format.map(Into::into).unwrap_or_else(|| {
                use std::io::IsTerminal;
                crate::cli::Format::default_for(std::io::stdout().is_terminal())
            });
            // clap lets exactly one of the three through.
            let source = match (sql, file, stdin) {
                (Some(sql), _, _) => Source::Text(sql),
                (None, Some(file), _) => Source::File(file),
                (None, None, _) => Source::Stdin,
            };
            let read =
                crate::cli::statement(source, &mut std::io::stdin().lock()).and_then(|sql| {
                    let params = match params {
                        Some(text) => crate::cli::params(&text)?,
                        None => Vec::new(),
                    };
                    Ok((sql, params))
                });
            let (sql, params) = match read {
                Ok(read) => read,
                Err(failed) => return crate::cli::failed(format, &failed),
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
    crate::cli::main(invocation)
}

fn parse_size(text: &str) -> Result<[f32; 2], String> {
    let (width, height) = text
        .split_once('x')
        .ok_or_else(|| format!("expected WIDTHxHEIGHT, got {text:?}"))?;
    let parse = |part: &str| {
        part.trim()
            .parse::<f32>()
            .map_err(|_| format!("not a number: {part:?}"))
    };
    Ok([parse(width)?, parse(height)?])
}

use crate::app::App;
use crate::paths::AppDirs;
use crate::settings::Settings;

/// The Wayland app-id and X11 WM class, matching the `.desktop` file so
/// Hyprland window rules and launchers find the window.
pub const APP_ID: &str = "dev.tabletist.Tabletist";

/// Runs the app, and tells the user why when it cannot start. A release
/// build on Windows has no console, and an app launched from a menu has no
/// terminal, so stderr alone would be a silent exit.
pub fn run() -> std::process::ExitCode {
    // First of all: `--apply-update <job>` makes this process an update's
    // helper, which installs it and exits. Otherwise the receipt or the
    // error an update's relaunch carries is taken out of the arguments
    // before clap reads them (`crate::update`).
    let launch = fastframe_update::intercept(&crate::update::CONFIG);
    let cli = parse(&launch.arguments);
    // Before the logger, the settings and the window: the relay writes
    // nothing but the protocol to stdout and shows no dialog, and a
    // command writes nothing but its answer.
    let cli = match cli.command {
        Some(sub) => return command(sub),
        None => cli,
    };
    match main(cli, launch) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            report_startup_error(&error);
            std::process::ExitCode::FAILURE
        }
    }
}

/// Runs `tabletist.com`, the console program beside a Windows release's
/// windowed one (`src/console.rs`): a command here, in the console it was
/// typed in, which waits for it and takes its exit code; anything else
/// opens the window, from `tabletist.exe` beside it, with the same
/// arguments. `--help` and `--version` are clap's, and print here.
pub fn run_in_console() -> std::process::ExitCode {
    let arguments: Vec<std::ffi::OsString> = std::env::args_os().collect();
    let cli = parse(&arguments);
    match cli.command {
        Some(sub) => command(sub),
        None => open_the_window(arguments.get(1..).unwrap_or_default()),
    }
}

/// The windowed program beside the console program at `console`:
/// `tabletist.exe` beside `tabletist.com`.
pub fn windowed_program(console: &std::path::Path) -> PathBuf {
    console.with_file_name(format!("tabletist{}", std::env::consts::EXE_SUFFIX))
}

/// Starts the windowed program with `arguments`, and leaves it running.
fn open_the_window(arguments: &[std::ffi::OsString]) -> std::process::ExitCode {
    use std::process::{Command, ExitCode, Stdio};
    let this = match std::env::current_exe() {
        Ok(this) => this,
        Err(error) => {
            eprintln!("tabletist: could not find where this program is: {error}");
            return ExitCode::FAILURE;
        }
    };
    let window = windowed_program(&this);
    // Never itself, which would start itself again and again.
    if window == this {
        eprintln!("tabletist: no windowed program beside {}", this.display());
        return ExitCode::FAILURE;
    }
    let started = Command::new(&window)
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    match started {
        Ok(_) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!(
                "tabletist: could not start the window from {}: {error}",
                window.display()
            );
            ExitCode::FAILURE
        }
    }
}

/// The text of the startup error dialog, with every cause in the chain.
pub fn startup_error_message(error: &anyhow::Error) -> String {
    format!("Tabletist could not start: {error:#}")
}

/// Logs the error and shows it in a native dialog. rfd's message dialog
/// needs no running event loop, so it works after eframe gave up.
fn report_startup_error(error: &anyhow::Error) {
    let message = startup_error_message(error);
    // The logger prints to stderr too; before it is up, print directly.
    if log::max_level() == log::LevelFilter::Off {
        eprintln!("{message}");
    } else {
        log::error!("{message}");
    }
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title("Tabletist")
        .set_description(message)
        .set_buttons(rfd::MessageButtons::Ok)
        .show();
}

pub fn main(cli: Cli, launch: fastframe_update::Launch) -> anyhow::Result<()> {
    // Demo runs use a throwaway profile: their settings, connections and
    // secrets are never the user's. Like any start they take the desktop's
    // theme and font (and, installed from a package, set up its Omarchy
    // theme as a first start does). The profile lives until the window
    // closes and is removed when `main` returns.
    let demo_root = if cli.demo {
        Some(demo_profile()?)
    } else {
        None
    };
    let dirs = match &demo_root {
        Some(root) => AppDirs::at(root.path()),
        None => AppDirs::discover(),
    };
    // Files connections: the readers DuckDB installs (Excel's) are kept in
    // the app's own folder, and a path under the home folder is shown with
    // `~`, found once here and never in a frame.
    tabletist_db::set_extension_directory(dirs.duckdb_extensions_dir());
    tabletist_db::files::set_home(dirs.home.clone());
    let mut logging = fastframe_log::Logging::new("tabletist", env!("CARGO_PKG_VERSION"))
        .filter(log_filter(cli.verbose))
        .redact(without_agents_words);
    // fastframe-log would create the log's folder itself, but with default
    // permissions; made here first, it is private to the user.
    if let Err(error) = dirs.ensure() {
        eprintln!("could not create {}: {error}", dirs.state.display());
    }
    if !cli.demo {
        logging = logging.file(dirs.log_file()).panic_log(dirs.panic_log());
    }
    logging.init()?;
    for line in rollback_lines(&launch) {
        log::error!("{line}");
    }
    let update_receipt = launch.receipt;
    // What the helper starts the next version with, but the program's
    // name.
    let launch_arguments: Vec<String> = launch
        .arguments
        .iter()
        .skip(1)
        .map(|argument| argument.to_string_lossy().into_owned())
        .collect();
    let relaunched = cli.relaunch && !cli.demo;

    let settings = Settings::load(&dirs);
    let demo = cli.demo;
    let follow_desktop = follows_desktop(&cli);
    let shot = cli.demo_shot.clone().map(Shot::new);
    eframe::run_native(
        "Tabletist",
        native_options(cli.demo_size, !demo),
        Box::new(move |cc| {
            let repaint = cc.egui_ctx.clone();
            let backend = crate::backend::Backend::start_with(
                crate::backend::Waker::new(move || repaint.request_repaint()),
                keyring_for(demo),
            );
            let mut app = match relaunched {
                true => App::relaunched(dirs, settings, backend),
                false => App::new(dirs, settings, backend),
            };
            app.launch_arguments = launch_arguments;
            app.attach(&cc.egui_ctx, follow_desktop);
            app.keep_scripts();
            // Not for a demo: its profile and its keyring are throwaway.
            if !demo {
                app.serve_agents();
            }
            if demo {
                demo_setup(&mut app);
            } else {
                // Not for a demo either: it checks only when asked.
                app.watch_updates();
            }
            // The menu bar is up by now: winit builds its own before the
            // window, and this one takes its place.
            let menu = crate::menu::Bar::attach(cc, &app, &cc.egui_ctx);
            if menu.is_none() && crate::menu::Platform::current().is_some() {
                log::warn!("the menu bar could not be attached");
            }
            Ok(Box::new(Window {
                app,
                shot,
                demo,
                update_receipt,
                #[cfg(target_os = "macos")]
                title_bar: None,
                menu,
            }))
        }),
    )
    .map_err(|error| anyhow::anyhow!("could not open the window: {error}"))
}

/// Whether the window takes the desktop's theme and font: a demo does, to
/// show the app as it looks there, but a demo's screenshot does not, so the
/// picture does not change with them. It still takes the system's light or
/// dark, as every start does.
fn follows_desktop(cli: &Cli) -> bool {
    cli.demo_shot.is_none()
}

/// The keyring for saved passwords. Demo runs keep secrets in memory, so a
/// throwaway profile never reads or writes the user's OS keyring.
fn keyring_for(demo: bool) -> crate::secrets::Keyring {
    if demo {
        crate::secrets::Keyring::memory()
    } else {
        crate::secrets::Keyring::native()
    }
}

/// A fresh directory under the system temp dir for a demo profile. The name
/// is random and the directory is created exclusively (0700 on Unix), so a
/// directory someone else prepared in a shared temp dir is never reused. It
/// is removed when dropped.
fn demo_profile() -> anyhow::Result<tempfile::TempDir> {
    let mut builder = tempfile::Builder::new();
    builder.prefix("tabletist-demo-");
    #[cfg(unix)]
    builder.permissions(std::os::unix::fs::PermissionsExt::from_mode(0o700));
    Ok(builder.tempdir()?)
}

/// Fills a demo profile: the shared SQLite fixture as a saved "Demo"
/// connection, connected in the first tab with the users table open.
pub fn demo_setup(app: &mut App) {
    let path = app.dirs.state.join("demo.sqlite");
    if let Err(error) = std::fs::create_dir_all(&app.dirs.state) {
        log::error!("could not create the demo profile: {error}");
        return;
    }
    if !path.exists()
        && let Err(error) = tabletist_db::fixtures::write_sqlite_demo(&path)
    {
        log::error!("could not write the demo database: {error}");
        return;
    }
    let saved = crate::connections::SavedConnection {
        id: crate::connections::ConnectionId::new(),
        name: "Demo".into(),
        group: None,
        environment: crate::env::Environment::Dev,
        read_only: None,
        password: crate::connections::PasswordMode::None,
        ssh_secret: crate::connections::PasswordMode::None,
        password_command: Vec::new(),
        spec: tabletist_db::ConnectSpec::sqlite(&path),
        agents: Default::default(),
    };
    let conn = saved.id.clone();
    app.connections.upsert(saved);
    let tab = app.active_tab_id();
    app.apply(crate::model::Action::Connect { tab, conn });
    if let Some(workspace) = app.workspace_mut(tab) {
        workspace.pending_open = Some((
            tabletist_db::ObjectRef::new("main", "users"),
            tabletist_db::ObjectKind::Table,
        ));
    }
}

pub fn native_options(size: Option<[f32; 2]>, persist: bool) -> eframe::NativeOptions {
    let viewport = egui::ViewportBuilder::default()
        .with_title("Tabletist")
        .with_app_id(APP_ID)
        .with_inner_size(size.unwrap_or([1280.0, 800.0]))
        .with_min_inner_size([720.0, 480.0]);
    // The window, taskbar and Dock icon. macOS gets the plate on Apple's icon
    // grid, the same art as the bundle's .icns: eframe hands this icon to
    // setApplicationIconImage, and a binary run outside Tabletist.app (cargo
    // run) has no .icns, so without it the Dock shows the generic "exec" icon.
    let png: &[u8] = if cfg!(target_os = "macos") {
        include_bytes!("../packaging/macos/icon-1024.png")
    } else {
        include_bytes!("../assets/icon/tabletist-256.png")
    };
    let viewport = match eframe::icon_data::from_png_bytes(png) {
        Ok(icon) => viewport.with_icon(icon),
        Err(error) => {
            log::warn!("could not load the window icon: {error}");
            viewport
        }
    };
    // macOS: no separate title strip. The connection bar sits in the title
    // bar next to the window buttons, as Safari's tabs do.
    let viewport = if cfg!(target_os = "macos") {
        viewport
            .with_fullsize_content_view(true)
            .with_titlebar_shown(false)
            .with_title_shown(false)
    } else {
        viewport
    };
    eframe::NativeOptions {
        viewport,
        persist_window: persist,
        ..Default::default()
    }
}

/// A pending --demo-shot: when to take it and where to write it.
struct Shot {
    path: PathBuf,
    due: std::time::Instant,
    asked: bool,
    /// The frame read back, put here by egui's screenshot callback.
    taken: std::sync::Arc<std::sync::Mutex<Option<std::sync::Arc<egui::ColorImage>>>>,
}

impl Shot {
    fn new(path: PathBuf) -> Self {
        Self {
            path,
            // Enough frames for fonts, icons and (later) demo queries to land.
            due: std::time::Instant::now() + std::time::Duration::from_millis(1500),
            asked: false,
            taken: Default::default(),
        }
    }
}

struct Window {
    app: App,
    shot: Option<Shot>,
    demo: bool,
    /// Set when an update's helper started this version. Confirmed once
    /// the first frame is painted: until then the helper stands ready to
    /// put the previous version back.
    update_receipt: Option<fastframe_update::Receipt>,
    /// macOS: the window whose unified title bar the tabs share, once it
    /// exists.
    #[cfg(target_os = "macos")]
    title_bar: Option<crate::macos::UnifiedTitleBar>,
    /// The menu bar, where the platform has one.
    menu: Option<crate::menu::Bar>,
}

impl Window {
    fn drive_shot(&mut self, ctx: &egui::Context) {
        let Some(shot) = self.shot.as_mut() else {
            return;
        };
        ctx.request_repaint();
        if !shot.asked && std::time::Instant::now() >= shot.due {
            let taken = shot.taken.clone();
            ctx.request_screenshot(move |image| {
                *taken
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(image);
            });
            shot.asked = true;
        }
        let taken = shot
            .taken
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        let Some(image) = taken else {
            return;
        };
        let [width, height] = image.resolution().map(|side| side as u32);
        let pixels: Vec<u8> = image
            .pixels()
            .iter()
            .flat_map(|pixel| pixel.to_srgba_unmultiplied())
            .collect();
        match ::image::RgbaImage::from_raw(width, height, pixels) {
            Some(buffer) => match buffer.save(&shot.path) {
                Ok(()) => log::info!("wrote {width}x{height} to {}", shot.path.display()),
                Err(error) => log::error!("could not write {}: {error}", shot.path.display()),
            },
            None => log::error!("the frame buffer did not match {width}x{height}"),
        }
        self.shot = None;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}

impl eframe::App for Window {
    fn persist_egui_memory(&self) -> bool {
        !self.demo
    }

    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw: &mut egui::RawInput) {
        // Before the frame's `logic`: a key a menu took goes back into
        // this frame's input.
        if let Some(menu) = &mut self.menu {
            menu.input(raw, &self.app);
        }
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let clicks = self
            .menu
            .as_mut()
            .map(crate::menu::Bar::clicks)
            .unwrap_or_default();
        for item in clicks {
            match crate::menu::window_command(item) {
                Some(command) => {
                    ctx.send_viewport_cmd(command);
                    // A paste lands in the next frame's input.
                    ctx.request_repaint();
                }
                None => self.app.choose(item),
            }
        }
        self.app.logic(ctx);
        self.drive_shot(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // What is open, for the next launch.
        self.app.save_session();
        // And the SQL editors, with what was typed since the last write.
        self.app.save_scripts();
        // And them for the copy that starts, where the quit installs an
        // update.
        self.app.save_relaunch();
        // Connections and known hosts saved just before quitting still land,
        // and the library, descriptions and approvals being written, with
        // what approvals waited behind them.
        self.app.flush_at_exit(std::time::Duration::from_secs(5));
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        #[cfg(target_os = "macos")]
        {
            if self.title_bar.is_none() {
                self.title_bar = crate::macos::UnifiedTitleBar::attach();
            }
            if let Some(title_bar) = &self.title_bar {
                self.app.titlebar = title_bar.measure();
            }
        }
        self.app.frame_ui(ui);
        // The first frame is painted, and the window shown, before the
        // second runs: then tell the update's helper this version started,
        // so it keeps it. Off the interface thread, as the receipt asks.
        if self.update_receipt.is_some() && ui.ctx().cumulative_frame_nr() == 0 {
            ui.ctx().request_repaint();
        } else if let Some(receipt) = self.update_receipt.take() {
            std::thread::spawn(move || {
                if let Err(error) = receipt.acknowledge() {
                    log::error!("could not confirm the update: {error:#}");
                }
            });
        }
        #[cfg(target_os = "macos")]
        if let Some(title_bar) = &self.title_bar {
            let zoom = ui.ctx().zoom_factor();
            title_bar.place_buttons(crate::ui::window_buttons_line(&self.app, zoom) * zoom);
        }
        // After the frame's actions (`frame_ui` applies them): what is
        // enabled now, and the keys if the keymap or the look changed.
        if let Some(menu) = &mut self.menu {
            menu.sync(&self.app);
        }
    }
}

/// What the log says when the helper put the previous version back: this
/// one. The next run shows the message in the window; until then the log
/// has it, with the step that failed and why, which only the log keeps. A
/// helper older than fastframe 0.15.5 sends the message alone.
fn rollback_lines(launch: &fastframe_update::Launch) -> Vec<String> {
    let message = launch.error.iter().cloned();
    let failure = launch
        .failure
        .iter()
        .map(|failure| format!("the update failed: {failure}"));
    message.chain(failure).collect()
}

/// What the app's log takes, at its usual level and at `--verbose`.
///
/// Never a line of the MCP server's SDK (`rmcp`, and `tracing`, which
/// writes lines of its own for the SDK's spans), of `sqlparser`, which
/// reads an agent's statement, or of `tokio_postgres`, which writes the
/// statement it runs and its values at debug, and a server's notice at
/// info: they write what a client sent, or what its statement made the
/// server say, and `tabletist.log` holds none of that (`AGENTS.md`). `RUST_LOG`, where it is set, takes the filter's
/// place as a whole: [`without_agents_words`] is what holds then.
fn log_filter(verbose: bool) -> &'static str {
    match verbose {
        true => {
            "info,tabletist=debug,tabletist_db=debug,rmcp=off,tracing=off,sqlparser=off,tokio_postgres=off"
        }
        false => "warn,tabletist=info,rmcp=off,tracing=off,sqlparser=off,tokio_postgres=off",
    }
}

/// The crates whose lines can hold what an agent sent. `mysql_async`
/// writes no line of its own: its spans are behind a feature that is not
/// built.
const AGENTS_WORDS: [&str; 4] = ["rmcp", "tracing", "sqlparser", "tokio_postgres"];

/// A line of one of [`AGENTS_WORDS`] without its words, for when a
/// `RUST_LOG` lets it through: that the line was there, and nothing of it.
fn without_agents_words(
    record: &log::Record<'_>,
    _message: &str,
) -> Option<std::borrow::Cow<'static, str>> {
    let target = record.target();
    let theirs = AGENTS_WORDS
        .iter()
        .any(|crate_name| target == *crate_name || target.starts_with(&format!("{crate_name}::")));
    theirs.then_some(std::borrow::Cow::Borrowed(
        "(a line left out: it can hold what an agent sent)",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_is_found_past_options_and_their_values() {
        let runs = |words: &[&str]| {
            let arguments: Vec<std::ffi::OsString> = std::iter::once("tabletist")
                .chain(words.iter().copied())
                .map(Into::into)
                .collect();
            super::runs(&arguments)
        };
        assert!(runs(&["run", "Shop", "q"]));
        // The value of an option before it is not the command.
        assert!(runs(&[
            "--demo-shot",
            "shot.png",
            "run",
            "Shop",
            "q",
            "m=x"
        ]));
        assert!(runs(&["--demo", "--demo-size", "800x600", "run", "Shop"]));
        assert!(runs(&["--demo-shot=shot.png", "--verbose", "run", "Shop"]));
        assert!(runs(&["--", "run", "Shop"]));
        // An option clap does not know: a later `run` counts.
        assert!(runs(&["--bogus", "x", "run", "Shop", "m=x"]));
        assert!(runs(&["-z", "run"]));
        // Not a run: another command, or `run` as an option's value.
        assert!(!runs(&["tables", "run"]));
        assert!(!runs(&["--demo-shot", "run", "tables", "Shop"]));
        assert!(!runs(&["--verbose"]));
        assert!(!runs(&[]));
    }

    /// A proposal's JSON, its reason, or anything after an id, given where
    /// `propose` or `proposal` takes none, is never said back: their
    /// mistakes are said as `run`'s are, by kind.
    #[test]
    fn a_proposal_s_mistaken_arguments_are_said_without_them() {
        use clap::Parser as _;
        let words = |words: &[&str]| -> Vec<std::ffi::OsString> {
            std::iter::once("tabletist")
                .chain(words.iter().copied())
                .map(Into::into)
                .collect()
        };
        let secret = r#"{"reason": "zzsecret", "changes": []}"#;
        for (asked, command) in [
            (
                words(&["propose", "Shop", secret, "--json-stdin"]),
                "propose",
            ),
            (
                words(&["propose", "Shop", "--sql-stdin", "--reasn", "zzsecret"]),
                "propose",
            ),
            (words(&["proposal", "pr_1", "zzsecret"]), "proposal"),
            (
                words(&["--verbose", "proposal", "pr_1", "zzsecret"]),
                "proposal",
            ),
            (words(&["run", "Shop", "q", "zzsecret"]), "run"),
        ] {
            let refused = super::Cli::try_parse_from(&asked).unwrap_err();
            assert_eq!(super::keeps_values(&asked), Some(command), "{asked:?}");
            let said = super::redacted(refused.kind(), command);
            assert!(!said.contains("zzsecret"), "{said}");
            assert!(
                said.contains(&format!("`tabletist help {command}`")),
                "{said}"
            );
            assert!(said.ends_with("(invalid_arguments)"), "{said}");
        }
        assert_eq!(super::keeps_values(&words(&["tables", "propose"])), None);
        assert_eq!(super::keeps_values(&words(&["connections", "x"])), None);
    }

    #[test]
    fn the_console_program_opens_the_window_from_the_program_beside_it() {
        let suffix = std::env::consts::EXE_SUFFIX;
        let folder = std::path::Path::new("Programs").join("Tabletist");
        assert_eq!(
            super::windowed_program(&folder.join("tabletist.com")),
            folder.join(format!("tabletist{suffix}"))
        );
        assert_eq!(
            super::windowed_program(&folder.join(format!("tabletist-console{suffix}"))),
            folder.join(format!("tabletist{suffix}"))
        );
    }

    #[test]
    fn a_rollback_logs_its_message_and_the_step_that_failed() {
        let launch = |error: Option<&str>, failure: Option<&str>| fastframe_update::Launch {
            arguments: Vec::new(),
            receipt: None,
            error: error.map(str::to_owned),
            failure: failure.map(str::to_owned),
        };
        let restored = "The update did not finish, so nothing changed. Restart to try again.";
        assert_eq!(
            rollback_lines(&launch(
                Some(restored),
                Some("the new version did not start within a minute")
            )),
            [
                restored.to_owned(),
                "the update failed: the new version did not start within a minute".to_owned(),
            ]
        );
        // A helper older than fastframe 0.15.5 sends the message alone.
        assert_eq!(rollback_lines(&launch(Some(restored), None)), [restored]);
        // A start no helper made logs nothing about updates.
        assert!(rollback_lines(&launch(None, None)).is_empty());
    }

    #[test]
    fn a_line_that_can_hold_an_agents_words_is_written_without_them() {
        let line = |target: &str| {
            let record = log::Record::builder()
                .target(target)
                .level(log::Level::Debug)
                .args(format_args!("received request SELECT email FROM customers"))
                .build();
            without_agents_words(&record, "received request SELECT email FROM customers")
        };
        for target in [
            "rmcp",
            "rmcp::service",
            "tracing::span",
            "sqlparser::parser",
            "tokio_postgres::query",
            "tokio_postgres::connection",
        ] {
            let written = line(target).expect(target);
            assert!(!written.contains("SELECT"), "{target}: {written}");
        }
        // Every other crate's line is as it was, the app's own among them.
        for target in [
            "tabletist",
            "tabletist_access::server",
            "zbus",
            "rmcpx",
            "tracingfoo",
            "tokio_postgres_rustls",
        ] {
            assert_eq!(line(target), None, "{target}");
        }
    }

    #[test]
    fn the_log_takes_nothing_of_what_writes_an_agents_words() {
        for verbose in [false, true] {
            let filter = log_filter(verbose);
            for theirs in AGENTS_WORDS {
                let off = format!("{theirs}=off");
                assert!(filter.split(',').any(|said| said == off), "{filter}");
            }
            // And the app's own crates are as they were.
            assert!(filter.contains("tabletist="), "{filter}");
        }
    }

    #[test]
    fn demo_mode_never_uses_the_os_keyring() {
        assert!(!keyring_for(true).is_native());
        assert!(keyring_for(false).is_native());
    }

    #[test]
    fn the_demo_follows_the_desktop_and_its_screenshot_does_not() {
        let follows = |args: &[&str]| {
            follows_desktop(&Cli::try_parse_from([&["tabletist"], args].concat()).unwrap())
        };
        assert!(follows(&[]));
        assert!(follows(&["--demo"]));
        assert!(follows(&["--demo", "--demo-size", "1200x750"]));
        assert!(!follows(&["--demo", "--demo-shot", "demo.png"]));
    }

    #[test]
    fn each_demo_profile_is_fresh_private_and_removed_afterwards() {
        let first = demo_profile().unwrap();
        let second = demo_profile().unwrap();
        assert_ne!(first.path(), second.path());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(first.path())
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o700);
        }
        let path = first.path().to_path_buf();
        drop(first);
        assert!(!path.exists());
    }

    #[test]
    fn sizes_parse_as_width_by_height() {
        assert_eq!(parse_size("1280x800"), Ok([1280.0, 800.0]));
        assert!(parse_size("1280").is_err());
        assert!(parse_size("wide x 800").is_err());
    }

    #[test]
    fn a_startup_error_names_the_app_and_every_cause() {
        let error =
            anyhow::anyhow!("no suitable adapter found").context("could not open the window");
        assert_eq!(
            startup_error_message(&error),
            "Tabletist could not start: could not open the window: no suitable adapter found"
        );
    }

    #[test]
    fn native_options_carry_the_app_id_and_size() {
        let options = native_options(Some([900.0, 600.0]), false);
        assert_eq!(options.viewport.app_id.as_deref(), Some(APP_ID));
        assert_eq!(options.viewport.inner_size, Some(egui::vec2(900.0, 600.0)));
        assert!(!options.persist_window);
    }

    #[test]
    fn the_desktop_file_names_the_app_id() {
        let desktop = include_str!("../packaging/linux/dev.tabletist.Tabletist.desktop");
        assert!(desktop.contains("StartupWMClass=dev.tabletist.Tabletist"));
        assert!(desktop.contains("Exec=tabletist"));
    }

    #[test]
    fn the_macos_icon_sits_on_apples_icon_grid() {
        // Apple's template centres an 824 px plate in the 1024 px canvas; a
        // plate that fills the canvas looks too big in the Dock and Finder.
        let icon = image::load_from_memory(include_bytes!("../packaging/macos/icon-1024.png"))
            .expect("the icon is a PNG")
            .to_rgba8();
        assert_eq!(icon.dimensions(), (1024, 1024));
        // The opaque plate's bounds; the shadow around it is translucent.
        let (left, right, top, bottom) = icon
            .enumerate_pixels()
            .filter(|(_, _, pixel)| pixel[3] == 255)
            .fold((u32::MAX, 0, u32::MAX, 0), |(l, r, t, b), (x, y, _)| {
                (l.min(x), r.max(x), t.min(y), b.max(y))
            });
        for (edge, value, expected) in [
            ("left", left, 100),
            ("right", right, 923),
            ("top", top, 100),
            ("bottom", bottom, 923),
        ] {
            assert!(
                value.abs_diff(expected) <= 2,
                "the plate's {edge} edge is at {value}, not {expected}"
            );
        }
    }

    #[test]
    fn demo_mode_browses_the_fixture_end_to_end_at_every_size() {
        use crate::testing::Harness;
        for size in [
            egui::vec2(720.0, 480.0),
            egui::vec2(1280.0, 800.0),
            egui::vec2(2560.0, 1440.0),
        ] {
            let backend = crate::backend::Backend::start_with(
                crate::backend::Waker::default(),
                keyring_for(true),
            );
            let mut harness = Harness::with_backend(size, backend);
            demo_setup(&mut harness.app);
            let loaded = harness.run_until(std::time::Duration::from_secs(20), |app| {
                app.workspace(app.active_tab_id())
                    .and_then(|workspace| workspace.active_object_tab())
                    .and_then(|object| object.page())
                    .is_some_and(|page| page.rows.len() == 5)
            });
            assert!(loaded, "the demo users table loads at {size:?}");
            assert!(harness.has("users tab"));
            assert!(harness.has("email"));
            assert!(harness.has("Rows 1–5 of 5"));
            harness.click("Row 3");
            assert!(harness.has("Copy email"));
            harness.click("Structure");
            assert!(
                harness.run_until(std::time::Duration::from_secs(10), |app| {
                    app.workspace(app.active_tab_id())
                        .and_then(|workspace| workspace.active_object_tab())
                        .is_some_and(|object| object.structure.value.is_some())
                })
            );
            assert!(harness.has("users_name_idx"));
        }
    }

    #[test]
    fn a_session_closed_while_idle_connects_again_for_the_next_fetch() {
        use crate::testing::Harness;
        let backend = crate::backend::Backend::start_with(
            crate::backend::Waker::default(),
            keyring_for(true),
        );
        let mut harness = Harness::with_backend(egui::vec2(1280.0, 800.0), backend);
        demo_setup(&mut harness.app);
        let rows = |app: &crate::app::App| {
            app.workspace(app.active_tab_id())
                .and_then(|workspace| workspace.active_object_tab())
                .and_then(|object| object.page())
                .map(|page| page.rows.len())
        };
        let wait = std::time::Duration::from_secs(20);
        // And nothing else waited for: a session still asked for the
        // structure or the sidebar's lists is in use, and not closed.
        let settled = |app: &crate::app::App| {
            rows(app) == Some(5)
                && app
                    .workspace(app.active_tab_id())
                    .is_some_and(|workspace| !workspace.waits())
        };
        assert!(harness.run_until(wait, settled));
        let tab = harness.app.active_tab_id();
        let old = harness.app.workspace(tab).unwrap().session;
        let later = std::time::Instant::now() + std::time::Duration::from_secs(31 * 60);
        harness.app.close_idle(later);
        assert!(matches!(
            harness.app.workspace(tab).unwrap().status,
            crate::model::SessionStatus::Idle
        ));
        harness.app.apply(crate::model::Action::Refresh(tab));
        let answered = harness.run_until(wait, |app| {
            let workspace = app.workspace(tab).unwrap();
            matches!(workspace.status, crate::model::SessionStatus::Connected)
                && workspace.session != old
                && workspace
                    .active_object_tab()
                    .is_some_and(|object| !object.rows.is_loading() && object.rows.error.is_none())
        });
        assert!(answered, "the new session answers the fetch");
        assert_eq!(rows(&harness.app), Some(5));
    }

    #[test]
    fn the_desktop_entry_matches_the_app_id() {
        let entry = include_str!("../packaging/linux/dev.tabletist.Tabletist.desktop");
        assert!(entry.contains(&format!("StartupWMClass={APP_ID}")));
        assert!(entry.contains(&format!("Icon={APP_ID}")));
        assert!(entry.contains("Exec=tabletist"));
    }

    #[test]
    fn the_window_has_the_app_icon() {
        let options = native_options(None, false);
        let icon = options.viewport.icon.expect("an icon");
        // macOS gets the plate on Apple's icon grid, like the .icns.
        let size = if cfg!(target_os = "macos") { 1024 } else { 256 };
        assert_eq!((icon.width, icon.height), (size, size));
    }
}
