//! `tabletist help [command] [--json]`, and the help's words that are not
//! one argument's: the examples, the exit codes, and that `tabletist mcp`
//! is deprecated.
//!
//! The JSON is made from clap's own definitions (the program's `Cli`), so there
//! is no second list of the commands to keep in step: a command's
//! arguments, options, values, defaults and the groups of which one may be
//! given come from what clap parses, and its examples from its help's
//! `Examples:` lines.

use std::process::ExitCode;

use serde_json::{Value as Json, json};

/// The version of the JSON's shape. A key taken away, or changed in
/// meaning, is a new version; a key added is not.
pub const SCHEMA_VERSION: u32 = 1;

/// What `tabletist mcp --help` says.
pub const MCP_DEPRECATED: &str = "[deprecated] Connect an MCP agent to the running Tabletist, \
over stdin and stdout.

Tabletist MCP is deprecated. Use the Tabletist command line (tabletist connections, \
search, describe, query) for new integrations. Existing MCP integrations continue to work, \
with the same access and the same log.";

/// What `tabletist mcp` writes to stderr as it starts: never to stdout,
/// which is the protocol's.
pub const MCP_NOTICE: &str = "Tabletist MCP is deprecated. Use the Tabletist command line for \
new integrations. Existing MCP integrations continue to work.";

pub const SEARCH_EXAMPLES: &str = "Examples:
  tabletist search \"Bookshop · production\" customer
  tabletist search \"Bookshop · production\" email --type column --format json
  tabletist search \"Bookshop · production\" order --schema sales --limit 20
  tabletist search \"Bookshop · production\" revenue --descriptions --format json";

pub const DESCRIBE_EXAMPLES: &str = "Examples:
  tabletist describe \"Bookshop · production\" orders
  tabletist describe \"Bookshop · production\" sales.orders --format json
  tabletist describe \"Bookshop · production\" orders --compact
  tabletist describe \"Bookshop · production\" --guidance --format json";

pub const QUERY_EXAMPLES: &str = "Examples:
  tabletist query Bookshop 'SELECT count(*) FROM orders'
  tabletist query Bookshop 'SELECT * FROM orders WHERE id = $1' --params '[42]'
  tabletist query Events 'SELECT count() FROM views WHERE id = {p1:UInt64}' --params '[42]'
  tabletist query Bookshop --file report.sql --format csv
  echo 'SELECT 1' | tabletist query Bookshop --stdin
  tabletist query Bookshop 'SELECT count(*) FROM orders' --compact --investigation refund-check --reference";

pub const QUERIES_EXAMPLES: &str = "Examples:
  tabletist queries \"Bookshop · dev\"
  tabletist queries \"Bookshop · dev\" monthly_revenue --format json";

pub const RUN_EXAMPLES: &str = "It inspects the query first, and runs the publication it is \
told: with --publication, only if that is the one in force. To run exactly what you read, pin \
the publication token `tabletist queries` gave. --revision checks the number too, and only \
beside --publication: a number alone can come to name another publication after the \
approvals are lost or restored. A --param value is text, read as \
its parameter's type; JSON gives each value its own type, and null only there. A decimal is a \
JSON string, refused where its engine would lose significant digits of it. Values keep out of the process list and the shell's history with --params-stdin, \
read from a file or from a program whose own command line does not hold them: `echo` with \
the values in it keeps nothing out.

Examples:
  tabletist run \"Bookshop · dev\" monthly_revenue --param month=2026-12-01
  tabletist run \"Bookshop · dev\" monthly_revenue --params-json '{\"month\": \"2026-12-01\"}' --format json
  tabletist run \"Bookshop · dev\" monthly_revenue --params-stdin --publication pub_7Qx2mT9a < month.json
  tabletist run \"Bookshop · dev\" monthly_revenue --param month=2026-12-01 --investigation refund-check --reference";

