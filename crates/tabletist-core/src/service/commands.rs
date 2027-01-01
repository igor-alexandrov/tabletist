//! `tabletist serve` and `tabletist service start | status | stop`: what
//! they answer, and with which exit code. An answer goes to stdout, as text
//! or as one JSON object with its `schema_version`; why a command failed
//! goes to stderr, as every command of `tabletist` says it.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde_json::{Value as Json, json};
use tabletist_cli::commands::{ServeArgs, ServiceSub, Sub};

use super::launch::{self, Counts, Restarted, Said, Started, Starter, Stopped};
use super::readiness::Readiness;
use super::run::{Ended, Setup, run};
use super::{Asked, Found, Owned, find, readiness};
use crate::cli::{Failed, Format, exit, failed};
use crate::control::{Busy, ReviewCode, State, Status, Why};
use crate::paths::AppDirs;
use crate::startup::login::{Done, Login, Startup, Undone, inspected};
use crate::startup::{self, Problem};

/// The version of the answers' shape: a key taken away or changed in
/// meaning is a new one.
const SCHEMA_VERSION: u32 = 1;

/// The code of a service that finds the directory owned, as it says it to
/// the start that launched it.
pub(super) const OWNED: &str = "owned";

/// Runs `sub`, one of the service's commands, with `setup`'s directories
/// and keyring, and start at login as `login` has it for those directories.
/// `--endpoint` is another directory, for tests: the system is not asked
/// anything then.
pub fn main(sub: Sub, setup: impl FnOnce() -> Setup, login: fn(&AppDirs) -> Login) -> ExitCode {
    let format = tabletist_cli::dispatch::format_of(&sub);
    match sub {
        // Before a folder is made or a terminal left: it changes nothing.
        Sub::Serve(ServeArgs { check: true, .. }) => {
            let Setup { dirs, keyring, .. } = setup();
            match on_runtime(format, super::readiness::snapshot(&dirs, &keyring)) {
                Ok(readiness) => {
                    put(&json!(readiness).to_string());
                    ExitCode::SUCCESS
                }
                Err(code) => code,
            }
        }
        Sub::Serve(ServeArgs {
            detached,
            at_login,
            endpoint,
            #[cfg(windows)]
                line: token,
            ..
        }) => {
            let starter = detached.then_some(Starter {
                #[cfg(windows)]
                token,
            });
            // Before a thread is started or a file is opened.
            if detached && let Err(error) = launch::detach() {
                return not_ready(
                    format,
                    starter.as_ref(),
                    "internal",
                    &format!("The service could not leave the terminal: {error}"),
                );
            }
            serve(format, starter.as_ref(), at_login, with(setup(), endpoint))
        }
        Sub::Service { command } => {
            fn dir(endpoint: Option<PathBuf>, setup: impl FnOnce() -> Setup) -> PathBuf {
                endpoint.unwrap_or_else(|| setup().endpoint)
            }
            let entry = match command {
                ServiceSub::Start(of) => return start_command(format, &dir(of.endpoint, setup)),
                ServiceSub::Status(of) => {
                    if let Some(dir) = of.endpoint {
                        let nothing = async { Startup::unknown(Problem::NotAsked) };
                        return status(format, &dir, nothing);
                    }
                    let Setup { dirs, endpoint, .. } = setup();
                    let startup = async { inspected(move || login(&dirs)).await.startup };
                    return status(format, &endpoint, startup);
                }
                ServiceSub::Stop(of) => return stop_command(format, &dir(of.endpoint, setup)),
                ServiceSub::Restart(of) => {
                    return restart_command(format, &dir(of.endpoint, setup));
                }
                ServiceSub::Install(_) => startup::Command::Install,
                ServiceSub::Enable(_) => startup::Command::Enable,
                ServiceSub::Disable(_) => startup::Command::Disable,
                ServiceSub::Uninstall(removed) => {
                    let setup = setup();
                    let login = login(&setup.dirs);
                    let done = match removed.of_this_copy {
                        true => login.removes_own(),
                        false => login.does(startup::Command::Uninstall, None),
                    };
                    return at_login(format, done, None);
                }
            };
            let setup = setup();
            let done = login(&setup.dirs).does(entry, None);
            // What a service would find now, once it is turned on.
            let starts = entry == startup::Command::Enable;
            at_login(format, done, starts.then_some(&setup))
        }
        _ => failed(
            format,
            &Failed::new("internal", "That is no command of the service."),
        ),
    }
}

