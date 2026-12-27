//! `tabletist-cli` on a system standalone mode is not on: it builds and
//! starts, says its version and help, and refuses standalone mode before
//! anything is read, with `not_supported` and exit 2. Linux's tests are
//! `tests/standalone.rs`, macOS's and Windows' `tests/standalone_native.rs`.
#![cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
// `allow-unwrap-in-tests` does not cover helpers in an integration-test crate.
#![allow(clippy::unwrap_used)]

use std::process::{Command, Output, Stdio};

fn run(words: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_tabletist-cli"))
        .args(words)
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

#[test]
fn it_says_its_version_and_help() {
    let version = run(&["--version"]);
    assert_eq!(version.status.code(), Some(0), "{version:?}");
    assert_eq!(
        String::from_utf8_lossy(&version.stdout).trim(),
        format!("tabletist-cli {}", env!("CARGO_PKG_VERSION"))
    );
    let help = run(&["--help"]);
    assert_eq!(help.status.code(), Some(0), "{help:?}");
    assert!(String::from_utf8_lossy(&help.stdout).contains("Usage: tabletist-cli"));
}

#[test]
fn standalone_mode_is_refused_here() {
    for words in [
        &["--profile", "ci", "connections", "--format", "json"][..],
        &["--profile", "ci", "doctor", "--format", "json"],
        &[
            "--profile",
            "ci",
            "query",
            "shop",
            "SELECT 1",
            "--format",
            "json",
        ],
    ] {
        let output = run(words);
        assert_eq!(output.status.code(), Some(2), "{words:?}: {output:?}");
        assert!(output.stdout.is_empty(), "{words:?}");
        let error: serde_json::Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(error["error"]["code"], "not_supported", "{words:?}");
        assert!(
            error["error"]["message"]
                .as_str()
                .unwrap()
                .contains("Linux, macOS and Windows only"),
            "{error}"
        );
    }
}
