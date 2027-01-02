//! The background service as real processes: `tabletist-service-fixture` is
//! `tabletist`'s own commands over a keyring in a file. Each test has
//! folders, a Bookshop and a service of its own (`place.rs`), and ends what
//! it started.
//!
//! `cargo test --locked -p tabletist-core --features service-fixture --test service`

#![allow(clippy::unwrap_used)]

mod place;
mod store;

mod authority;
mod clickhouse;
#[cfg(target_os = "linux")]
mod clickhouse_server;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod desktops;
mod freshness;
mod lifecycle;
mod login;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod processes;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod proposals;
mod readiness;
mod reads;
mod redis;
mod refusals;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod replays;
mod restart;
#[cfg(target_os = "linux")]
mod servers;
mod startup;
