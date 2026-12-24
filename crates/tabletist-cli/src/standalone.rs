//! Standalone mode: the commands of `tabletist` served in this process from
//! an operator's profile, with no app and no connection to one
//! (`docs/superpowers/specs/2026-12-24-standalone-cli-design.md`). The
//! standalone program, `tabletist-cli`, is this mode always; `tabletist
//! --standalone` runs the same code ([`serve`]).
//!
//! What is refused is refused before anything is read: a command that
//! needs the app, another platform, a missing or malformed profile name.
//! Then the profile and the administrator's policy are read once, through
//! the trusted walk, before any input; then the audit log is opened; then
//! the command is asked of a service over the profile, as the desktop's
//! front end asks the app.

use std::process::ExitCode;

use clap::{CommandFactory, FromArgMatches, Parser};

use crate::commands::Sub;
#[cfg(target_os = "linux")]
use crate::dispatch::Built;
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
    arg_required_else_help = true,
    subcommand_required = true
)]
pub struct Cli {
    /// Always one: the program never does anything without a command.
    #[command(subcommand)]
    pub command: Sub,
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
        .map(|(code, meaning)| {
            format!("{code} {}", crate::help::exit_meaning(*code, meaning, true))
        })
        .collect();
    format!(
        "Each command reads one profile your administrator provisioned under \
         /etc/tabletist/standalone, and needs no running Tabletist and never asks one. \
         mcp, propose and proposal are refused. Exit codes: {}.",
        codes.join(", ")
    )
}

/// The program's clap command as standalone mode says it: its help, its
/// help as JSON and its completions teach `tabletist-cli --profile`, and
/// mark the commands it refuses.
pub fn command() -> clap::Command {
    crate::help::standalone_command(Cli::command(), &crate::help::invocation(PROGRAM))
}

/// Runs the program with `arguments`, as the process got them.
pub fn main(arguments: &[std::ffi::OsString]) -> ExitCode {
    crate::front::set_program(PROGRAM);
    let cli = parse(arguments);
    match cli.command {
        Sub::Help {
            command: name,
            json,
        } => crate::help::main_in(command(), name.as_deref(), json, true),
        Sub::Completions { shell } => {
            clap_complete::generate(shell, &mut command(), PROGRAM, &mut std::io::stdout());
            ExitCode::SUCCESS
        }
        sub => serve(command(), cli.profile, sub),
    }
}

/// Runs `sub` in standalone mode, with the profile `profile`: the same for
/// `tabletist-cli` and `tabletist --standalone`. `program` is the
/// program's own `clap::Command`, for what a mistake of its arguments
/// says.
pub fn serve(mut program: clap::Command, profile: Option<String>, sub: Sub) -> ExitCode {
    let format = crate::dispatch::format_of(&sub);
    // Refused before anything is read: what needs the app or a person in it.
    if matches!(
        sub,
        Sub::Mcp { .. } | Sub::Propose { .. } | Sub::Proposal { .. }
    ) {
        return crate::front::failed(format, &not_in_standalone(&sub));
    }
    if crate::dispatch::endpoint_of(&sub).is_some() {
        program
            .error(
                clap::error::ErrorKind::ArgumentConflict,
                "--endpoint names the app's endpoint, and standalone mode never asks the app",
            )
            .exit();
    }
    let Some(name) = profile else {
        return crate::front::failed(
            format,
            &Failed::new(
                "invalid_arguments",
                "Standalone mode needs --profile NAME, the profile your administrator provisioned.",
            ),
        );
    };
    linux::serve(format, name, sub)
}

/// What a command that needs the app says in standalone mode.
pub fn not_in_standalone(sub: &Sub) -> Failed {
    let name = match sub {
        Sub::Mcp { .. } => "mcp",
        Sub::Propose { .. } => "propose",
        _ => "proposal",
    };
    let why = crate::help::refused_because(name).unwrap_or("it needs the app");
    Failed::new(
        "not_in_standalone",
        format!(
            "`{} {name}` is not available in standalone mode: {why}, and a profile serves \
             reads alone.",
            crate::front::program()
        ),
    )
}

