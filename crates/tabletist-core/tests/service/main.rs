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
#[cfg(target_os = "linux")]
mod desktops;
mod freshness;
mod lifecycle;
#[cfg(target_os = "linux")]
mod proposals;
mod reads;
mod refusals;
#[cfg(target_os = "linux")]
mod servers;