pub const PROPOSE_EXAMPLES: &str = "A proposal changes one table: keyed changes (up to 100 \
inserts, updates and deletes, each row named by its primary key; an insert names every \
column), or one INSERT … VALUES, UPDATE … SET … WHERE or DELETE … WHERE whose values are \
placeholders ($1, $2 on PostgreSQL; ? on MySQL, MariaDB and SQLite) or NULL. Tabletist reads \
the rows as they are now and keeps the proposal for the person, who approves or rejects it in \
the app: nothing is written before that, and no command approves it. The statement itself \
never runs: the rows it finds are written one by one, by their keys. Only a table the \
connection lets programs propose each operation on, with an integer key, can be proposed; \
values are written to and compared with integer and text columns. `tabletist proposal ID` \
says where it stands later. --params puts the values in the process list; a JSON proposal \
read with --json-stdin keeps them out of it. Proposals as JSON:

  {\"reason\": \"Clear the phone of closed orders\",
   \"changes\": [{\"op\": \"update\", \"table\": \"orders\",
                \"key\": {\"id\": 12}, \"set\": {\"phone\": null}},
               {\"op\": \"update\", \"table\": \"orders\",
                \"key\": {\"id\": 4}, \"set\": {\"phone\": null}}]}

  {\"reason\": \"Drop the phones of a customer's early orders\",
   \"sql\": \"UPDATE orders SET phone = NULL WHERE customer_id = ? AND id < ?\",
   \"params\": [5, 12]}

Examples:
  tabletist propose \"Bookshop · dev\" --json-stdin < proposal.json
  tabletist propose \"Bookshop · dev\" --sql-stdin --reason \"Drop early phones\" --params '[5, 12]' < change.sql
  tabletist proposal prop_0123456789abcdef0123456789abcdef --format json";

pub const KEYS_EXAMPLES: &str = "A page can hold no key and still not be the last: go on \
while there is a continuation. Each continuation gives one page, within 5 minutes, and keeps \
the pattern the listing began with. Keys come in no order, a key that is written meanwhile \
may be left out, and one may come on two pages. `tabletist capabilities` lists the prefixes \
you may read under; a pattern only narrows them.

Examples:
  tabletist keys \"Bookshop cache · dev\"
  tabletist keys \"Bookshop cache · dev\" --pattern 'session:*' --limit 50 --format json
  tabletist keys \"Bookshop cache · dev\" --continue scan_0123456789abcdef0123456789abcdef --format json";

pub const INSPECT_EXAMPLES: &str = "It shows a Redis key; `tabletist queries` shows a \
published query. A key that is not there is an answer, not a failure: its state is missing.

Examples:
  tabletist inspect \"Bookshop cache · dev\" cart:9
  tabletist inspect \"Bookshop cache · dev\" /wA6MQ== --base64 --format json";

pub const TTL_EXAMPLES: &str = "The state is expiring, with the milliseconds left in ttl_ms, \
persistent, or missing.

Examples:
  tabletist ttl \"Bookshop cache · dev\" session:123
  tabletist ttl \"Bookshop cache · dev\" session:123 --format json";

pub const DOCTOR_AFTER: &str = "It opens no database and reads no password: it reads the \
settings and asks the running Tabletist how many connections you may use. Exit codes: 0 \
ready, 3 Tabletist unavailable (not running, or programmatic access off), 4 no connection \
open to programmatic access, 1 internal.

Examples:
  tabletist doctor
  tabletist doctor --format json";

pub const SERVE_AFTER: &str = "It stays in the foreground. `tabletist service start` runs the \
same service in the background. It serves what you approved in Tabletist and nothing more: it \
approves nothing, never asks for a password or the keyring's, and serves nothing while your \
approvals cannot be checked against the system keyring. Exit codes: 0 stopped, 3 another \
Tabletist serves already, 5 programmatic access is off, forbidden, or cannot be verified, 130 \
interrupted before it was ready.

Examples:
  tabletist serve
  tabletist serve --format json";

pub const SERVICE_AFTER: &str = "`tabletist service start` starts the service in the background, and \
`tabletist service restart` starts one that runs again. `tabletist serve` runs it in the terminal. \
Once you turned that on with `tabletist service enable`, the system starts it at login. Commands \
that ask for data never start it. A service in the background goes on after the terminal is \
closed, until it is stopped or you log out. Stopping it discards the proposals nobody has \
approved. A restart is refused, and the service goes on as it was, while a program's call is \
running, a proposal waits for approval or an approved write is under way. An open Tabletist that \
serves programs itself is never stopped. Install, enable, disable and uninstall change start at login alone: they start, stop and ask no \
service, and give no program access to anything. Exit codes: 0 done, or nothing to do; 1 the \
state could not be told, or not everything was done; 3 an open Tabletist serves, the service is \
of another version, does not answer or does not run, or the system does not say how start at \
login is set; 5 refused: programs have work in the service, programmatic access is off, forbidden \
or cannot be verified, or start at login is blocked or not Tabletist's to change; 7 not in 15 \
seconds.

Examples:
  tabletist service start
  tabletist service status --format json
  tabletist service restart
  tabletist service enable
  tabletist service disable
  tabletist service stop";

/// The program's help after its commands: what they read, and every exit
/// code, from `cli::exit::ALL`.
pub fn after_help() -> String {
    let codes: Vec<String> = crate::front::exit::ALL
        .iter()
        .map(|(code, meaning)| format!("{code} {meaning}"))
        .collect();
    format!(
        "Without a command, Tabletist opens its window. The commands read the connections you \
         open to programmatic access, through the running Tabletist, or the background service \
         `tabletist service start` starts, read-only: turn on Allow programmatic access in \
         Settings › Agents & CLI first. `tabletist mcp` is deprecated: use \
         these commands for new integrations. Exit codes: {}.",
        codes.join(", ")
    )
}

/// How a command is begun in the standalone help's examples: the program
/// with the example profile, `tabletist-cli --profile ci` or `tabletist
/// --standalone --profile ci`.
pub fn invocation(program: &str) -> String {
    match program {
        "tabletist" => "tabletist --standalone --profile ci".to_owned(),
        other => format!("{other} --profile ci"),
    }
}

/// What standalone mode says of a command, where it says other than the
/// desktop: its line in the list, the words before its examples, and its
/// examples, each after the program and its `--profile`. `None` for a
/// command it refuses.
struct Standalone {
    about: Option<&'static str>,
    notes: Option<&'static str>,
    examples: &'static [&'static str],
}

/// Why standalone mode refuses a command, or `None` where it serves it.
pub fn refused_because(command: &str) -> Option<&'static str> {
    match command {
        "mcp" => Some("MCP is served by the Tabletist app"),
        "propose" | "proposal" => Some("proposals are approved by a person in the app"),
        "keys" | "inspect" | "ttl" => Some("the Tabletist app alone serves Redis connections"),
        "serve" | "service" => {
            Some("the background service serves what a person approved in the app")
        }
        _ => None,
    }
}

/// What a profile serves, as a refusal of `command` says it.
pub fn profile_serves(command: &str) -> &'static str {
    match command {
        "keys" | "inspect" | "ttl" => "SQL databases",
        _ => "reads",
    }
}