/// The arguments, read by clap; the values of `run`, `propose` and
/// `proposal` are never repeated in what a mistake says.
fn parse(arguments: &[std::ffi::OsString]) -> Cli {
    use clap::error::ErrorKind;
    let error = match command()
        .try_get_matches_from(arguments)
        .and_then(|matches| Cli::from_arg_matches(&matches))
    {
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
        crate::commands::keeps_values(&command(), arguments).filter(|_| !said_by_clap)
    else {
        error.exit();
    };
    eprintln!(
        "{}",
        crate::commands::redacted(PROGRAM, error.kind(), command)
    );
    std::process::exit(i32::from(crate::front::exit::USAGE));
}

/// Elsewhere than Linux, standalone mode is refused before anything is
/// read.
#[cfg(not(target_os = "linux"))]
mod linux {
    use super::*;

    pub fn serve(format: Format, _name: String, _sub: Sub) -> ExitCode {
        let refused = tabletist_runtime::standalone::not_supported();
        crate::front::failed(format, &Failed::new(refused.code, refused.message))
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::io::Write;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex, PoisonError};
    use std::time::Duration;

    use tabletist_access::wire::{self, Request, Response};
    use tabletist_access::{Log, Origin, Service, Transport};
    use tabletist_runtime::standalone::gateway::{StandaloneGateway, Unopened, UnopenedReasons};
    use tabletist_runtime::standalone::trust::Trust;
    use tabletist_runtime::standalone::{self as runtime, audit, doctor};
    use tokio::sync::{oneshot, watch};
    use tokio_util::sync::CancellationToken;

    use super::*;
    use crate::front::{Asker, Outcome};

    /// How long a call stopped by Ctrl+C is waited for, to be recorded,
    /// before the process exits all the same.
    const STOPPING: Duration = Duration::from_secs(5);

    pub fn serve(format: Format, name: String, sub: Sub) -> ExitCode {
        if !runtime::profile::valid_key(&name) {
            return crate::front::failed(
                format,
                &Failed::new(
                    "invalid_arguments",
                    "A profile's name is lowercase letters, digits, - and _, starting with a \
                     letter.",
                ),
            );
        }
        serve_with(&Trust::system(), runtime::euid(), format, &name, sub)
    }

    /// [`serve`] through `trust`, as the user `euid`.
    pub fn serve_with(trust: &Trust, euid: u32, format: Format, name: &str, sub: Sub) -> ExitCode {
        if let Sub::Doctor { .. } = sub {
            return report(format, &doctor::examine(trust, name, euid), name);
        }
        let effective = match runtime::load(trust, name, euid) {
            Ok(effective) => effective,
            Err(refused) => {
                return crate::front::failed(format, &Failed::new(refused.code, refused.message));
            }
        };
        let invocation = match crate::dispatch::build(sub) {
            Built::Ask(invocation) => invocation,
            Built::Done(code) => return code,
            // Answered before: help, completions, MCP and the doctor.
            Built::Own(_) => {
                return crate::front::failed(
                    format,
                    &Failed::new("internal", "That command is not asked here."),
                );
            }
        };
        let required = effective.audit_required;
        let days = effective.log_days;
        let log = match audit::open(trust, name, euid) {
            Ok(log) => log,
            Err(why) if required => {
                return crate::front::failed(
                    format,
                    &Failed::new(runtime::code::AUDIT_UNAVAILABLE, why.to_string()),
                );
            }
            Err(why) => {
                not_audited(&why.to_string());
                match Log::in_memory() {
                    Ok(log) => log,
                    Err(_) => {
                        return crate::front::failed(
                            format,
                            &Failed::new("internal", "No log could be kept for the call."),
                        );
                    }
                }
            }
        };
        let gateway = StandaloneGateway::new(trust.clone(), effective);
        let unopened = gateway.unopened_reasons();
        let service = Service::new(gateway, log.clone(), env!("CARGO_PKG_VERSION"));
        let asker = StandaloneAsker {
            service: Arc::new(service),
            log,
            days,
            required,
            project: std::env::current_dir()
                .ok()
                .and_then(|cwd| tabletist_access::project(&cwd.to_string_lossy())),
            cancel: CancellationToken::new(),
            running: Mutex::default(),
            unopened,
        };
        crate::front::main(invocation, asker)
    }

    /// A `connection_unavailable` refusal with the gateway's reason: the
    /// connection's key and the kind of problem, never a secret or a
    /// server's words (the gateway keeps neither).
    fn said_why(response: Response, unopened: Option<Unopened>) -> Response {
        match (response, unopened) {
            (Response::Refused { code, .. }, Some(unopened))
                if code == tabletist_access::code::CONNECTION_UNAVAILABLE =>
            {
                Response::Refused {
                    message: format!(
                        "Tabletist could not open {}: {}. The profile's doctor says what \
                         to fix.",
                        unopened.connection, unopened.why
                    ),
                    code,
                }
            }
            (response, _) => response,
        }
    }

    /// Says once, on stderr, that a call is not in the audit log, where the
    /// profile does not require it to be.
    fn not_audited(why: &str) {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Ordering::Relaxed) {
            let _ = writeln!(
                std::io::stderr(),
                "{}: the call is not in the audit log, which the profile does not require: {}",
                crate::front::program(),
                crate::output::plain(why)
            );
        }
    }

    /// Asks each request of a service in this process. Each runs on a task
    /// of its own, so that Ctrl+C, which lets [`Asker::ask`]'s future go,
    /// stops the call without dropping it: it ends as a call whose client
    /// went away, and is recorded.
    struct StandaloneAsker {
        service: Arc<Service<StandaloneGateway>>,
        log: Log,
        days: u32,
        required: bool,
        project: Option<String>,
        cancel: CancellationToken,
        /// Told when the call in flight has ended and been recorded.
        running: Mutex<Option<watch::Receiver<bool>>>,
        /// Why a connection did not open: said in place of the app's
        /// "open it in Tabletist", which here has no app to open it in.
        unopened: UnopenedReasons,
    }

    impl Asker for StandaloneAsker {
        async fn ask(&self, request: &Request) -> Outcome {
            let (answered, answer) = oneshot::channel();
            let (ended, ending) = watch::channel(false);
            *self.running.lock().unwrap_or_else(PoisonError::into_inner) = Some(ending);
            let service = self.service.clone();
            let request = request.clone();
            let cancel = self.cancel.clone();
            let log = self.log.clone();
            let (days, required) = (self.days, self.required);
            let unopened = self.unopened.clone();
            let origin = Origin {
                transport: Transport::Standalone,
                project: self.project.clone(),
            };
            tokio::spawn(async move {
                let mut calls = service.calls();
                let response = service
                    .serve_request(origin, wire::REVISION, &request, &cancel)
                    .await;
                // Every call of the request, as it ended: whether it is in
                // the log.
                let mut unlogged = false;
                while let Ok(call) = calls.try_recv() {
                    unlogged |= call.logged.is_none();
                }
                let response = match (unlogged, required) {
                    (true, true) => Response::Refused {
                        code: runtime::code::AUDIT_UNAVAILABLE.to_owned(),
                        message: "The call could not be written to the audit log, which the \
                                  profile requires: its answer is withheld."
                            .to_owned(),
                    },
                    (true, false) => {
                        not_audited("its entry could not be written");
                        response
                    }
                    (false, _) => response,
                };
                let response = said_why(response, unopened.take());
                audit::prune(&log, days).await;
                let _ = answered.send(response);
                let _ = ended.send(true);
            });
            match answer.await {
                Ok(response) => Outcome::Answered(Box::new(response)),
                Err(_) => Outcome::Broke(Failed::new("internal", "The call did not end.")),
            }
        }

        async fn interrupted(&self) {
            self.cancel.cancel();
            let running = self
                .running
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take();
            let Some(mut running) = running else {
                return;
            };
            // Bounded: five seconds, or a second Ctrl+C.
            tokio::select! {
                _ = running.wait_for(|ended| *ended) => {}
                () = tokio::time::sleep(STOPPING) => {}
                _ = tokio::signal::ctrl_c() => {}
            }
        }
    }

    /// Writes the doctor's report, and its exit code.
    fn report(format: Format, examined: &doctor::Examined, name: &str) -> ExitCode {
        let ready = examined.verdict == doctor::Verdict::Ready;
        let code = match examined.verdict {
            doctor::Verdict::Ready => crate::front::exit::OK,
            doctor::Verdict::NoConnections => crate::front::exit::UNKNOWN,
            doctor::Verdict::Unavailable => crate::front::exit::UNAVAILABLE,
        };
        let mut out = std::io::stdout().lock();
        let written = match format {
            Format::Json | Format::Jsonl => {
                let report = serde_json::json!({
                    "schema_version": 1,
                    "mode": "standalone",
                    "status": examined.verdict,
                    "ready": ready,
                    "version": env!("CARGO_PKG_VERSION"),
                    "platform": format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH),
                    "profile": name,
                    "connections_served": examined.connections_served,
                    "checks": examined.checks,
                    "actions": examined.actions,
                });
                writeln!(out, "{report}")
            }
            Format::Table | Format::Csv => {
                let mut lines = vec![format!(
                    "Standalone, profile {name}: {}",
                    match examined.verdict {
                        doctor::Verdict::Ready => "ready",
                        doctor::Verdict::NoConnections => "no connection served",
                        doctor::Verdict::Unavailable => "unavailable",
                    }
                )];
                for check in &examined.checks {
                    lines.push(format!(
                        "{} {}: {}",
                        if check.ok { "ok " } else { "!! " },
                        check.name,
                        crate::output::plain(&check.detail)
                    ));
                }
                for action in &examined.actions {
                    lines.push(format!("-> {action}"));
                }
                writeln!(out, "{}", lines.join("\n"))
            }
        };
        match written {
            Ok(()) => ExitCode::from(code),
            Err(error) if error.kind() == std::io::ErrorKind::BrokenPipe => ExitCode::from(code),
            Err(_) => ExitCode::from(crate::front::exit::INTERNAL),
        }
    }
}
