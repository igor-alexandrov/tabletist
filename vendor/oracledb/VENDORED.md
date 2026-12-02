# Vendored oracledb

- Crate: `oracledb` (thin-mode Oracle Database driver in pure Rust)
- Version: `26.0.0-beta.6`, exactly as published on crates.io
  (`.crate` checksum is in the registry index; upstream commit
  `f1a0d1890d13128c73ba26034d9da70677f3df6c` per `.cargo_vcs_info.json`)
- Upstream: <https://github.com/oracle/rust-oracledb>
- Licence: `UPL-1.0 OR Apache-2.0` (`LICENSE.txt`, `NOTICE.txt`)

Removed from the published package: `.cargo-ok`, `.github/`, `Cargo.lock`.
Nothing else is changed in the commit that adds this directory.

## Patch

The next commit applies `documents/plan/spike/oracledb-ring-cancel-nne.patch`
(`patch -p1` inside this directory). It changes:

1. TLS: `rustls` without default features (`ring`, `std`, `tls12`,
   `logging`), the fallback provider is `ring` instead of `aws-lc-rs`, and
   the root store is `rustls-native-certs` (the OS roots) instead of
   `webpki-roots`. The workspace must not build aws-lc.
2. Cancel: the socket has a 100 ms read timeout, and
   `Connection::cancel_handle() -> CancelHandle` (`Clone + Send + Sync`)
   sets a flag that makes the running call stop through the driver's own
   call-timeout recovery (`ErrorKind::CallTimeoutExceeded`). The flag is
   cleared when the next request starts.
3. NNE: a server that requires native network encryption returns
   `ErrorKind::NativeNetworkEncryptionRequired` instead of reaching a
   `todo!()` panic.

The patched hunks are formatted with the crate's own `rustfmt.toml`
(`cargo fmt --all` in the workspace follows path dependencies, so the
vendored sources must stay rustfmt-clean).

## Rules

- Only `crates/tabletist-db/src/oracle*` calls this crate.
- The workspace `exclude`s this directory, so clippy does not lint it.
- To move to a newer beta, copy it in as its own commit, then reapply the
  patch and fix the rejects.

## Also removed

`LowLevelTransport::get_read_timeout`: nothing calls it once the patch
sets the socket's read timeout itself, and the workspace's
`clippy -D warnings` reaches this path dependency and refuses dead code.

`tests/`, `examples/` and `src/bin/`, and their entries and the
dev-dependencies in `Cargo.toml`: they need a live database, and
`cargo clippy --workspace --all-targets` lints every target of a path
dependency (one test already fails `clippy::too_many_arguments`).

`src/lib.rs` allows `rustdoc::broken_intra_doc_links`: the docs link to
items of the `arrow` feature, which is off, and the workspace's
`RUSTDOCFLAGS='-D warnings' cargo doc --workspace` reaches this crate.