/// Why standalone mode takes no `--investigation` and no `--reference`.
pub const TRACKING_REFUSED: &str = "--investigation and --reference are not available in \
standalone mode: they point a person to a call in the Tabletist app's activity log, and a \
profile's calls are in its own audit log, which the app does not read.";

fn standalone_words(command: &str) -> Standalone {
    let (about, notes, examples): (_, _, &[&str]) = match command {
        "connections" => (None, None, &["connections", "connections --format json"]),
        "capabilities" => (None, None, &["capabilities bookshop --format json"]),
        "schemas" => (None, None, &["schemas bookshop"]),
        "tables" => (
            None,
            None,
            &[
                "tables bookshop --schema public",
                "tables bookshop --format json",
            ],
        ),
        "describe" => (
            Some(
                "Describe a table or view: its columns, keys and indexes, and the descriptions \
                 the profile provides",
            ),
            None,
            &[
                "describe bookshop public.books",
                "describe bookshop public.books --format json",
                "describe bookshop public.books --compact",
                "describe bookshop --guidance --format json",
            ],
        ),
        "search" => (
            Some(
                "Find tables, views and columns whose names hold a piece of text, or whose \
                 descriptions in the profile do",
            ),
            None,
            &[
                "search bookshop revenue",
                "search bookshop email --type column --format json",
                "search bookshop revenue --descriptions --format json",
            ],
        ),
        "query" => (
            None,
            Some(
                "On a connection the profile serves at read access, not one it publishes queries on alone.",
            ),
            &[
                "query bookshop 'SELECT count(*) FROM orders'",
                "query bookshop 'SELECT id, total FROM orders WHERE id = $1' --params '[42]' --format json",
                "query bookshop --file report.sql --format csv",
                "query bookshop 'SELECT count(*) FROM orders' --compact",
            ],
        ),
        "queries" => (
            Some(
                "List the queries the profile publishes on a connection, or show one: its parameters, columns and revision",
            ),
            None,
            &[
                "queries shop",
                "queries bookshop monthly_revenue --format json",
            ],
        ),
        "run" => (
            None,
            Some(
                "It inspects the query first, and runs the one the profile publishes: with \
                 --publication, only if that is the one in force. To run exactly what you read, \
                 pin the token `queries` gave; --revision checks the number too, and only beside \
                 --publication. A --param value is text, read as its parameter's type; JSON gives \
                 each value its own type. --params-stdin keeps the values out of the process list.",
            ),
            &[
                "run bookshop monthly_revenue --param month=2026-12-01 --format json",
                "run shop books_by_author --param author='Mei Arakawa' --format csv",
                "run bookshop monthly_revenue --params-stdin --publication pub_7Qx2mT9a < month.json",
            ],
        ),
        "doctor" => (
            Some(
                "Check the profile, the administrator's policy, each served connection's files and \
                 the audit folder, here, and say what to do where they fail",
            ),
            Some(
                "It runs on this computer alone: it opens no database, reads no password and asks \
                 no app; a password file is opened as this user to see that it can be, and closed \
                 unread; the audit log is checked by its owners and modes, and opened by the \
                 first call. Exit codes: 0 ready, 3 the profile, the policy, a required audit folder \
                 or a served connection's files cannot be used, 4 the profile serves nothing to \
                 this user, 1 internal.",
            ),
            &["doctor", "doctor --format json"],
        ),
        "completions" => (None, None, &["completions bash"]),
        _ => (None, None, &[]),
    };
    Standalone {
        about,
        notes,
        examples,
    }
}

