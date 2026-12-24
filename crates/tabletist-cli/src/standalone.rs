//! The standalone program, `tabletist-cli`: the commands of `tabletist`
//! without its window, served in this process from an operator's profile.
//! This batch has its arguments, its help, its completions and its
//! version; the commands that read a profile come with the trusted
//! profiles (design §4 to §12) and refuse until then.

use std::process::ExitCode;

use clap::{CommandFactory, Parser};

use crate::commands::Sub;
use crate::front::{Failed, Format};

/// The program's name, in its version line and its messages.
pub const PROGRAM: &str = "tabletist-cli";

/// The standalone program's flags: the commands, and the profile they
/// read. It has no window, no demo and no updater.
#[derive(Debug, Parser)]
#[command(
    name = "tabletist-cli",
    version,
    about = "Tabletist's command line, without the app: read-only access from an operator's profile",
    disable_help_subcommand = true,
    after_help = after_help(),
    arg_required_else_help = true
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<Sub>,
    /// Standalone mode: always on in this program, accepted so one command
    /// line works with `tabletist --standalone` too.
    #[arg(long, global = true)]
    pub standalone: bool,
    /// The profile your administrator provisioned, by name.
    #[arg(long, global = true, value_name = "NAME")]
    pub profile: Option<String>,
}

/// The program's help after its commands.
pub fn after_help() -> String {
    let codes: Vec<String> = crate::front::exit::ALL
        .iter()
        .map(|(code, meaning)| format!("{code} {meaning}"))
        .collect();
    format!(
        "Each command reads one profile your administrator provisioned under \
         /etc/tabletist/standalone, and needs no running Tabletist. Exit codes: {}.",
        codes.join(", ")
    )
}

/// Runs the program with `arguments`, as the process got them.
pub fn main(arguments: &[std::ffi::OsString]) -> ExitCode {
    let cli = parse(arguments);
    let Some(sub) = cli.command else {
        // `arg_required_else_help` has shown the help already.
        return ExitCode::SUCCESS;
    };
    match sub {
        Sub::Help { command, json } => crate::help::main(Cli::command(), command.as_deref(), json),
        Sub::Completions { shell } => {
            let mut command = Cli::command();
            clap_complete::generate(shell, &mut command, PROGRAM, &mut std::io::stdout());
            ExitCode::SUCCESS
        }
        Sub::Mcp { .. } | Sub::Propose { .. } | Sub::Proposal { .. } => {
            crate::front::failed(Format::Table, &not_in_standalone(&sub))
        }
        _ => crate::front::failed(
            Format::Table,
            &Failed::new(
                "not_supported",
                "This command of tabletist-cli is not built yet: standalone profiles come in a \
                 later step.",
            ),
        ),
    }
}

/// What a command that needs the app says in standalone mode.
pub fn not_in_standalone(sub: &Sub) -> Failed {
    let (name, why) = match sub {
        Sub::Mcp { .. } => ("mcp", "MCP is served by Tabletist"),
        Sub::Propose { .. } => ("propose", "Proposals are approved by a person in Tabletist"),
        _ => (
            "proposal",
            "Proposals are approved by a person in Tabletist",
        ),
    };
    Failed::new(
        "not_in_standalone",
        format!(
            "`tabletist {name}` is not available in standalone mode. {why}: run it without \
             --standalone where Tabletist is open."
        ),
    )
}

/// The arguments, read by clap; the values of `run`, `propose` and
/// `proposal` are never repeated in what a mistake says.
fn parse(arguments: &[std::ffi::OsString]) -> Cli {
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
    let Some(command) =
        crate::commands::keeps_values(&Cli::command(), arguments).filter(|_| !said_by_clap)
    else {
        error.exit();
    };
    eprintln!(
        "{}",
        crate::commands::redacted(PROGRAM, error.kind(), command)
    );
    std::process::exit(i32::from(crate::front::exit::USAGE));
}
