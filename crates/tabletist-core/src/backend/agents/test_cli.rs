//! Settings' Test command line: runs `tabletist doctor` as an agent would,
//! in the background, and says what it found. It runs no query and opens
//! no database: the doctor asks the app's endpoint how many connections
//! are open to programmatic access, and reads the settings.

use std::path::PathBuf;
use std::time::Duration;

use crate::cli::doctor::{Report, Status};

/// How long the doctor may take. An app that answers does so at once, and
/// what the doctor looks at after it ends by its own limit, with some time
/// left here to start the program and to read its report.
const TEST_TIME: Duration = Duration::from_secs(10);
const _: () = assert!(crate::cli::doctor::TIME.as_secs() + 3 <= TEST_TIME.as_secs());

/// What Test command line found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliTested {
    /// It reached Tabletist, and may use this many connections.
    Ready { connections: usize },
    /// It reached Tabletist, and no connection is open to it.
    NoConnections,
    /// Programmatic access is off in the settings.
    AccessOff,
    /// The administrator's policy turns it off.
    PolicyOff,
    /// It ran, and could not reach Tabletist.
    Unreachable,
    /// The program that ran is of another version than the app.
    OtherVersion { theirs: String },
    /// There is no program to run, or it could not be started.
    NotFound,
}

/// Runs `program doctor --format json`, asking the app at `endpoint`
/// where it is given, and reads its report. `on` is whether the app's
/// own switch is on: a doctor that cannot reach an app that is off finds
/// access off, whatever the settings file it read says.
pub async fn test(program: PathBuf, endpoint: Option<PathBuf>, on: bool) -> CliTested {
    let mut command = tokio::process::Command::new(&program);
    command
        .args(["doctor", "--format", "json"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    if let Some(endpoint) = &endpoint {
        command.arg("--endpoint").arg(endpoint);
    }
    // A console program started from a windowed one opens a console window
    // of its own unless told not to.
    #[cfg(windows)]
    command.creation_flags(0x0800_0000);
    let output = match tokio::time::timeout(TEST_TIME, command.output()).await {
        Ok(Ok(output)) => output,
        Ok(Err(error)) => {
            log::warn!("the command line could not be started: {}", error.kind());
            return CliTested::NotFound;
        }
        Err(_) => {
            log::warn!("the command line's doctor took too long");
            return CliTested::Unreachable;
        }
    };
    match serde_json::from_slice::<Report>(&output.stdout) {
        Ok(report) => found(&report, on),
        Err(_) => {
            log::warn!(
                "the command line's doctor ended with {:?} and no report",
                output.status.code()
            );
            // A program older than the doctor: another version.
            CliTested::OtherVersion {
                theirs: String::new(),
            }
        }
    }
}

/// What `report` comes to, for an app whose switch is `on`.
pub fn found(report: &Report, on: bool) -> CliTested {
    let ours = env!("CARGO_PKG_VERSION");
    if report.version != ours {
        return CliTested::OtherVersion {
            theirs: report.version.clone(),
        };
    }
    match report.status {
        Status::Ready => CliTested::Ready {
            connections: report.app.connections.unwrap_or_default(),
        },
        Status::NoConnections => CliTested::NoConnections,
        Status::PolicyOff => CliTested::PolicyOff,
        Status::AccessOff => CliTested::AccessOff,
        Status::NotRunning if !on => CliTested::AccessOff,
        Status::Incompatible => CliTested::OtherVersion {
            theirs: report.app.version.clone().unwrap_or_default(),
        },
        Status::NotRunning | Status::Unreachable => CliTested::Unreachable,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::doctor::{App, SCHEMA_VERSION};

    fn report(status: Status, version: &str, connections: Option<usize>) -> Report {
        Report {
            schema_version: SCHEMA_VERSION,
            status,
            version: version.to_owned(),
            platform: "linux-x86_64".into(),
            executable: None,
            protocol: 1,
            revision: 2,
            access_enabled: Some(true),
            policy_allows: true,
            service: None,
            startup: None,
            readiness: None,
            app: App {
                reached: connections.is_some(),
                version: connections.map(|_| version.to_owned()),
                connections,
                proposals: None,
                redis: None,
                problem: None,
            },
            actions: Vec::new(),
        }
    }

    #[test]
    fn a_report_comes_to_what_settings_says() {
        let ours = env!("CARGO_PKG_VERSION");
        assert_eq!(
            found(&report(Status::Ready, ours, Some(2)), true),
            CliTested::Ready { connections: 2 }
        );
        assert_eq!(
            found(&report(Status::NoConnections, ours, Some(0)), true),
            CliTested::NoConnections
        );
        assert_eq!(
            found(&report(Status::NotRunning, ours, None), false),
            CliTested::AccessOff
        );
        assert_eq!(
            found(&report(Status::NotRunning, ours, None), true),
            CliTested::Unreachable
        );
        assert_eq!(
            found(&report(Status::PolicyOff, ours, None), true),
            CliTested::PolicyOff
        );
        assert_eq!(
            found(&report(Status::Ready, "0.1.0", Some(2)), true),
            CliTested::OtherVersion {
                theirs: "0.1.0".into()
            }
        );
    }

    #[tokio::test]
    async fn a_program_that_is_not_there_is_not_found() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("tabletist");
        assert_eq!(test(missing, None, true).await, CliTested::NotFound);
    }
}