/// An argument's help as standalone mode says it: a command named
/// without its program (the program is the reader's), and descriptions
/// the profile provides rather than ones a person shared.
fn standalone_text(text: &str) -> String {
    let mut said = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("`tabletist ") {
        let after = &rest[at + "`tabletist ".len()..];
        said.push_str(&rest[..at]);
        // A flag stays: `tabletist --standalone` names the program.
        said.push_str(if after.starts_with('-') {
            "`tabletist "
        } else {
            "`"
        });
        rest = after;
    }
    said.push_str(rest);
    said.replace("the person shared with programs", "the profile provides")
}

/// `program` (a whole clap command, `tabletist-cli`'s or the desktop's) as
/// standalone mode serves it, for its help, its help as JSON and its
/// completions: each served command's words and examples are standalone
/// mode's, begun as `invocation` begins them; a refused one says so and
/// has no example.
pub fn standalone_command(mut program: clap::Command, invocation: &str) -> clap::Command {
    let names: Vec<String> = program
        .get_subcommands()
        .map(|sub| sub.get_name().to_owned())
        .collect();
    for name in names {
        let invocation = invocation.to_owned();
        program = program.mut_subcommand(name.clone(), move |mut sub| {
            let ids: Vec<String> = sub
                .get_arguments()
                .map(|arg| arg.get_id().as_str().to_owned())
                .collect();
            for id in ids {
                let tracking = matches!(id.as_str(), "investigation" | "reference");
                sub = sub.mut_arg(id, |arg| {
                    if tracking {
                        return arg
                            .help("Not available in standalone mode: it points to the app's activity log.")
                            .long_help(None::<&str>);
                    }
                    let help = arg.get_help().map(ToString::to_string);
                    let long = arg.get_long_help().map(ToString::to_string);
                    let arg = match help {
                        Some(help) => arg.help(standalone_text(&help)),
                        None => arg,
                    };
                    match long {
                        Some(long) => arg.long_help(standalone_text(&long)),
                        None => arg,
                    }
                });
            }
            if let Some(why) = refused_because(&name) {
                let deprecated = sub
                    .get_about()
                    .is_some_and(|about| about.to_string().starts_with("[deprecated]"));
                let about = format!(
                    "{}Not available in standalone mode: {why}.",
                    if deprecated { "[deprecated] " } else { "" }
                );
                return sub
                    .about(about.clone())
                    .long_about(about)
                    .after_help(format!(
                        "Refused in standalone mode before anything is read: not_in_standalone, \
                         exit 2. A profile serves {} alone.",
                        profile_serves(&name)
                    ))
                    .after_long_help(None::<&str>);
            }
            let words = standalone_words(&name);
            if let Some(about) = words.about {
                sub = sub.about(about).long_about(None::<&str>);
            }
            let mut after = String::new();
            if let Some(notes) = words.notes {
                after.push_str(notes);
            }
            if !words.examples.is_empty() {
                if !after.is_empty() {
                    after.push_str("\n\n");
                }
                after.push_str("Examples:");
                for example in words.examples {
                    after.push_str(&format!("\n  {invocation} {example}"));
                }
            }
            sub = if after.is_empty() {
                sub.after_help(None::<&str>)
            } else {
                sub.after_help(after)
            }
            .after_long_help(None::<&str>);
            sub
        });
    }
    program
}

