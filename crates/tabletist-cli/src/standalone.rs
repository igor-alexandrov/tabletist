//! Standalone mode: the commands of `tabletist` served in this process from
//! an operator's profile, with no app and no connection to one
//! (`docs/superpowers/specs/2026-12-24-standalone-cli-design.md`). The
//! standalone program, `tabletist-cli`, is this mode always; `tabletist
//! --standalone` runs the same code ([`serve`]).
//!
//! What is refused is refused before anything is read: a command that
//! needs the app, a label or a reference (the app's activity log has
//! those), another platform, a missing or malformed profile name.
//! Then the profile and the administrator's policy are read once, through
//! the trusted walk, before any input; then the audit log is opened; then
//! the command is asked of a service over the profile, as the desktop's
//! front end asks the app.

use std::process::ExitCode;

use clap::{CommandFactory, FromArgMatches, Parser};

use crate::commands::Sub;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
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
         {}, and needs no running Tabletist and never asks one. \
         mcp, propose, proposal, keys, inspect, ttl, serve and service are refused. \
         Exit codes: {}.",
        tabletist_runtime::standalone::place::root(),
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
    if let Some(refused) = not_in_standalone(&sub) {
        return crate::front::failed(format, &refused);
    }
    if crate::dispatch::tracking_of(&sub).is_some() {
        return crate::front::failed(
            format,
            &Failed::new("not_in_standalone", crate::help::TRACKING_REFUSED),
        );
    }
    if let Err(failed) = crate::dispatch::checked(&sub) {
        return crate::front::failed(format, &failed);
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
    serving::serve(format, name, sub)
}

/// What a command that needs the app says in standalone mode; `None` for
/// one a profile serves.
pub fn not_in_standalone(sub: &Sub) -> Option<Failed> {
    let name = match sub {
        Sub::Mcp { .. } => "mcp",
        Sub::Propose { .. } => "propose",
        Sub::Proposal { .. } => "proposal",
        Sub::Keys { .. } => "keys",
        Sub::Inspect { .. } => "inspect",
        Sub::Ttl { .. } => "ttl",
        Sub::Serve { .. } => "serve",
        Sub::Service { .. } => "service",
        Sub::Connections { .. }
        | Sub::Capabilities { .. }
        | Sub::Schemas { .. }
        | Sub::Tables { .. }
        | Sub::Describe { .. }
        | Sub::Search { .. }
        | Sub::Query { .. }
        | Sub::Queries { .. }
        | Sub::Run { .. }
        | Sub::Doctor { .. }
        | Sub::Completions { .. }
        | Sub::Help { .. } => return None,
    };
    let why = crate::help::refused_because(name).unwrap_or("it needs the app");
    let serves = crate::help::profile_serves(name);
    Some(Failed::new(
        "not_in_standalone",
        format!(
            "`{} {name}` is not available in standalone mode: {why}, and a profile serves \
             {serves} alone.",
            crate::front::program()
        ),
    ))
}

/// The arguments, read by clap; those of [`crate::commands::KEEPING`] are
/// never repeated in what a mistake says.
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

/// Elsewhere than Linux, macOS and Windows, standalone mode is refused before
/// anything is read.
#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod serving {
    use super::*;

    pub fn serve(format: Format, _name: String, _sub: Sub) -> ExitCode {
        let refused = tabletist_runtime::standalone::not_supported();
        crate::front::failed(format, &Failed::new(refused.code, refused.message))
    }
}

