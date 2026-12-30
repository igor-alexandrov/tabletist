//! `tabletist doctor`: whether the command line can read through the
//! running app, and what to do where it cannot. It reads the settings and
//! the administrator's policy and asks the app how many connections the
//! caller may use. It opens no database, reads no password, connects to
//! nothing but the app's own endpoint, writes no file, and prints no key:
//! it can run with the app closed, and runs the same for Settings' Test
//! command line.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tabletist_access::wire::{self, Request, Response};
use tokio::time::Instant;

use super::{Failed, Format, Outcome, exit};
#[cfg(any(unix, windows))]
use crate::{
    paths::AppDirs,
    secrets::Keyring,
    service::Owned,
    service::readiness::{self, Checked, Readiness},
    startup::Problem,
    startup::login::{Login, Startup, inspected_within},
};

/// Nothing serves programs on this system (`endpoint::AVAILABLE`).
#[cfg(not(any(unix, windows)))]
type Owned = String;
#[cfg(not(any(unix, windows)))]
type Startup = String;
#[cfg(not(any(unix, windows)))]
type Checked = String;

/// The version of the report's shape: a field taken away or changed in
/// meaning is a new one.
pub const SCHEMA_VERSION: u32 = 1;

/// What the report comes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// The app answers, and the caller may use at least one connection.
    Ready,
    /// The app answers, and no connection is open to programmatic access.
    NoConnections,
    /// The settings turn programmatic access off.
    AccessOff,
    /// The administrator's policy turns it off.
    PolicyOff,
    /// Nothing answers: the app is not running.
    NotRunning,
    /// The app answers in a protocol this command line does not speak.
    Incompatible,
    /// Something answered, and not as the app does.
    Unreachable,
}

impl Status {
    /// The command's exit code: 0 when ready, 4 with nothing to use, 3
    /// with nothing to ask.
    pub fn exit_code(self) -> u8 {
        match self {
            Self::Ready => exit::OK,
            Self::NoConnections => exit::UNKNOWN,
            Self::AccessOff
            | Self::PolicyOff
            | Self::NotRunning
            | Self::Incompatible
            | Self::Unreachable => exit::UNAVAILABLE,
        }
    }
}

/// What the app said, where it answered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct App {
    /// Whether it answered at its endpoint and proved it holds its key.
    pub reached: bool,
    /// Its version, where it said it.
    pub version: Option<String>,
    /// How many connections the caller may use, where it said.
    pub connections: Option<usize>,
    /// How many of them programs may propose changes on, where it said
    /// (an app of protocol revision 4 or later).
    #[serde(default)]
    pub proposals: Option<usize>,
    /// How many of them are Redis connections, whose keys the caller may
    /// read, where there is one (protocol revision 5 or later).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub redis: Option<usize>,
    /// Why it could not be asked: the command line's error code.
    pub problem: Option<String>,
}

/// Everything the doctor found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    pub schema_version: u32,
    pub status: Status,
    /// This command line's version.
    pub version: String,
    /// The system and the processor, as Rust names them.
    pub platform: String,
    /// Where this program is, where the system says.
    pub executable: Option<String>,
    /// The protocol and revision this command line speaks.
    pub protocol: u32,
    pub revision: u32,
    /// Whether the settings allow programmatic access: None where they
    /// could not be read.
    pub access_enabled: Option<bool>,
    /// Whether the administrator's policy allows it.
    pub policy_allows: bool,
    pub app: App,
    /// Who serves programs: the background service, an open Tabletist, or
    /// nobody. None where that could not be told.
    #[serde(default)]
    pub service: Option<Owned>,
    /// Whether the system starts the service at login. It changes nothing
    /// else of the report.
    #[serde(default)]
    pub startup: Option<Startup>,
    /// What a check finds now of what the person approved: whether a service
    /// could verify it. Made where programs' access is on and no service
    /// serves, and no word of a service that runs.
    #[serde(default)]
    pub readiness: Option<Checked>,
    /// What the person can do, in order.
    pub actions: Vec<String>,
}

/// What the doctor reads, apart from what it asks the app: for tests.
pub struct Places {
    pub settings: PathBuf,
    pub managed: Option<PathBuf>,
    pub endpoint: PathBuf,
    /// The person's own, to look at start at login and at the approvals.
    /// With none neither is looked at.
    #[cfg(any(unix, windows))]
    pub own: Option<Own>,
}

