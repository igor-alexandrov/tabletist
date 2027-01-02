//! The restricted access to Tabletist's connections that every
//! programmatic way in shares: the command line, and the deprecated MCP
//! server, which is an adapter over it (`tabletist-mcp`).
//!
//! A call is refused with a code that does not change and a sentence the
//! caller can act on. Every call is written to the [`Log`]. A statement
//! passes [`tabletist_db::agent::check_read`] before it reaches a
//! database, runs read-only, and its answer is kept under a size.
//!
//! The crate reaches a database only through a [`Gateway`], which lists the
//! connections a program may name and opens one by its id. None of its
//! types holds where a database is or what opens it, so no answer can say
//! it: `tests/secrets.rs` reads the sources. It names no protocol's SDK
//! and draws nothing: `tests/interface.rs` reads its manifest.
//!
//! Nothing here listens: whoever holds a transport hands it to the
//! [`Service`].

mod answer;
pub mod contract;
mod gateway;
pub mod keys;
mod log;
pub mod notes;
pub mod operations;
pub mod proposals;
pub mod proposed;
pub mod published;
mod refusal;
pub mod requests;
pub mod scans;
pub mod search;
mod served;
mod service;
mod stop;
pub mod tracked;
pub mod wire;

pub use answer::{Cell, Column, Cut, Kind, MAX_ANSWER_BYTES, MAX_CELL_CHARS, Rows};
pub use gateway::{
    Approved, ApprovedColumn, Failure, Gateway, Level, Listed, Offered, Schemas, Session,
};
pub use log::{Entry, Group, Groups, Log, LogError, LogFilter, Logged, Opened, Page, Placed};
pub use operations::{
    Asked, Capabilities, ColumnDescription, ConnectionInfo, Described, ForeignKey, Guard,
    GuidanceInfo, Index, Listing, Object, ReferencedBy, SchemaList, TableDescription, Text,
};
pub use refusal::{Refused, code};
pub use served::Served;
pub use service::{
    APP_AGENT, CALL_CHARS, CLI_AGENT, Call, Done, Live, MAX_CALLS_AT_ONCE, MAX_MESSAGE_BYTES, Note,
    Origin, REPLAY, Service, SessionGuard, SessionInfo, Transport, project,
};
pub use stop::{Stop, Why};
pub use tracked::{Investigation, Reference, Tracking};
