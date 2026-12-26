//! What runs Tabletist's restricted access without the desktop, and what
//! the desktop shares with it: the access levels and their bounds, the
//! administrator's policy, the publication checks, and how a read session
//! is stopped. No interface, no keyring and no desktop session: the
//! standalone command line is built on it, and so is the app's gateway.
//! `docs/superpowers/specs/2026-12-24-standalone-cli-design.md` is the
//! design.

pub mod access;
pub mod checked;
pub mod keys;
pub mod policy;
pub mod problem;
pub mod session;
pub mod standalone;