/// Each is made only where it is to be asked.
#[cfg(any(unix, windows))]
#[derive(Clone)]
pub struct Own {
    pub dirs: AppDirs,
    pub keyring: fn(&AppDirs) -> Keyring,
    pub login: fn(&AppDirs) -> Login,
}

impl Places {
    /// The app's own.
    pub fn discover() -> Self {
        let dirs = crate::paths::AppDirs::discover();
        Self {
            settings: dirs.settings_file(),
            managed: dirs.managed.clone(),
            endpoint: dirs.agents_dir(),
            #[cfg(any(unix, windows))]
            own: Some(Own {
                dirs,
                keyring: |_| Keyring::native(),
                login: Login::native,
            }),
        }
    }
}

/// How long the whole may take where start at login and the approvals are
/// looked at: those two get what is left of it. What a person asks first, who
/// serves, has its own limits and is said whatever became of them. Settings'
/// Test command line waits longer than this.
pub const TIME: Duration = Duration::from_secs(7);

/// Start at login, and what a check of the approvals finds where it says
/// anything: both at once, neither past `until`.
#[cfg(any(unix, windows))]
async fn own(own: Option<&Own>, checks: bool, until: Instant) -> (Startup, Option<Checked>) {
    let Some(own) = own else {
        return (Startup::unknown(Problem::NotAsked), None);
    };
    let (login, dirs) = (own.login, own.dirs.clone());
    let left = until.saturating_duration_since(Instant::now());
    let check = async {
        match checks {
            true => {
                let keyring = (own.keyring)(&own.dirs);
                Some(readiness::check_within(&own.dirs, &keyring, left).await)
            }
            false => None,
        }
    };
    let (seen, checked) = tokio::join!(inspected_within(move || login(&dirs), left), check);
    (seen.startup, checked)
}

/// Whether `settings.toml` turns programmatic access on: its `[mcp]
/// enabled`, the name it had when MCP was the only way in. Off where the
/// file or the key is not there, as the app has it. None where the file
/// could not be read: nothing of it is changed or put aside here, as the
/// app does with a file it cannot read.
pub fn access_enabled(settings: &Path) -> Option<bool> {
    let text = match std::fs::read_to_string(settings) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Some(false),
        Err(_) => return None,
    };
    let table: toml::Table = toml::from_str(&text).ok()?;
    match table.get("mcp").and_then(|mcp| mcp.get("enabled")) {
        Some(toml::Value::Boolean(on)) => Some(*on),
        Some(_) => None,
        None => Some(false),
    }
}

/// Finds what it can, and asks the app at `places.endpoint`.
pub async fn examine(places: &Places) -> Report {
    examine_until(places, Instant::now() + TIME).await
}

async fn examine_until(places: &Places, until: Instant) -> Report {
    let access_enabled = access_enabled(&places.settings);
    let policy_allows = crate::managed::Managed::load(places.managed.as_deref()).server_allowed();
    let app = app_of(super::ask(&places.endpoint, &Request::Status).await);
    let status = status(access_enabled, policy_allows, &app);
    #[cfg(any(unix, windows))]
    let service = crate::service::find(&places.endpoint)
        .await
        .ok()
        .map(Owned::from);
    #[cfg(any(unix, windows))]
    let (startup, readiness) = {
        let idle = service.as_ref().is_some_and(|owned| {
            let paused = |service: &crate::control::Status| service.why.is_some();
            owned.state == "stopped" || owned.service.as_ref().is_some_and(paused)
        });
        let checks = idle && access_enabled == Some(true) && policy_allows;
        let (startup, readiness) = own(places.own.as_ref(), checks, until).await;
        (Some(startup), readiness)
    };
    #[cfg(not(any(unix, windows)))]
    let (service, startup, readiness, _) = (None, None, None, until);
    let mut report = Report {
        schema_version: SCHEMA_VERSION,
        status,
        version: env!("CARGO_PKG_VERSION").to_owned(),
        platform: format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH),
        executable: std::env::current_exe()
            .ok()
            .map(|path| path.display().to_string()),
        protocol: wire::PROTOCOL,
        revision: wire::REVISION,
        access_enabled,
        policy_allows,
        app,
        service,
        startup,
        readiness,
        actions: Vec::new(),
    };
    report.actions = actions(&report);
    #[cfg(any(unix, windows))]
    if let Some(Checked {
        readiness: refused @ Readiness::Refused { .. },
        ..
    }) = &report.readiness
        && !report.actions.iter().any(|action| action == refused.said())
    {
        report.actions.push(refused.said().to_owned());
    }
    report
}