/// Says once, on stderr, that `tabletist mcp` is deprecated. A stderr
/// that is closed is no reason to stop.
pub fn mcp_notice() {
    use std::io::Write;
    let _ = writeln!(std::io::stderr(), "tabletist: {MCP_NOTICE}");
}

/// Runs `help` of the program `cli` is: the help as clap writes it, or as
/// JSON.
pub fn main(cli: clap::Command, command: Option<&str>, json: bool) -> ExitCode {
    main_in(cli, command, json, false)
}

/// [`main`] for a program `standalone` mode serves (its `cli` made by
/// [`standalone_command`]): the exit codes say what they mean there.
pub fn main_in(
    mut cli: clap::Command,
    command: Option<&str>,
    json: bool,
    standalone: bool,
) -> ExitCode {
    cli.build();
    let program = cli.get_name().to_owned();
    let found = match command {
        None => Some(cli.clone()),
        Some(name) => cli
            .get_subcommands()
            .find(|sub| sub.get_name() == name && !sub.is_hide_set())
            .cloned(),
    };
    let Some(found) = found else {
        let name = command.unwrap_or_default();
        eprintln!("{program}: no command named {name}. `{program} help` lists them.");
        return ExitCode::from(crate::front::exit::USAGE);
    };
    if json {
        let document = match command {
            None => program_json_in(&cli, standalone),
            Some(_) => command_json_in(&program, &found, standalone),
        };
        return shown(&format!("{document}\n"));
    }
    let shown = match command {
        None => cli.render_long_help(),
        // Named as the program names it, in its usage line.
        Some(name) => found
            .bin_name(format!("{program} {name}"))
            .render_long_help(),
    };
    self::shown(&shown.to_string())
}

/// Writes `text` on stdout: a reader that went away is no failure, any
/// other is said on stderr, as the other commands say it.
fn shown(text: &str) -> ExitCode {
    use std::io::Write;
    let mut stdout = std::io::stdout().lock();
    match stdout
        .write_all(text.as_bytes())
        .and_then(|()| stdout.flush())
    {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) if error.kind() == std::io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
        Err(error) => crate::front::failed(
            crate::front::Format::Table,
            &crate::front::Failed::new("internal", format!("could not write the help: {error}")),
        ),
    }
}

/// The whole program's help as JSON: its exit codes, then each command's.
pub fn program_json(cli: &clap::Command) -> Json {
    program_json_in(cli, false)
}

/// [`program_json`], in standalone mode or not.
pub fn program_json_in(cli: &clap::Command, standalone: bool) -> Json {
    let commands: Vec<Json> = cli
        .get_subcommands()
        .filter(|sub| !sub.is_hide_set())
        .map(|command| command_entry(cli.get_name(), command))
        .collect();
    json!({
        "schema_version": SCHEMA_VERSION,
        "name": cli.get_name(),
        "version": cli.get_version(),
        "about": cli.get_about().map(ToString::to_string),
        "exit_codes": exit_codes(standalone),
        "commands": commands,
    })
}

/// One command's help as JSON, as the program's lists it, with the
/// schema's version.
pub fn command_json(program: &str, command: &clap::Command) -> Json {
    command_json_in(program, command, false)
}

/// [`command_json`], in standalone mode or not.
pub fn command_json_in(program: &str, command: &clap::Command, standalone: bool) -> Json {
    let mut entry = command_entry(program, command);
    if let Json::Object(map) = &mut entry {
        map.insert("schema_version".into(), json!(SCHEMA_VERSION));
        map.insert("exit_codes".into(), exit_codes(standalone));
    }
    entry
}

/// The exit codes, each with what it means, in standalone mode or not.
fn exit_codes(standalone: bool) -> Json {
    crate::front::exit::ALL
        .iter()
        .map(|(code, meaning)| json!({ "code": code, "meaning": exit_meaning(*code, meaning, standalone) }))
        .collect()
}

