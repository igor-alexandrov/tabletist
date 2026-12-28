//! Login start with the real systemd of a user made for it. Never on a
//! machine in use: only `packaging/ci/startup-linux.sh` runs it, on a
//! disposable runner, one phase at a time. Elsewhere it says "SKIPPED".
#![cfg(target_os = "linux")]

use std::path::PathBuf;

use tabletist_core::paths::AppDirs;
use tabletist_core::startup::linux::Linux;
use tabletist_core::startup::{Command, Definition, NextLogin, Registration, apply};

#[test]
fn a_users_own_systemd_takes_the_entry() {
    let var = |name: &str| std::env::var(name).unwrap_or_default();
    let disposable = var("TABLETIST_STARTUP_DISPOSABLE") == "1" && var("GITHUB_ACTIONS") == "true";
    let phase = var("TABLETIST_STARTUP_PHASE");
    if !disposable || phase.is_empty() {
        println!("SKIPPED: only packaging/ci/startup-linux.sh runs this");
        return;
    }
    let dirs = AppDirs::discover();
    let linux = Linux::native(&dirs);
    let program = PathBuf::from(var("TABLETIST_STARTUP_PROGRAM"));
    let does = |command| {
        let applied = apply(&linux, &dirs.state, command, Ok(&program), None);
        assert_eq!(applied.result, Ok(()), "{command:?} {applied:?}");
        applied.after
    };
    match phase.as_str() {
        "on" => {
            let prepared = does(Command::Install);
            assert_eq!(prepared.definition, Definition::Current);
            assert_eq!(prepared.registration, Registration::Off);
            let on = does(Command::Enable);
            assert_eq!(on.next_login(), (NextLogin::Starts, None));
        }
        "off" => {
            assert_eq!(does(Command::Disable).registration, Registration::Off);
            assert_eq!(does(Command::Uninstall).definition, Definition::Absent);
        }
        other => panic!("no phase {other}"),
    }
}