/// What the report says of the app, from what asking it for its status
/// came to.
fn app_of(asked: Outcome) -> App {
    match asked {
        Outcome::Answered(response) => match *response {
            Response::Status {
                version,
                connections,
                proposals,
                redis,
            } => App {
                reached: true,
                version: Some(version),
                connections: Some(connections),
                proposals,
                redis,
                problem: None,
            },
            Response::Refused { code, .. } => App {
                reached: true,
                version: None,
                connections: None,
                proposals: None,
                redis: None,
                problem: Some(code),
            },
            _ => App {
                reached: true,
                version: None,
                connections: None,
                proposals: None,
                redis: None,
                problem: Some("transport".to_owned()),
            },
        },
        // Whether the app proved its key before the failure, whatever the
        // failure was: a code such as no_answer comes either side of it.
        Outcome::Failed(Failed { code, .. }) => App {
            reached: false,
            version: None,
            connections: None,
            proposals: None,
            redis: None,
            problem: Some(code),
        },
        Outcome::Broke(Failed { code, .. }) => App {
            reached: true,
            version: None,
            connections: None,
            proposals: None,
            redis: None,
            problem: Some(code),
        },
        Outcome::Interrupted => App {
            reached: false,
            version: None,
            connections: None,
            proposals: None,
            redis: None,
            problem: Some("cancelled".to_owned()),
        },
    }
}

/// What the findings come to.
fn status(access: Option<bool>, policy_allows: bool, app: &App) -> Status {
    if let Some(connections) = app.connections {
        return match connections {
            0 => Status::NoConnections,
            _ => Status::Ready,
        };
    }
    match app.problem.as_deref() {
        Some("app_too_old" | "app_too_new") => Status::Incompatible,
        // An app that proved its key runs, whatever broke after.
        Some("not_running") if app.reached => Status::Unreachable,
        Some("not_running") if !policy_allows => Status::PolicyOff,
        Some("not_running") if access == Some(false) => Status::AccessOff,
        Some("not_running") => Status::NotRunning,
        _ => Status::Unreachable,
    }
}

/// What the person can do about `report`.
fn actions(report: &Report) -> Vec<String> {
    let mut actions = Vec::new();
    match report.status {
        Status::Ready => {}
        Status::NoConnections => actions.push(
            "Open a connection to programmatic access: in Tabletist, edit it, and set its \
             Agents access to Read."
                .to_owned(),
        ),
        Status::AccessOff => actions.push(
            "Turn on Allow programmatic access in Tabletist's Settings › Agents & CLI.".to_owned(),
        ),
        Status::PolicyOff => actions.push(
            "Your administrator's policy turns programmatic access off: ask your administrator."
                .to_owned(),
        ),
        Status::NotRunning => {
            #[cfg(any(unix, windows))]
            if let Some(why) = paused(report) {
                actions.push(why.said().to_owned());
                return actions;
            }
            actions.push("Open Tabletist, and keep it open.".to_owned());
            actions.push(
                "Or, to serve programs with no window, run `tabletist service start` yourself."
                    .to_owned(),
            );
            // An open window may serve nothing, which is not seen from here.
            actions.push(
                "If Tabletist is already open, check the status and any recovery instructions in \
                 Settings › Agents & CLI."
                    .to_owned(),
            );
        }
        Status::Incompatible => actions.push(
            "Run the tabletist program that came with the app that is running, or update \
             Tabletist and open it again."
                .to_owned(),
        ),
        Status::Unreachable => actions.push(
            "Quit Tabletist and open it again. If it goes on, see \
             https://igor.works/tabletist/command-line/#troubleshooting."
                .to_owned(),
        ),
    }
    if report.access_enabled.is_none() {
        actions.push(
            "Tabletist's settings.toml could not be read: open Tabletist to see why.".to_owned(),
        );
    }
    if let Some(app) = &report.app.version
        && app != &report.version
    {
        actions.push(format!(
            "This command line is {} and the app is {app}: use the one that came with the app.",
            report.version
        ));
    }
    actions
}

