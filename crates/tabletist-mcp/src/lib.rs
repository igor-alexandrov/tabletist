//! The deprecated MCP server: an adapter that serves the Model Context
//! Protocol over Tabletist's local access service (`tabletist-access`).
//!
//! New integrations use the command line, which reaches the same service.
//! This crate stays while existing MCP clients migrate, and does no more
//! than keep them working: no operation is built here first. The tools,
//! what they take and what they answer, are as they were before the
//! command line; each runs the shared operations and is logged as every
//! call is. A call that is no tool's (an unknown name, an argument a tool
//! does not take) is the protocol's error, and no entry.
//!
//! Only `protocol` names the SDK's types. Removing the crate is deleting
//! it and the one place the app calls [`serve`]
//! (`docs/superpowers/specs/2026-12-20-cli-first-access-design.md`).

mod adapter;
mod protocol;
mod tools;

pub use adapter::serve;
pub use tools::{Tool, all as tools};
