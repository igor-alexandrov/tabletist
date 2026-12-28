//! Login start with the system's own service manager. Never on a machine in
//! use: only `packaging/ci/startup-linux.sh` and `startup-macos.sh` run it,
//! on a disposable runner, one phase at a time. Elsewhere it says "SKIPPED".
#![cfg(any(target_os = "linux", target_os = "macos"))]

use std::path::PathBuf;

use tabletist_core::paths::AppDirs;
#[cfg(target_os = "linux")]
use tabletist_core::startup::linux::Linux as Native;
#[cfg(target_os = "macos")]
use tabletist_core::startup::macos::Mac as Native;
use tabletist_core::startup::{
    Command, Definition, NextLogin, Provider as _, Reason, Refused, Registration, apply,
};

#[test]
fn a_users_own_system_takes_the_entry() {
    let var = |name: &str| std::env::var(name).unwrap_or_default();
    let disposable = var("TABLETIST_STARTUP_DISPOSABLE") == "1" && var("GITHUB_ACTIONS") == "true";
    let phase = var("TABLETIST_STARTUP_PHASE");
    if !disposable || phase.is_empty() {
        println!("SKIPPED: only packaging/ci/startup-linux.sh and startup-macos.sh run this");
        return;
    }
    let dirs = AppDirs::discover();
    let native = Native::native(&dirs);
    let program = PathBuf::from(var("TABLETIST_STARTUP_PROGRAM"));
    let does = |command| {
        let applied = apply(&native, &dirs.state, command, Ok(&program), None);
        assert_eq!(applied.result, Ok(()), "{command:?} {applied:?}");
        applied.after
    };
    match phase.as_str() {
        "on" => {
            let prepared = does(Command::Install);
            assert_eq!(prepared.definition, Definition::Current);
            assert_eq!(prepared.registration, Registration::Off);
            let next = does(Command::Enable).next_login();
            println!("turned on: {next:?}");
            // A Mac may not have seen the new agent yet, and says so.
            let unseen = (NextLogin::Unknown, Some(Reason::ApprovalUnknown));
            let mac = cfg!(target_os = "macos");
            assert!(next == (NextLogin::Starts, None) || mac && next == unseen);
        }
        // What the system says of it now, for the log.
        "look" => println!("now: {:?}", native.inspect(Some(&program))),
        // The person turned it off with the system's own tool.
        "blocked" => {
            let state = native.inspect(Some(&program));
            assert_eq!(state.registration, Registration::Blocked, "{state:?}");
            let refused = apply(&native, &dirs.state, Command::Enable, Ok(&program), None);
            assert_eq!(refused.result, Err(Refused::Blocked));
        }
        "off" => {
            assert_eq!(does(Command::Disable).registration, Registration::Off);
            assert_eq!(does(Command::Uninstall).definition, Definition::Absent);
        }
        other => panic!("no phase {other}"),
    }
}
