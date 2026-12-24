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
  tabletist describe \"Bookshop · production\" --guidance --format json";

pub const QUERY_EXAMPLES: &str = "Examples:
  tabletist query Bookshop 'SELECT count(*) FROM orders'
  tabletist query Bookshop 'SELECT * FROM orders WHERE id = $1' --params '[42]'
  tabletist query Bookshop --file report.sql --format csv
  echo 'SELECT 1' | tabletist query Bookshop --stdin";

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
  tabletist run \"Bookshop · dev\" monthly_revenue --params-stdin --publication pub_7Qx2mT9a < month.json";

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

pub const DOCTOR_AFTER: &str = "It opens no database and reads no password: it reads the \
settings and asks the running Tabletist how many connections you may use. Exit codes: 0 \
ready, 3 Tabletist unavailable (not running, or programmatic access off), 4 no connection \
open to programmatic access, 1 internal.

Examples:
  tabletist doctor
  tabletist doctor --format json";

/// The program's help after its commands: what they read, and every exit
/// code, from `cli::exit::ALL`.
pub fn after_help() -> String {
    let codes: Vec<String> = crate::front::exit::ALL
        .iter()
        .map(|(code, meaning)| format!("{code} {meaning}"))
        .collect();
    format!(
        "Without a command, Tabletist opens its window. The commands read the connections you \
         open to programmatic access, through the running Tabletist, read-only: turn on Allow \
         programmatic access in Settings › Agents first. `tabletist mcp` is deprecated: use \
         these commands for new integrations. Exit codes: {}.",
        codes.join(", ")
    )
}

/// Says once, on stderr, that `tabletist mcp` is deprecated. A stderr
/// that is closed is no reason to stop.
pub fn mcp_notice() {
    use std::io::Write;
    let _ = writeln!(std::io::stderr(), "tabletist: {MCP_NOTICE}");
}

/// Runs `help` of the program `cli` is: the help as clap writes it, or as
/// JSON.
pub fn main(mut cli: clap::Command, command: Option<&str>, json: bool) -> ExitCode {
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
            None => program_json(&cli),
            Some(_) => command_json(&program, &found),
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
        "exit_codes": exit_codes(),
        "commands": commands,
    })
}

/// One command's help as JSON, as the program's lists it, with the
/// schema's version.
pub fn command_json(program: &str, command: &clap::Command) -> Json {
    let mut entry = command_entry(program, command);
    if let Json::Object(map) = &mut entry {
        map.insert("schema_version".into(), json!(SCHEMA_VERSION));
        map.insert("exit_codes".into(), exit_codes());
    }
    entry
}

/// The exit codes, each with what it means.
fn exit_codes() -> Json {
    crate::front::exit::ALL
        .iter()
        .map(|(code, meaning)| json!({ "code": code, "meaning": meaning }))
        .collect()
}

/// A command: what it is for, its arguments in order, its options, the
/// groups it takes one of, the formats it writes, its examples, and
/// whether it is deprecated.
fn command_entry(program: &str, command: &clap::Command) -> Json {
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
/// a person in the app (proposals) or the app itself (MCP) are refused,
/// before anything is read.
pub fn standalone(command: &str) -> &'static str {
    match command {
        "mcp" | "propose" | "proposal" => "refused",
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
            let refused = ["mcp", "propose", "proposal"].contains(&name);
            assert_eq!(
                command["standalone"],
                if refused { "refused" } else { "served" },
                "{name}"
            );
        }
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