/// What exit code `code` means, in standalone mode or not: there, 3 is
/// the profile, the administrator's policy or the audit log, never a
/// Tabletist that is not running.
pub fn exit_meaning(code: u8, meaning: &'static str, standalone: bool) -> &'static str {
    if standalone && code == crate::front::exit::UNAVAILABLE {
        "profile, policy or audit log unavailable"
    } else {
        meaning
    }
}

/// [`command_described`], and the commands of its own where it has any
/// (`service start`), each described the same way.
fn command_entry(program: &str, command: &clap::Command) -> Json {
    let mut entry = command_described(program, command);
    let within = format!("{program} {}", command.get_name());
    let own: Vec<Json> = command
        .get_subcommands()
        .filter(|sub| !sub.is_hide_set() && sub.get_name() != "help")
        .map(|sub| {
            let mut own = command_described(&within, sub);
            // Served or refused as the command it belongs to.
            own["standalone"] = json!(standalone(command.get_name()));
            own
        })
        .collect();
    if !own.is_empty() {
        entry["commands"] = json!(own);
    }
    entry
}

/// A command: what it is for, its arguments in order, its options, the
/// groups it takes one of, the formats it writes, its examples, and
/// whether it is deprecated.
fn command_described(program: &str, command: &clap::Command) -> Json {
    let about = command.get_about().map(ToString::to_string);
    let deprecated = about
        .as_deref()
        .is_some_and(|about| about.starts_with("[deprecated]"));
    let shown = |arg: &&clap::Arg| {
        !arg.is_hide_set() && !matches!(arg.get_id().as_str(), "help" | "version")
    };
    let arguments: Vec<Json> = command
        .get_positionals()
        .filter(shown)
        .map(|arg| argument(command, arg))
        .collect();
    let options: Vec<Json> = command
        .get_arguments()
        .filter(|arg| !arg.is_positional())
        .filter(shown)
        .map(|arg| argument(command, arg))
        .collect();
    // The groups of which one argument is given. clap's derive makes a
    // group of each struct's arguments too, which says nothing of this.
    let groups: Vec<Json> = command
        .get_groups()
        .filter(|group| !(*group).clone().is_multiple())
        .map(|group| {
            json!({
                "name": group.get_id().as_str(),
                "arguments": group.get_args().map(|id| id.as_str()).collect::<Vec<_>>(),
                "required": group.is_required_set(),
                "exclusive": !group.clone().is_multiple(),
            })
        })
        .collect();
    let formats: Vec<String> = command
        .get_arguments()
        .find(|arg| arg.get_id() == "format")
        .map(|arg| {
            arg.get_possible_values()
                .iter()
                .map(|value| value.get_name().to_owned())
                .collect()
        })
        .unwrap_or_default();
    json!({
        "name": command.get_name(),
        "about": about.as_deref().map(|about| about.trim_start_matches("[deprecated] ")),
        "usage": command.clone().bin_name(format!("{program} {}", command.get_name())).render_usage().to_string(),
        "arguments": arguments,
        "options": options,
        "groups": groups,
        "formats": formats,
        "examples": examples(command),
        "deprecated": deprecated,
        "replacement": deprecated.then_some("the Tabletist command line"),
        "standalone": standalone(command.get_name()),
    })
}

/// Whether the standalone command line serves `command`: those that need
/// a person in the app (proposals) or the app itself (MCP, Redis) are refused,
/// before anything is read.
pub fn standalone(command: &str) -> &'static str {
    match command {
        "mcp" | "propose" | "proposal" | "keys" | "inspect" | "ttl" | "serve" | "service" => {
            "refused"
        }
        _ => "served",
    }
}

/// An argument or option: its names, its value's, whether it is needed,
/// what it may be and is without it, and what it cannot be given with.
fn argument(command: &clap::Command, arg: &clap::Arg) -> Json {
    let values: Vec<String> = arg
        .get_possible_values()
        .iter()
        .filter(|value| !value.is_hide_set())
        .map(|value| value.get_name().to_owned())
        .collect();
    let defaults: Vec<String> = arg
        .get_default_values()
        .iter()
        .map(|value| value.to_string_lossy().into_owned())
        .collect();
    let conflicts: Vec<String> = command
        .get_arg_conflicts_with(arg)
        .iter()
        .map(|other| other.get_id().as_str().to_owned())
        .collect();
    json!({
        "name": arg.get_id().as_str(),
        "long": arg.get_long().map(|long| format!("--{long}")),
        "short": arg.get_short().map(|short| format!("-{short}")),
        "value_name": arg.get_value_names().and_then(|names| names.first()).map(ToString::to_string),
        "takes_value": arg.get_action().takes_values(),
        "help": arg.get_help().map(ToString::to_string),
        "required": arg.is_required_set(),
        "values": values,
        "default": defaults.first(),
        "conflicts_with": conflicts,
    })
}