fn with(mut setup: Setup, endpoint: Option<PathBuf>) -> Setup {
    if let Some(dir) = endpoint {
        setup.endpoint = dir;
    }
    setup
}

/// Runs `work` on a runtime for one command. Another start's threads are
/// not waited for.
fn on_runtime<T>(format: Format, work: impl Future<Output = T>) -> Result<T, ExitCode> {
    match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => {
            let done = runtime.block_on(work);
            runtime.shutdown_background();
            Ok(done)
        }
        Err(error) => Err(failed(
            format,
            &Failed::new("internal", format!("could not start: {error}")),
        )),
    }
}

/// Says why the service does not run: to the start that launched it, on its
/// pipe, or on stderr.
fn not_ready(format: Format, starter: Option<&Starter>, code: &str, message: &str) -> ExitCode {
    refused(format, starter, code, message, None)
}

/// [`not_ready`], with what was found of the approvals where that is why.
fn refused(
    format: Format,
    starter: Option<&Starter>,
    code: &str,
    message: &str,
    readiness: Option<Readiness>,
) -> ExitCode {
    if let Some(starter) = starter {
        starter.tell(&Said::NotReady {
            code: code.to_owned(),
            message: message.to_owned(),
            readiness,
        });
        return ExitCode::from(crate::cli::exit_code(code));
    }
    failed(format, &found(Failed::new(code, message), readiness))
}

/// `failed`, with `readiness` beside it.
fn found(failed: Failed, readiness: Option<Readiness>) -> Failed {
    match readiness {
        Some(readiness) => failed.with("readiness", json!(readiness)),
        None => failed,
    }
}

/// Writes `text` on stdout. Whoever read it may be gone, which is no
/// failure of the service's.
pub(super) fn put(text: &str) {
    let mut stdout = std::io::stdout().lock();
    let _ = writeln!(stdout, "{text}").and_then(|()| stdout.flush());
}

/// `tabletist serve`.
fn serve(format: Format, starter: Option<&Starter>, at_login: bool, setup: Setup) -> ExitCode {
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .thread_name("tabletist-serve")
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            let message = format!("The service could not start: {error}");
            return not_ready(format, starter, "internal", &message);
        }
    };
    let dirs = setup.dirs.clone();
    // Private to the user, before anything is written in them.
    if dirs.ensure().is_err() {
        let message = "Tabletist's folders could not be made.";
        return not_ready(format, starter, "internal", message);
    }
    // Files connections, as the window has them.
    tabletist_db::set_extension_directory(dirs.duckdb_extensions_dir());
    tabletist_db::files::set_home(dirs.home.clone());
    let dir = setup.endpoint.clone();
    let ended = runtime.block_on(async {
        let stop = match told_to_stop() {
            Ok(stop) => stop,
            Err(error) => return Ended::Failed(format!("signals cannot be waited for: {error}")),
        };
        let ready = |status: &Status| {
            if let Some(starter) = starter {
                starter.tell(&Said::Ready {
                    instance: status.instance.clone(),
                });
                return;
            }
            let (result, text) = match status.why {
                None => (
                    "serving",
                    "Tabletist serves programs, until this command is stopped.".to_owned(),
                ),
                // Only where it was started at login.
                Some(why) => (
                    "paused",
                    format!(
                        "Tabletist is paused, and looks again by itself until this command is \
                         stopped. {}",
                        why.said()
                    ),
                ),
            };
            let body = json!({ "result": result, "service": status });
            said(format, body, &text);
        };
        run(setup, at_login, stop, ready).await
    });
    let code = match ended {
        Ended::Stopped => ExitCode::SUCCESS,
        Ended::Interrupted if starter.is_some() => ExitCode::from(exit::INTERRUPTED),
        Ended::Interrupted => failed(
            format,
            &Failed::new("interrupted", "Stopped before it was ready."),
        ),
        Ended::Owned if starter.is_some() => not_ready(format, starter, OWNED, ""),
        Ended::Owned => match runtime.block_on(find(&dir)) {
            Ok(found) => {
                let (code, message) = owned(&found);
                not_ready(format, starter, code, &message)
            }
            Err(_) => not_ready(format, starter, "inaccessible", INACCESSIBLE),
        },
        Ended::Refused(why, detail) => {
            let readiness = Readiness::Refused { why, detail };
            let words = readiness.said();
            refused(format, starter, why.code(), words, Some(readiness))
        }
        Ended::Failed(why) => {
            let message = format!("The service could not start: {why}.");
            not_ready(format, starter, "unavailable", &message)
        }
    };
    // A keyring that does not answer holds a thread, and is not waited for.
    runtime.shutdown_timeout(std::time::Duration::from_secs(1));
    code
}

