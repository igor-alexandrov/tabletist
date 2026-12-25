//! Standalone mode through the built `tabletist-cli`: the scenarios both
//! programs share (`tests/standalone/`), run against the binary Cargo
//! built for this package, and what is this program's alone. The desktop's
//! `tests/standalone.rs` runs the same scenarios against `tabletist
//! --standalone`; both check the same transcript.
//!
//! Where the namespace cannot be had, each jailed test says it was skipped;
//! with `TABLETIST_STANDALONE_REQUIRED=1` it fails instead.
#![cfg(target_os = "linux")]
// `allow-unwrap-in-tests` does not cover helpers in an integration-test crate.
#![allow(clippy::unwrap_used)]

#[macro_use]
#[path = "standalone/jail.rs"]
mod jail;
#[path = "standalone/scenarios.rs"]
mod scenarios;
#[path = "standalone/servers.rs"]
mod servers;

use std::process::{Command, Output, Stdio};

use jail::*;

/// The program under test.
const PROGRAM: Program = Program {
    binary: env!("CARGO_BIN_EXE_tabletist-cli"),
    leading: &[],
    asks_the_app_without_leading: false,
};

fn run(words: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_tabletist-cli"))
        .args(words)
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

/// The program never succeeds without doing anything: no command is a
/// usage error, with or without a profile, and help is said on stderr.
#[test]
fn no_command_is_a_usage_error() {
    for words in [
        &[][..],
        &["--profile", "ci"],
        &["--standalone", "--profile", "ci"],
    ] {
        let output = run(words);
        assert_eq!(output.status.code(), Some(2), "{words:?}: {output:?}");
        assert!(output.stdout.is_empty(), "{words:?}");
        assert!(!output.stderr.is_empty(), "{words:?}");
    }
    let help = run(&["--help"]);
    assert_eq!(help.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&help.stdout).contains("Usage: tabletist-cli"));
}

/// Its notes and errors begin with its own name, and never send the
/// reader to another program or mode.
#[test]
fn it_speaks_as_itself() {
    let output = run(&[
        "--profile",
        "p",
        "propose",
        "shop",
        "--json-stdin",
        "--format",
        "table",
    ]);
    assert_eq!(output.status.code(), Some(2));
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(
        said.starts_with("tabletist-cli: `tabletist-cli propose`"),
        "{said}"
    );
    assert!(!said.contains("--standalone"), "{said}");
    // Redis is the app's: refused before a profile is asked for.
    for command in [
        &["keys", "cache", "--pattern", "zzsecret*"][..],
        &["inspect", "cache", "zzsecret", "--base64"],
        &["ttl", "cache", "zzsecret"],
    ] {
        let mut words = command.to_vec();
        words.extend(["--format", "json"]);
        let output = run(&words);
        assert_eq!(refused(&output), (Some(2), "not_in_standalone".into()));
        assert!(!String::from_utf8_lossy(&output.stderr).contains("zzsecret"));
    }
    let output = run(&["connections", "--format", "json"]);
    assert_eq!(refused(&output), (Some(2), "invalid_arguments".into()));
}

/// The commands the service names, it names as this program's: a reader
/// is sent to `tabletist-cli queries`, never the desktop's command.
#[test]
fn the_commands_it_names_are_its_own() {
    jailed!();
    let jail = bookshop();
    for (ask, named) in [
        (
            &["tables", "reports", "--format", "json"][..],
            "`tabletist-cli queries reports`",
        ),
        (
            &["tables", "archive", "--format", "table"],
            "`tabletist-cli connections`",
        ),
        (
            &[
                "run",
                "reports",
                "titles",
                "--revision",
                "1",
                "--format",
                "json",
            ],
            "`tabletist-cli queries`",
        ),
    ] {
        let output = jail.run(PROGRAM, &args("bookshop", ask));
        let said = String::from_utf8_lossy(&output.stderr);
        assert!(said.contains(named), "{ask:?}: {said}");
        assert!(!said.contains("`tabletist "), "{ask:?}: {said}");
    }
}
