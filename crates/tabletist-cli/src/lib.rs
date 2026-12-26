//! Tabletist's command line, as both programs take it: the desktop's
//! `tabletist` and the standalone `tabletist-cli`. The commands and their
//! flags ([`commands`]), their help ([`help`]), the front end that reads
//! what a command asks and writes what it is answered ([`front`]) and the
//! formats ([`output`]). It never depends on the desktop crates: the
//! standalone program builds without a window, a keyring or a session bus.
//! `docs/superpowers/specs/2026-12-24-standalone-cli-design.md` is the
//! design.

pub mod called;
pub mod commands;
pub mod dispatch;
pub mod front;
pub mod help;
pub mod output;
pub mod standalone;