/// Ends when the system or the terminal asks this process to end.
#[cfg(unix)]
fn told_to_stop() -> std::io::Result<impl Future<Output = ()>> {
    use tokio::signal::unix::{SignalKind, signal};
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut terminate = signal(SignalKind::terminate())?;
    let mut hangup = signal(SignalKind::hangup())?;
    Ok(async move {
        tokio::select! {
            _ = interrupt.recv() => {}
            _ = terminate.recv() => {}
            _ = hangup.recv() => {}
        }
    })
}

/// Ends when the system or the console asks this process to end.
#[cfg(windows)]
fn told_to_stop() -> std::io::Result<impl Future<Output = ()>> {
    use tokio::signal::windows::{ctrl_break, ctrl_c, ctrl_close, ctrl_logoff, ctrl_shutdown};
    let mut interrupt = ctrl_c()?;
    let mut broke = ctrl_break()?;
    let mut close = ctrl_close()?;
    let mut logoff = ctrl_logoff()?;
    let mut shutdown = ctrl_shutdown()?;
    Ok(async move {
        tokio::select! {
            _ = interrupt.recv() => {}
            _ = broke.recv() => {}
            _ = close.recv() => {}
            _ = logoff.recv() => {}
            _ = shutdown.recv() => {}
        }
    })
}

/// `body` with the shape's version, on one line.
fn answer(mut body: Json) -> String {
    if let Json::Object(map) = &mut body {
        map.insert("schema_version".into(), json!(SCHEMA_VERSION));
    }
    body.to_string()
}

/// Writes an answer: `body` as JSON, else `text`.
fn said(format: Format, body: Json, text: &str) -> ExitCode {
    match format {
        Format::Json | Format::Jsonl => put(&answer(body)),
        Format::Table | Format::Csv => put(text),
    }
    ExitCode::SUCCESS
}

const INACCESSIBLE: &str = "Something holds Tabletist's folder and does not answer. It was left \
alone. Quit Tabletist if it is open, then try again.";

/// Why an owner that was found is in the way, by its code.
fn owned(found: &Found) -> (&'static str, String) {
    match found {
        Found::Background(_) => (
            "already_running",
            "The background service is running already. `tabletist service status` says how \
             it is."
                .to_owned(),
        ),
        Found::Embedded { .. } => (
            "desktop_serving",
            "An open Tabletist serves programs itself, and was left alone. Quit it, or turn \
             off Allow programmatic access in its Settings › Agents & CLI, then try again."
                .to_owned(),
        ),
        Found::Incompatible { version, .. } => (
            "incompatible",
            format!(
                "The background service that is running is of another version, {version}, and \
                 was left alone. This is {}. Use the tabletist that started it.",
                env!("CARGO_PKG_VERSION")
            ),
        ),
        Found::Inaccessible | Found::Stopped => ("inaccessible", INACCESSIBLE.to_owned()),
    }
}

