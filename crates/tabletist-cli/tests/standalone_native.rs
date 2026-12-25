//! Standalone mode as it is installed on macOS and Windows, through the
//! built `tabletist-cli`: the real root, held by its administrators,
//! and an ordinary user
//! (`tests/standalone/native.rs` and `native_windows.rs`).
//! The desktop's own runs the same tests.
#![cfg(any(target_os = "macos", windows))]
// `allow-unwrap-in-tests` does not cover helpers in an integration-test crate.
#![allow(clippy::unwrap_used)]

// Its namespace is Linux's; the profile and the helpers are shared.
#[allow(unused_macros)]
#[path = "standalone/jail.rs"]
mod jail;
#[cfg_attr(target_os = "macos", path = "standalone/native.rs")]
#[cfg_attr(windows, path = "standalone/native_windows.rs")]
mod native;

use jail::Program;

/// The program under test.
const PROGRAM: Program = Program {
    binary: env!("CARGO_BIN_EXE_tabletist-cli"),
    leading: &[],
    asks_the_app_without_leading: false,
};