/// The lines of a command's help after `Examples:`.
fn examples(command: &clap::Command) -> Vec<String> {
    let Some(after) = command.get_after_help() else {
        return Vec::new();
    };
    let after = after.to_string();
    let Some((_, examples)) = after.split_once("Examples:") else {
        return Vec::new();
    };
    examples
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The commands as a program named `tabletist` takes them.
    fn program() -> clap::Command {
        use clap::Subcommand;
        let mut cli = crate::commands::Sub::augment_subcommands(
            clap::Command::new("tabletist").disable_help_subcommand(true),
        );
        cli.build();
        cli
    }

    fn command(name: &str) -> Json {
        let cli = program();
        let found = cli
            .get_subcommands()
            .find(|sub| sub.get_name() == name)
            .unwrap();
        command_json("tabletist", found)
    }

    #[test]
    fn the_program_lists_every_shown_command_from_clap() {
        let cli = program();
        let json = program_json(&cli);
        assert_eq!(json["schema_version"], SCHEMA_VERSION);
        let names: Vec<&str> = json["commands"]
            .as_array()
            .unwrap()
            .iter()
            .map(|command| command["name"].as_str().unwrap())
            .collect();
        let clap_names: Vec<&str> = cli
            .get_subcommands()
            .filter(|sub| !sub.is_hide_set())
            .map(|sub| sub.get_name())
            .collect();
        assert_eq!(names, clap_names);
        for name in [
            "connections",
            "search",
            "describe",
            "query",
            "doctor",
            "mcp",
        ] {
            assert!(names.contains(&name), "{name}");
        }
        let codes: Vec<u64> = json["exit_codes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|code| code["code"].as_u64().unwrap())
            .collect();
        assert_eq!(codes, [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 130]);
    }

    #[test]
    fn query_says_its_input_is_one_of_three_and_its_formats() {
        let query = command("query");
        let group = &query["groups"][0];
        assert_eq!(group["name"], "input");
        assert_eq!(group["arguments"], json!(["sql", "file", "stdin"]));
        assert_eq!(group["required"], true);
        assert_eq!(group["exclusive"], true);
        assert_eq!(query["formats"], json!(["table", "json", "jsonl", "csv"]));
        let options: Vec<&str> = query["options"]
            .as_array()
            .unwrap()
            .iter()
            .map(|option| option["long"].as_str().unwrap())
            .collect();
        for option in [
            "--file",
            "--stdin",
            "--params",
            "--limit",
            "--timeout",
            "--format",
        ] {
            assert!(options.contains(&option), "{option} in {options:?}");
        }
        // Hidden: for tests only.
        assert!(!options.contains(&"--endpoint"));
        assert!(
            query["examples"][0]
                .as_str()
                .unwrap()
                .starts_with("tabletist query")
        );
        assert_eq!(query["deprecated"], false);
    }

    #[test]
    fn search_says_its_values_and_default() {
        let search = command("search");
        let kind = search["options"]
            .as_array()
            .unwrap()
            .iter()
            .find(|option| option["long"] == "--type")
            .unwrap();
        assert_eq!(kind["values"], json!(["table", "view", "column"]));
        let limit = search["options"]
            .as_array()
            .unwrap()
            .iter()
            .find(|option| option["long"] == "--limit")
            .unwrap();
        assert_eq!(limit["default"], "50");
        let arguments: Vec<&str> = search["arguments"]
            .as_array()
            .unwrap()
            .iter()
            .map(|argument| argument["name"].as_str().unwrap())
            .collect();
        assert_eq!(arguments, ["connection", "pattern"]);
    }

    #[test]
    fn mcp_is_marked_deprecated_with_its_replacement() {
        let mcp = command("mcp");
        assert_eq!(mcp["deprecated"], true);
        assert_eq!(mcp["replacement"], "the Tabletist command line");
        assert!(!mcp["about"].as_str().unwrap().starts_with('['));
        let describe = command("describe");
        assert_eq!(describe["deprecated"], false);
        assert_eq!(describe["replacement"], Json::Null);
    }

    #[test]
    fn each_command_says_whether_the_standalone_command_line_serves_it() {
        let json = program_json(&program());
        for command in json["commands"].as_array().unwrap() {
            let name = command["name"].as_str().unwrap();
            let refused = [
                "mcp", "propose", "proposal", "keys", "inspect", "ttl", "serve", "service",
            ]
            .contains(&name);
            assert_eq!(
                command["standalone"],
                if refused { "refused" } else { "served" },
                "{name}"
            );
        }
    }

    /// Standalone mode's help, for either program: each served command's
    /// examples begin as that program does, the refused ones say so and
    /// have none, nothing sends the reader to the app, and the desktop's
    /// own help is left as it was.
    #[test]
    fn the_standalone_help_teaches_its_own_program_and_profile() {
        for invocation in [invocation("tabletist-cli"), invocation("tabletist")] {
            let mut cli = standalone_command(program(), &invocation);
            cli.build();
            let json = program_json_in(&cli, true);
            let three = json["exit_codes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|code| code["code"] == 3)
                .unwrap();
            assert_eq!(three["meaning"], "profile, policy or audit log unavailable");
            for command in json["commands"].as_array().unwrap() {
                let name = command["name"].as_str().unwrap();
                let examples = command["examples"].as_array().unwrap();
                let about = command["about"].as_str().unwrap();
                if refused_because(name).is_some() {
                    assert_eq!(command["standalone"], "refused", "{name}");
                    assert!(examples.is_empty(), "{name}: {examples:?}");
                    assert!(
                        about.starts_with("Not available in standalone mode"),
                        "{name}"
                    );
                } else {
                    assert_eq!(command["standalone"], "served", "{name}");
                    for example in examples {
                        let example = example.as_str().unwrap();
                        assert!(
                            example.starts_with(&format!("{invocation} {name}")),
                            "{example}"
                        );
                    }
                    if name != "help" {
                        assert!(!examples.is_empty(), "{name}");
                    }
                }
                let text = command.to_string();
                for desktop in [
                    "running Tabletist",
                    "the person shared",
                    "Bookshop · ",
                    "Settings ›",
                    "`tabletist connections",
                    "`tabletist queries",
                ] {
                    assert!(!text.contains(desktop), "{name}: {desktop} in {text}");
                }
            }
            let doctor = json["commands"]
                .as_array()
                .unwrap()
                .iter()
                .find(|command| command["name"] == "doctor")
                .unwrap();
            let rendered = cli
                .find_subcommand_mut("doctor")
                .unwrap()
                .render_long_help()
                .to_string();
            assert!(rendered.contains("opens no database"), "{rendered}");
            assert!(rendered.contains("asks no app"), "{rendered}");
            assert!(!rendered.contains("running Tabletist"), "{rendered}");
            assert!(doctor["about"].as_str().unwrap().contains("here"));
        }
        // The desktop's help is the desktop's.
        let desktop = program_json(&program());
        let doctor = desktop["commands"]
            .as_array()
            .unwrap()
            .iter()
            .find(|command| command["name"] == "doctor")
            .unwrap();
        assert_eq!(doctor["examples"][0], "tabletist doctor");
        assert!(
            doctor["about"]
                .as_str()
                .unwrap()
                .contains("running Tabletist")
        );
        let three = &desktop["exit_codes"][3];
        assert_eq!(three["meaning"], "Tabletist unavailable");
    }

    #[test]
    fn a_flag_after_the_program_stays_and_a_command_loses_it() {
        assert_eq!(
            standalone_text("as `tabletist connections` lists it, or `tabletist --standalone` too"),
            "as `connections` lists it, or `tabletist --standalone` too"
        );
        assert_eq!(
            standalone_text("the descriptions the person shared with programs"),
            "the descriptions the profile provides"
        );
    }

    #[test]
    fn the_program_help_lists_every_exit_code() {
        let after = after_help();
        for (code, meaning) in crate::front::exit::ALL {
            assert!(after.contains(&format!("{code} {meaning}")), "{code}");
        }
        assert!(after.contains("`tabletist mcp` is deprecated"));
    }
}