fn in_the_way(found: &Found) -> Failed {
    let (code, message) = owned(found);
    Failed::new(code, message)
}

/// The system would not say: nothing is claimed.
fn untold(error: &std::io::Error) -> Failed {
    Failed::new(
        "internal",
        format!("The service's state could not be told: {}.", error.kind()),
    )
}

/// Starts the service in `dir` for a window, or finds it running.
pub async fn start(dir: &Path) -> Asked {
    let started = launch::start(dir).await;
    let readiness = match &started {
        Ok(Started::NotReady { readiness, .. }) => *readiness,
        Ok(_) | Err(_) => None,
    };
    match started.map(began) {
        Ok(Ok(_)) => Asked::Done,
        Ok(Err(failed)) => Asked::Not(failed.message, readiness),
        Err(error) => Asked::Not(untold(&error).message, None),
    }
}

/// Stops the service in `dir` for a window, which showed the run `instance`.
pub async fn stop(dir: &Path, instance: Option<&str>) -> Asked {
    match launch::stop(dir, instance).await.map(ended) {
        Ok(Ok(_)) => Asked::Done,
        Ok(Err(failed)) => Asked::Not(failed.message, None),
        Err(error) => Asked::Not(untold(&error).message, None),
    }
}

/// How a start went, as the command says it.
pub(super) fn began(started: Started) -> Result<(&'static str, Box<Status>), Failed> {
    match started {
        Started::Anew(status) => Ok(("started", status)),
        Started::AlreadyRunning(status) => Ok(("already_running", status)),
        Started::Conflict(found) => Err(in_the_way(&found)),
        Started::NotReady {
            code,
            message,
            readiness,
        } => Err(found(Failed::new(&code, message), readiness)),
        Started::TimedOut => Err(Failed::new(
            "start_timeout",
            "The service was not ready in 15 seconds, and what was started is ended. \
             The system keyring may not be answering.",
        )),
    }
}

/// `tabletist service start`.
fn start_command(format: Format, dir: &Path) -> ExitCode {
    let (result, status) = match on_runtime(format, launch::start(dir)) {
        Ok(Ok(started)) => match began(started) {
            Ok(started) => started,
            Err(why) => return failed(format, &why),
        },
        Ok(Err(error)) => return failed(format, &untold(&error)),
        Err(code) => return code,
    };
    say_no_display();
    let mut text = match result {
        "started" => "The background service is started.",
        _ => "The background service is running already.",
    }
    .to_owned();
    if let Some(why) = status.why {
        text = format!("{text} It is paused: {}", why.said());
    }
    said(
        format,
        json!({ "result": result, "service": status }),
        &text,
    )
}

/// Beside the answer of a command that started a service where it matters.
fn say_no_display() {
    if no_display() {
        let _ = writeln!(
            std::io::stderr(),
            "tabletist: there is no display here, so this service cannot open a window to \
             review proposed changes. Start it from the desktop session for that."
        );
    }
}

/// Whether this session has no display to open a window on (Linux).
pub(super) fn no_display() -> bool {
    let set = |name: &str| std::env::var_os(name).is_some_and(|value| !value.is_empty());
    cfg!(target_os = "linux") && !set("WAYLAND_DISPLAY") && !set("DISPLAY")
}

/// `tabletist service status`. Who serves is found first, and whatever
/// `startup` comes to changes neither that nor the exit code.
fn status(format: Format, dir: &Path, startup: impl Future<Output = Startup>) -> ExitCode {
    let looked = on_runtime(format, async {
        let found = find(dir).await?;
        Ok((Owned::from(found), startup.await))
    });
    let (owned, startup) = match looked {
        Ok(Ok(looked)) => looked,
        Ok(Err(error)) => return failed(format, &untold(&error)),
        Err(code) => return code,
    };
    let text = [vec![text_of(&owned)], startup.lines()].concat().join("\n");
    said(format, status_body(&owned, &startup), &text)
}

/// The keys there always were, and `startup` beside them.
fn status_body(owned: &Owned, startup: &Startup) -> Json {
    let mut body = json!(owned);
    body["startup"] = json!(startup);
    body
}