/// Why the background service serves nothing, where it runs and does not.
#[cfg(any(unix, windows))]
fn paused(report: &Report) -> Option<crate::control::Why> {
    report.service.as_ref()?.service.as_ref()?.why
}

/// A report as text, for a person.
pub fn text(report: &Report) -> String {
    let yes = |said: bool| if said { "yes" } else { "no" };
    let mut lines = vec![
        format!("status          {}", status_word(report.status)),
        format!("version         {}", report.version),
        format!("platform        {}", report.platform),
        format!(
            "executable      {}",
            report.executable.as_deref().unwrap_or("unknown")
        ),
        format!("protocol        {}.{}", report.protocol, report.revision),
        format!(
            "access          {}",
            match report.access_enabled {
                Some(on) => yes(on),
                None => "unknown (settings.toml could not be read)",
            }
        ),
        format!("policy allows   {}", yes(report.policy_allows)),
        format!("app reached     {}", yes(report.app.reached)),
    ];
    #[cfg(any(unix, windows))]
    if let Some(service) = &report.service {
        lines.push(format!("served by       {}", service.state));
    }
    #[cfg(any(unix, windows))]
    {
        lines.extend(report.startup.iter().flat_map(Startup::lines));
        if let Some(checked) = &report.readiness {
            // The words of a refusal are the action's.
            let found = match checked.readiness {
                Readiness::Refused { why, .. } => format!("refused ({})", why.code()),
                other => other.said().to_owned(),
            };
            lines.push(format!("a service now   {found}"));
        }
    }
    if let Some(version) = &report.app.version {
        lines.push(format!("app version     {version}"));
    }
    if let Some(connections) = report.app.connections {
        lines.push(format!("connections     {connections}"));
    }
    if let Some(proposals) = report.app.proposals {
        lines.push(format!("proposals       {proposals}"));
    }
    if let Some(redis) = report.app.redis {
        lines.push(format!("redis           {redis}"));
    }
    if let Some(problem) = &report.app.problem {
        lines.push(format!("problem         {problem}"));
    }
    for action in &report.actions {
        lines.push(format!("action          {action}"));
    }
    lines.join("\n")
}

/// The status as a word.
fn status_word(status: Status) -> &'static str {
    match status {
        Status::Ready => "ready",
        Status::NoConnections => "no connections open to programmatic access",
        Status::AccessOff => "programmatic access is off",
        Status::PolicyOff => "programmatic access is off by the administrator's policy",
        Status::NotRunning => "Tabletist is not running",
        Status::Incompatible => "the app speaks another version of the protocol",
        Status::Unreachable => "Tabletist could not be reached",
    }
}

/// Runs `tabletist doctor`, writing `format` (JSON or text), and ends with
/// the status's code.
pub fn main(format: Format, places: Places) -> ExitCode {
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            let failed = Failed::new("internal", format!("could not start: {error}"));
            return super::failed(format, &failed);
        }
    };
    let report = runtime.block_on(examine(&places));
    runtime.shutdown_background();
    let written = match format {
        Format::Json | Format::Jsonl => serde_json::to_string(&report).unwrap_or_default(),
        Format::Table | Format::Csv => text(&report),
    };
    match put(
        &mut std::io::stdout().lock(),
        &written,
        report.status.exit_code(),
    ) {
        Ok(code) => ExitCode::from(code),
        Err(error) => super::failed(
            format,
            &Failed::new("internal", format!("could not write the report: {error}")),
        ),
    }
}

