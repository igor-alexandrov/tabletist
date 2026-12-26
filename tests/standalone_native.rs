//! Standalone mode as it is installed on macOS and Windows, through the
//! built `tabletist --standalone`: the real root, held by its administrators,
//! and an ordinary user
//! (`crates/tabletist-cli/tests/standalone/native.rs`, `native_windows.rs`).
//! `tabletist-cli`'s own runs the same tests.
#![cfg(any(target_os = "macos", windows))]
// `allow-unwrap-in-tests` does not cover helpers in an integration-test crate.
#![allow(clippy::unwrap_used)]

// Its namespace is Linux's; the profile and the helpers are shared.
#[allow(unused_macros)]
#[path = "../crates/tabletist-cli/tests/standalone/jail.rs"]
mod jail;
#[cfg_attr(
    target_os = "macos",
    path = "../crates/tabletist-cli/tests/standalone/native.rs"
)]
#[cfg_attr(
    windows,
    path = "../crates/tabletist-cli/tests/standalone/native_windows.rs"
)]
mod native;

use jail::Program;

/// The program under test.
const PROGRAM: Program = Program {
    binary: env!("CARGO_BIN_EXE_tabletist"),
    leading: &["--standalone"],
    asks_the_app_without_leading: true,
};