/// The owner, in lines for a person.
fn text_of(owned: &Owned) -> String {
    let mut lines = vec![format!(
        "state           {}",
        match owned.state.as_str() {
            "background" => "the background service runs",
            "embedded" => "an open Tabletist serves programs itself",
            "stopped" => "nothing serves programs",
            "incompatible" => "a background service of another version runs",
            _ => "something holds Tabletist's folder and does not answer",
        }
    )];
    if let Some(version) = &owned.version {
        lines.push(format!("version         {version}"));
    }
    let Some(service) = &owned.service else {
        return lines.join("\n");
    };
    let doing = match service.state {
        State::Serving => "yes".to_owned(),
        State::Stopping => "no: it is stopping".to_owned(),
        State::Paused => match service.why {
            Some(why) => format!("no: {}", why.said()),
            None => "no".to_owned(),
        },
    };
    lines.push(format!("serving         {doing}"));
    if service.why == Some(Why::ApprovalsUnverified) {
        lines.push("more            `tabletist doctor` looks for the reason".to_owned());
    }
    lines.push(format!("sessions        {}", service.sessions));
    lines.push(format!("calls           {}", service.calls));
    lines.push(format!("proposals       {}", service.proposals_pending));
    lines.push(format!("windows         {}", service.desktops));
    lines.push(format!(
        "review          {}",
        match service.review_why {
            None if service.review_available => "a window can be opened",
            None => "no window can be opened",
            Some(ReviewCode::NotSupported) => "not possible with the service on this system",
            Some(ReviewCode::NoDisplay) =>
                "not possible: the service was started with no display, so start it again from \
                 a desktop session",
        }
    ));
    if service.withdrawal_unsaved {
        lines.push(format!("warning         {}", Why::WithdrawalUnsaved.said()));
    }
    lines.join("\n")
}

/// How a stop went, as JSON and in words.
fn ended(stopped: Stopped) -> Result<(serde_json::Value, String), Failed> {
    match stopped {
        Stopped::Ended(counts) => Ok(with_it(counts)),
        Stopped::NotRunning => Ok((
            json!({ "result": "not_running" }),
            "The background service is not running.".to_owned(),
        )),
        Stopped::Replaced => Err(Failed::new(
            "replaced",
            "Another run of the service took its place since. That one was not stopped.",
        )),
        Stopped::Conflict(found) => Err(in_the_way(&found)),
        Stopped::TimedOut => Err(Failed::new(
            "stop_timeout",
            "The service was asked to stop and still runs after 15 seconds. Nothing was \
             ended by force.",
        )),
    }
}

/// What to do about a write that was under way: its end is in the log only
/// where the log could still be written.
const READ_THE_ROWS: &str = "A write under way may have been saved, and the log of calls may \
                             not say. Read the rows before the change is proposed again.";

/// What ended with the service. Where it did not say, that is said, and no
/// count is made up.
fn with_it(counts: Option<Counts>) -> (serde_json::Value, String) {
    let body = json!({
        "result": "stopped",
        "sessions": counts.map(|counts| counts.sessions),
        "discarded": counts.map(|counts| counts.discarded),
        "executing": counts.map(|counts| counts.executing),
    });
    let mut text = "The background service is stopped.".to_owned();
    let Some(counts) = counts else {
        let unknown = "It did not say what ended with it: proposals that waited are discarded.";
        return (body, format!("{text} {unknown} {READ_THE_ROWS}"));
    };
    if counts.discarded > 0 {
        text = format!("{text} Proposals discarded: {}.", counts.discarded);
    }
    if counts.executing > 0 {
        text = format!(
            "{text} Writes under way when it stopped: {}. {READ_THE_ROWS}",
            counts.executing
        );
    }
    (body, text)
}