#[cfg(any(target_os = "linux", target_os = "macos", windows))]
mod serving {
    use std::io::Write;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex, PoisonError};
    use std::time::Duration;

    use tabletist_access::wire::{self, Request, Response};
    use tabletist_access::{Log, Origin, Service, Transport};
    use tabletist_runtime::standalone::gateway::{StandaloneGateway, Unopened, UnopenedReasons};
    use tabletist_runtime::standalone::trust::Trust;
    use tabletist_runtime::standalone::user::User;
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
        match runtime::user::current() {
            Ok(user) => serve_with(&Trust::system(), user, format, &name, sub),
            Err(refused) => {
                crate::front::failed(format, &Failed::new(refused.code, refused.message))
            }
        }
    }

    /// [`serve`] through `trust`, as `user`.
    pub fn serve_with(trust: &Trust, user: User, format: Format, name: &str, sub: Sub) -> ExitCode {
        if let Sub::Doctor { .. } = sub {
            return report(format, &doctor::examine(trust, name, user), name);
        }
        let effective = match runtime::load(trust, name, user) {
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
        let log = match audit::open(trust, name, user) {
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

    /// A refusal as standalone mode says it. The code is the shared one
    /// and is never changed; only the words that send the reader to the
    /// app are: here a person fixes things in the profile, which the
    /// administrator writes, and `doctor` says what to check.
    ///
    /// `connection_unavailable` says the gateway's reason where it has one
    /// (the connection's key and the kind of problem, never a secret or a
    /// server's words: the gateway keeps neither); in place of the app's
    /// "open it in Tabletist" or "looked at in Tabletist", it says what the
    /// administrator corrects. `operations_paused` says the query waits for
    /// the profile, not for a publication in the app.
    pub(crate) fn standalone_words(
        response: Response,
        unopened: Option<Unopened>,
        request: &Request,
    ) -> Response {
        let Response::Refused { code, message } = response else {
            return response;
        };
        let message = match code.as_str() {
            tabletist_access::code::CONNECTION_UNAVAILABLE => match unopened {
                Some(unopened) => format!(
                    "Tabletist could not open {}: {}. The profile's doctor says what to fix.",
                    unopened.connection, unopened.why
                ),
                None => unavailable_words(message),
            },
            tabletist_access::code::OPERATIONS_PAUSED => paused_words(&message, request),
            _ => message,
        };
        Response::Refused { code, message }
    }

    /// The app's `connection_unavailable` words, where they send the reader
    /// to the app, as the profile's.
    fn unavailable_words(message: String) -> String {
        if let Some((_, detail)) = message.split_once("looked at in Tabletist: ") {
            return format!(
                "This connection is not served until your administrator corrects the profile's \
                 hidden and masked lists for it: {detail}"
            );
        }
        if let Some(opened) = message.strip_suffix(" Open it in Tabletist to see why.") {
            return format!(
                "{opened} The profile's doctor says what to check; otherwise ask your \
                 administrator."
            );
        }
        if message.contains("in Tabletist") {
            return "Tabletist could not open the connection. The profile's doctor says what to \
                    check; otherwise ask your administrator."
                .to_owned();
        }
        message
    }

    /// `operations_paused` as the profile's: the query is named only as the
    /// profile names it (a run that was refused before its query was found
    /// is never paused), and it runs again once the administrator corrects
    /// the profile.
    fn paused_words(message: &str, request: &Request) -> String {
        let name = match request {
            Request::Run(run) if tabletist_access::contract::valid_name(&run.query) => {
                run.query.clone()
            }
            _ => "The query".to_owned(),
        };
        let why = match message.starts_with("The result's columns changed") {
            true => "its answer's columns are no longer the ones the profile names",
            false => "it no longer passes Tabletist's checks on this connection",
        };
        format!(
            "{name} is paused: {why}. Ask your administrator to correct it in the profile; it \
             runs again at the next command after that."
        )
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
        fn standalone(&self) -> bool {
            true
        }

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
                let response = standalone_words(response, unopened.take(), &request);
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

    #[cfg(test)]
    mod tests {
        use tabletist_access::wire::RunAsked;

        use super::*;

        fn refused(code: &str, message: &str) -> Response {
            Response::Refused {
                code: code.to_owned(),
                message: message.to_owned(),
            }
        }

        fn run(query: &str) -> Request {
            Request::Run(RunAsked {
                connection: "reports".into(),
                query: query.into(),
                publication: "p".into(),
                values: Default::default(),
                asked: Default::default(),
            })
        }

        fn said(response: Response) -> (String, String) {
            match response {
                Response::Refused { code, message } => (code, message),
                _ => panic!("not a refusal"),
            }
        }

        /// The app's words that send a person to it are said as the
        /// profile's, with the same code; nothing else is touched.
        #[test]
        fn a_refusal_sends_the_reader_to_the_profile_not_the_app() {
            use tabletist_access::code::{CONNECTION_UNAVAILABLE, OPERATIONS_PAUSED, TABLE_HIDDEN};
            // As `tabletist_db::agent::Refusal` writes it.
            let settings = tabletist_db::agent::Refusal::SettingsNeedALook {
                tables: vec!["billing.invoices".into()],
                columns: Vec::new(),
            }
            .to_string();
            let cases = [
                (
                    CONNECTION_UNAVAILABLE,
                    settings.as_str(),
                    "This connection is not served until your administrator corrects the \
                     profile's hidden and masked lists for it: they hide billing.invoices, and \
                     its user can see no table of that name.",
                ),
                (
                    CONNECTION_UNAVAILABLE,
                    "Tabletist could not open db. Open it in Tabletist to see why.",
                    "Tabletist could not open db. The profile's doctor says what to check; \
                     otherwise ask your administrator.",
                ),
                (
                    OPERATIONS_PAUSED,
                    "The result's columns changed since paused was published: it is paused \
                     until it is published again in Tabletist.",
                    "paused is paused: its answer's columns are no longer the ones the profile \
                     names. Ask your administrator to correct it in the profile; it runs again \
                     at the next command after that.",
                ),
                (
                    OPERATIONS_PAUSED,
                    "paused is paused: it no longer passes Tabletist's checks on this \
                     connection. It runs again once it is published again.",
                    "paused is paused: it no longer passes Tabletist's checks on this \
                     connection. Ask your administrator to correct it in the profile; it runs \
                     again at the next command after that.",
                ),
            ];
            for (code, app, standalone) in cases {
                let (now, message) =
                    said(standalone_words(refused(code, app), None, &run("paused")));
                assert_eq!(now, code);
                assert_eq!(message, standalone);
                assert!(!message.contains("in Tabletist"), "{message}");
                assert!(!message.contains("published again"), "{message}");
            }
            // A query the run named that is no profile's name is not said.
            let (_, message) = said(standalone_words(
                refused(
                    OPERATIONS_PAUSED,
                    "The query no longer passes Tabletist's checks on this connection: it is paused until it is published again.",
                ),
                None,
                &run("zz SENTINEL"),
            ));
            assert!(message.starts_with("The query is paused:"), "{message}");
            assert!(!message.contains("SENTINEL"), "{message}");
            // The gateway's reason, where it has one.
            let (_, message) = said(standalone_words(
                refused(
                    CONNECTION_UNAVAILABLE,
                    "Tabletist could not open db. Open it in Tabletist to see why.",
                ),
                Some(Unopened {
                    connection: "db".into(),
                    why: "the password file /etc/x is empty".into(),
                }),
                &run("q"),
            ));
            assert_eq!(
                message,
                "Tabletist could not open db: the password file /etc/x is empty. The profile's \
                 doctor says what to fix."
            );
            // Any other refusal, and an answer, are as they were.
            let other = refused(TABLE_HIDDEN, "orders is hidden.");
            assert_eq!(
                said(standalone_words(other, None, &run("q"))).1,
                "orders is hidden."
            );
            let changed =
                "What agents may read on db changed while the call waited for it. Call again.";
            assert_eq!(
                said(standalone_words(
                    refused(CONNECTION_UNAVAILABLE, changed),
                    None,
                    &run("q")
                ))
                .1,
                changed
            );
        }
    }
}

#[cfg(all(test, unix))]
mod stack_tests {
    /// The arguments are read on the main thread, before anything else, and
    /// a build that is not optimized once held every command's flags in one
    /// frame of 560 KiB for it: a program with a small stack died there now
    /// and then. Unix alone: the frames measured are its.
    #[test]
    fn the_arguments_are_read_on_a_small_stack() {
        const STACK: usize = 448 * 1024;
        for asked in [
            &["query", "shop", "SELECT 1", "--limit", "5"][..],
            &["run", "shop", "one", "--param", "a=1"],
            &["search", "shop", "book", "--type", "table"],
            &["describe", "shop", "books"],
            &["connections"],
        ] {
            let arguments: Vec<std::ffi::OsString> = ["tabletist-cli", "--profile", "ci"]
                .iter()
                .chain(asked)
                .map(Into::into)
                .collect();
            std::thread::Builder::new()
                .stack_size(STACK)
                .spawn(move || drop(super::parse(&arguments)))
                .unwrap()
                .join()
                .unwrap();
        }
    }
}