/// Writes the report, `written`, and flushes it: the report's exit code,
/// `code`, where it was written or its reader went away (no failure), or
/// the error of any other write or flush.
fn put(out: &mut dyn Write, written: &str, code: u8) -> std::io::Result<u8> {
    match writeln!(out, "{written}").and_then(|()| out.flush()) {
        Ok(()) => Ok(code),
        Err(error) if error.kind() == std::io::ErrorKind::BrokenPipe => Ok(code),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Takes every write, and fails its flush with `kind`.
    struct FailsFlush(std::io::ErrorKind);

    impl Write for FailsFlush {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Err(self.0.into())
        }
    }

    #[test]
    fn a_flush_that_fails_is_a_failure_unless_the_reader_went_away() {
        // The report's own status stands where its reader went away.
        let put_with = |kind| put(&mut FailsFlush(kind), "{}", 3);
        assert_eq!(put_with(std::io::ErrorKind::BrokenPipe).unwrap(), 3);
        let failed = put_with(std::io::ErrorKind::StorageFull).unwrap_err();
        assert_eq!(failed.kind(), std::io::ErrorKind::StorageFull);
        // Written and flushed: the report's status.
        let mut out = Vec::new();
        assert_eq!(put(&mut out, "{}", 0).unwrap(), 0);
        assert_eq!(out, b"{}\n");
    }

    fn places(dir: &Path) -> Places {
        Places {
            settings: dir.join("settings.toml"),
            managed: Some(dir.join("managed.toml")),
            endpoint: dir.join("agents"),
            #[cfg(any(unix, windows))]
            own: None,
        }
    }

    #[test]
    fn the_setting_is_read_and_nothing_is_written() {
        let dir = tempfile::tempdir().unwrap();
        let settings = dir.path().join("settings.toml");
        assert_eq!(access_enabled(&settings), Some(false));
        std::fs::write(&settings, "[mcp]\nenabled = true\nlog_days = 30\n").unwrap();
        assert_eq!(access_enabled(&settings), Some(true));
        std::fs::write(&settings, "[mcp]\nlog_days = 30\n").unwrap();
        assert_eq!(access_enabled(&settings), Some(false));
        // A file the app would put aside is left where it is.
        std::fs::write(&settings, "[mcp\nenabled = true").unwrap();
        assert_eq!(access_enabled(&settings), None);
        assert_eq!(
            std::fs::read_to_string(&settings).unwrap(),
            "[mcp\nenabled = true"
        );
        let entries = std::fs::read_dir(dir.path()).unwrap().count();
        assert_eq!(entries, 1, "nothing was put aside or made");
    }

    #[tokio::test]
    async fn with_the_app_closed_it_says_what_to_do_and_exits_unavailable() {
        let dir = tempfile::tempdir().unwrap();
        let places = places(dir.path());
        let report = examine(&places).await;
        assert_eq!(report.status, Status::AccessOff);
        assert_eq!(report.status.exit_code(), 3);
        assert!(!report.app.reached);
        assert_eq!(report.app.problem.as_deref(), Some("not_running"));
        assert!(report.actions[0].contains("Allow programmatic access"));

        std::fs::write(&places.settings, "[mcp]\nenabled = true\n").unwrap();
        let report = examine(&places).await;
        assert_eq!(report.status, Status::NotRunning);
        assert_eq!(report.actions[0], "Open Tabletist, and keep it open.");
        // The other way is the person's to take, and nothing took it.
        assert!(report.actions[1].contains("`tabletist service start` yourself"));
        // It cannot tell a closed app from an open one that serves nothing.
        assert!(report.actions[2].starts_with("If Tabletist is already open, check the status"));
        assert_eq!(report.actions.len(), 3);
        assert_eq!(report.service.unwrap().state, "stopped");
        assert!(!places.endpoint.exists());

        std::fs::write(
            places.managed.as_ref().unwrap(),
            "version = 1\n[agents]\nallowed = false\n",
        )
        .unwrap();
        let report = examine(&places).await;
        assert_eq!(report.status, Status::PolicyOff);
    }

    /// Neither look comes back: what was found of who serves is said all the
    /// same and in time, also where nothing is left of it.
    #[cfg(any(unix, windows))]
    #[test]
    fn a_look_that_does_not_end_costs_no_other_finding() {
        use crate::secrets::{SecretError, SecretStore};
        use crate::startup::Unsuitable;
        use std::sync::atomic::{AtomicBool, Ordering};
        static OVER: AtomicBool = AtomicBool::new(false);
        /// Until the test is over, and for no longer than it can take.
        fn stuck() {
            let begun = std::time::Instant::now();
            while !OVER.load(Ordering::SeqCst) && begun.elapsed() < Duration::from_secs(30) {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        struct Stuck;
        impl SecretStore for Stuck {
            fn read(&mut self, _: &str) -> Result<Option<String>, SecretError> {
                stuck();
                Err(SecretError::Unavailable)
            }
            fn write(&mut self, _: &str, _: &str) -> Result<(), SecretError> {
                panic!("the doctor wrote to the keyring");
            }
            fn delete(&mut self, _: &str) -> Result<(), SecretError> {
                panic!("the doctor deleted from the keyring");
            }
        }
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        for left in [Duration::ZERO, Duration::from_millis(300)] {
            let dir = tempfile::tempdir().unwrap();
            let places = Places {
                own: Some(Own {
                    dirs: AppDirs::at(dir.path()),
                    keyring: |_| Keyring::start(Stuck),
                    login: |_| {
                        stuck();
                        Login::new(None, Err(Unsuitable::Gone), PathBuf::new())
                    },
                }),
                ..places(dir.path())
            };
            std::fs::write(&places.settings, "[mcp]\nenabled = true\n").unwrap();
            let begun = std::time::Instant::now();
            let report = runtime.block_on(async {
                let until = Instant::now() + left;
                examine_until(&places, until).await
            });
            assert!(begun.elapsed() < TIME, "{left:?}");
            assert_eq!(report.status, Status::NotRunning);
            assert_eq!(report.service.unwrap().state, "stopped");
            assert_eq!(report.startup.unwrap().problem, Some(Problem::TimedOut));
            let found = report.readiness.unwrap().readiness;
            assert_eq!(found, Readiness::Unknown);
            assert_eq!(report.actions[0], "Open Tabletist, and keep it open.");
        }
        OVER.store(true, Ordering::SeqCst);
    }

    #[test]
    fn an_app_of_another_version_was_reached_and_is_incompatible() {
        for code in ["app_too_old", "app_too_new"] {
            let app = app_of(Outcome::Broke(Failed::new(code, "")));
            assert!(app.reached, "{code}");
            assert_eq!(status(Some(true), true, &app), Status::Incompatible);
        }
    }

    #[cfg(any(unix, windows))]
    #[tokio::test]
    async fn an_app_that_proves_its_key_and_hangs_up_was_reached() {
        let dir = tempfile::tempdir().unwrap();
        let places = places(dir.path());
        std::fs::write(&places.settings, "[mcp]\nenabled = true\n").unwrap();
        let app = crate::endpoint::reach::testing::app_that_hangs_up(&places.endpoint, true).await;
        let report = examine(&places).await;
        app.await.unwrap();
        assert!(report.app.reached);
        assert_eq!(report.app.problem.as_deref(), Some("no_answer"));
        assert_eq!(report.status, Status::Unreachable);
    }

    #[test]
    fn whether_the_app_was_reached_is_whether_it_proved_its_key() {
        // The same codes come before the proof and after it.
        for code in ["not_running", "no_answer", "endpoint_busy", "transport"] {
            assert!(
                !app_of(Outcome::Failed(Failed::new(code, ""))).reached,
                "{code}"
            );
            let app = app_of(Outcome::Broke(Failed::new(code, "")));
            assert!(app.reached, "{code}");
            // It runs: never "not running", nor access or policy off.
            for (access, policy_allows) in [(Some(true), true), (Some(false), true), (None, false)]
            {
                assert_eq!(
                    status(access, policy_allows, &app),
                    Status::Unreachable,
                    "{code}"
                );
            }
        }
        assert!(!app_of(Outcome::Failed(Failed::new("not_proven", ""))).reached);
    }

    #[test]
    fn each_status_has_its_exit_code() {
        let codes = [
            (Status::Ready, 0),
            (Status::NoConnections, 4),
            (Status::AccessOff, 3),
            (Status::PolicyOff, 3),
            (Status::NotRunning, 3),
            (Status::Incompatible, 3),
            (Status::Unreachable, 3),
        ];
        for (status, code) in codes {
            assert_eq!(status.exit_code(), code, "{status:?}");
        }
    }

    #[test]
    fn the_report_names_no_key_and_no_path_of_the_endpoint() {
        let report = Report {
            schema_version: SCHEMA_VERSION,
            status: Status::Ready,
            version: "0.12.0".into(),
            platform: "linux-x86_64".into(),
            executable: Some("/usr/bin/tabletist".into()),
            protocol: 1,
            revision: 2,
            access_enabled: Some(true),
            policy_allows: true,
            service: None,
            startup: None,
            readiness: None,
            app: App {
                reached: true,
                version: Some("0.12.0".into()),
                connections: Some(2),
                proposals: None,
                redis: None,
                problem: None,
            },
            actions: Vec::new(),
        };
        let json = serde_json::to_string(&report).unwrap();
        for word in ["key", "mcp.sock", "pipe", "password"] {
            assert!(!json.contains(word), "{word} in {json}");
        }
        assert!(text(&report).starts_with("status          ready"));
    }
}