/// `tabletist service stop`.
fn stop_command(format: Format, dir: &Path) -> ExitCode {
    let stopped = match on_runtime(format, launch::stop(dir, None)) {
        Ok(Ok(stopped)) => stopped,
        Ok(Err(error)) => return failed(format, &untold(&error)),
        Err(code) => return code,
    };
    match ended(stopped) {
        Ok((body, text)) => said(format, body, &text),
        Err(why) => failed(format, &why),
    }
}

/// How a restart went, as JSON and in words.
fn renewed(restarted: Restarted) -> Result<(Json, String), Failed> {
    let refused = |code, message: &str| Err(Failed::new(code, message));
    match restarted {
        Restarted::Anew { status, left } => {
            let mut text = "The background service is started again.".to_owned();
            if left.desktops > 0 {
                text = format!(
                    "{text} Windows that were attached to the old one, and stay open beside this \
                     one: {}.",
                    left.desktops
                );
            }
            if let Some(why) = status.why {
                text = format!("{text} It is paused: {}", why.said());
            }
            let body = json!({
                "result": "restarted",
                "service": status,
                "sessions": left.sessions,
                "desktops": left.desktops,
            });
            Ok((body, text))
        }
        Restarted::NotRunning => refused(
            "not_running",
            "The background service is not running. `tabletist service start` starts it.",
        ),
        Restarted::Busy(busy) => Err(Failed::new("service_busy", at_work(busy))),
        Restarted::TooOld { version } => Err(Failed::new(
            "app_too_old",
            format!(
                "The background service that runs is of version {version}, which cannot say \
                 whether programs have work in it. It was left running. Run `tabletist service \
                 stop` and then `tabletist service start`: the stop discards the proposals nobody \
                 has approved."
            ),
        )),
        Restarted::Conflict(found) => Err(in_the_way(&found)),
        Restarted::NotAnswered => refused(
            "no_answer",
            "The service did not answer, and may have stopped since. No other was started. \
             `tabletist service status` says how it is.",
        ),
        Restarted::EndedElsewhere => refused(
            "service_stopping",
            "Something else was stopping the service already. No other was started. `tabletist \
             service status` says how it is.",
        ),
        Restarted::Replaced => refused(
            "replaced",
            "Another run of the service took its place meanwhile. That one was left alone.",
        ),
        Restarted::StillEnding => refused(
            "stop_timeout",
            "The service stops, and still holds its folder after 15 seconds. No other was \
             started, and nothing was ended by force. Run `tabletist service start` once \
             `tabletist service status` says that nothing serves programs.",
        ),
        Restarted::NotStarted {
            code,
            message,
            readiness,
        } => {
            let message =
                format!("{message} The old service had stopped by then, so none runs now.");
            Err(found(Failed::new(&code, message), readiness))
        }
    }
}

/// What holds a restart up, and what the person can do.
fn at_work(busy: Busy) -> String {
    let mut parts = vec!["The service was left running.".to_owned()];
    if busy.calls > 0 {
        parts.push(format!(
            "Calls of programs that run: {}. Try again once they end.",
            busy.calls
        ));
    }
    if busy.pending > 0 {
        parts.push(format!(
            "Proposed changes that nobody has answered: {}. Approve or reject them in Tabletist \
             first: a restart would lose them.",
            busy.pending
        ));
    }
    if busy.executing > 0 {
        parts.push(format!(
            "Approved writes under way: {}. Try again once they end.",
            busy.executing
        ));
    }
    if busy.withdrawal_unsaved {
        parts.push(
            "Access was taken away and that could not be saved yet: a new service would not know. \
             Unlock the keyring, and check that Tabletist's folder can be written."
                .to_owned(),
        );
    }
    parts.join(" ")
}

/// `tabletist service restart`.
fn restart_command(format: Format, dir: &Path) -> ExitCode {
    let restarted = match on_runtime(format, launch::restart(dir, None)) {
        Ok(Ok(restarted)) => restarted,
        Ok(Err(error)) => return failed(format, &untold(&error)),
        Err(code) => return code,
    };
    match renewed(restarted) {
        Ok((body, text)) => {
            say_no_display();
            said(format, body, &text)
        }
        Err(why) => failed(format, &why),
    }
}

/// `tabletist service install`, `enable`, `disable` and `uninstall`. None of
/// them asks a service anything, and only a person's command comes here: no
/// program has a request for it. `check`: whether a service could start is
/// looked at and told as well.
fn at_login(format: Format, done: Result<Done, Undone>, check: Option<&Setup>) -> ExitCode {
    let done = match done {
        Ok(done) => done,
        Err(why) => {
            let why = Failed::new(why.code, why.message).with("startup", json!(why.now.startup));
            return failed(format, &why);
        }
    };
    let first = match (done.result, done.entry) {
        ("installed", "repaired") => {
            "The entry for start at login is this Tabletist's now, turned off."
        }
        ("installed", _) => "Start at login is prepared, and turned off.",
        ("enabled", "prepared") => "Start at login is prepared and turned on.",
        ("enabled", "repaired") => {
            "The entry for start at login is this Tabletist's now, turned on."
        }
        ("enabled", _) => "Start at login is turned on.",
        ("disabled", _) => "Start at login is turned off. A service that runs goes on.",
        ("uninstalled", _) => {
            "Start at login is turned off and removed. A service that runs goes on."
        }
        _ => "Nothing had to be changed.",
    };
    let mut lines = vec![first.to_owned()];
    lines.extend(done.now.startup.lines());
    let mut body = json!({
        "result": done.result,
        "entry": done.entry,
        "startup": done.now.startup,
    });
    // It is on by then, and stays so, whatever this finds. It is this
    // program that looks, whose path the entry names: nothing is run by a
    // path that was read.
    if let Some(setup) = check {
        let checked = match on_runtime(format, readiness::check(&setup.dirs, &setup.keyring)) {
            Ok(checked) => checked,
            Err(code) => return code,
        };
        lines.push(format!("a service now   {}", checked.readiness.said()));
        body["readiness"] = json!(checked);
    }
    said(format, body, &lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stop_says_what_ended_with_it_and_says_where_it_does_not_know() {
        let (body, text) = ended(Stopped::Ended(Some(Counts {
            sessions: 2,
            discarded: 1,
            executing: 3,
        })))
        .ok()
        .unwrap();
        let counts = json!({
            "result": "stopped", "sessions": 2, "discarded": 1, "executing": 3,
        });
        assert_eq!(body, counts);
        assert!(text.contains("Proposals discarded: 1."), "{text}");
        assert!(text.contains("when it stopped: 3."), "{text}");
        let none = Counts {
            sessions: 0,
            discarded: 0,
            executing: 0,
        };
        let (body, text) = ended(Stopped::Ended(Some(none))).ok().unwrap();
        assert_eq!(
            (&body["sessions"], &body["discarded"]),
            (&json!(0), &json!(0))
        );
        assert_eq!(text, "The background service is stopped.");
        let (body, text) = ended(Stopped::Ended(None)).ok().unwrap();
        let unknown = json!({
            "result": "stopped", "sessions": null, "discarded": null, "executing": null,
        });
        assert_eq!(body, unknown);
        assert!(text.contains("did not say what ended with it"), "{text}");
    }

    /// The log's own writes may fail, or be cut off with the service: with
    /// counts or without, it is not said to settle how a write ended.
    #[test]
    fn a_stop_with_writes_under_way_sends_the_person_to_the_rows() {
        let counts = |executing| Counts {
            sessions: 0,
            discarded: 0,
            executing,
        };
        for told in [None, Some(counts(3))] {
            let (_, text) = ended(Stopped::Ended(told)).ok().unwrap();
            assert!(!text.contains("log of calls says"), "{text}");
            assert!(text.ends_with(READ_THE_ROWS), "{text}");
        }
        assert!(READ_THE_ROWS.contains("may have been saved"));
        assert!(READ_THE_ROWS.contains("Read the rows before"));
        // Nothing was being written: there is nothing to read.
        let (_, text) = ended(Stopped::Ended(Some(counts(0)))).ok().unwrap();
        assert!(!text.contains(READ_THE_ROWS), "{text}");
    }
}
