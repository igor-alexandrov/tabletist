# Oracle support: driver evaluation

Companion to [oracle-support.md](oracle-support.md). Researched on
2026-12-01. Every claim is marked **[V]** (verified, with the source) or
**[U]** (unverified: believed, to be proved in the phase 0 spike).

## What the project asks of a network driver

From `crates/tabletist-db/Cargo.toml` (the comments beside each crate) and
`AGENTS.md`:

- Pure Rust where it can be, nothing to install beside the app: PostgreSQL
  (`tokio-postgres`), MySQL (`mysql_async`) and BigQuery
  (`gcp-bigquery-client`) are pure Rust over the network.
- TLS on rustls with the **ring** provider, "no aws-lc to build", because
  aws-lc needs cmake and NASM on Windows (Cargo.toml comment on `rustls`).
  Trusted roots come from the operating system (`rustls-native-certs`),
  and a CA file the user chose (`rustls-pki-types`).
- No OpenSSL, nothing to ship beside the binary. `release.yml` lines 75-81
  even fail the Windows build if `tabletist.exe` imports an MSVC runtime
  DLL (`MSVCP*.dll`, `VCRUNTIME*.dll`).
- The workspace forbids `unsafe` outside three named crates (`AGENTS.md`),
  so an FFI binding has to stay inside its own crate's safe API.
- Release targets (`.github/workflows/release.yml` lines 44-60 and
  137-158): Linux x86_64 and aarch64 (tar.gz and AppImage), Windows x64
  and arm64 (zip and Inno Setup installer), macOS **universal** binary
  (built twice and joined with `lipo`), signed and notarized DMG.
- Workspace `rust-version = "1.98"` (root `Cargo.toml` line 11).

## Candidates

### 1. `oracledb` (Oracle's own pure-Rust thin driver)

- Crate `oracledb`, latest `26.0.0-beta.6`, published 2026-11-12; betas 1
  to 6 between 2026-08-06 and 2026-11-12 (about one every two to three
  weeks). License `UPL-1.0 OR Apache-2.0`, MSRV 1.89. **[V]**
  <https://crates.io/api/v1/crates/oracledb/versions>
- Repository <https://github.com/oracle/rust-oracledb>, "maintained by
  Oracle", "a pre-release ... APIs and functionalities are subject to
  change". **[V]** <https://oracle.github.io/rust-oracledb/>,
  <https://docs.rs/oracledb/latest/oracledb/guide/index.html>
- Database versions: README says "Oracle Database 12, 18, 19, 21 and 26";
  the guide says tested against 26ai, 21c and 19c and lists "Oracle
  Database version 19 or later" as a requirement. **[V]** (both pages
  above). So 12c and 18c are claimed and untested; **11g is not
  supported** (thin protocol needs 12.1+, as python-oracledb thin, see
  below). **[V]** for python-oracledb, **[U]** for the Rust crate.
- API is **blocking**: `connect()`, `Connection::query()` returns a
  `Cursor` that implements `Iterator`. `Connection` is `Send + Sync`. No
  tokio, no async runtime among its dependencies. **[V]**
  <https://docs.rs/oracledb/latest/oracledb/struct.Connection.html>,
  <https://crates.io/api/v1/crates/oracledb/26.0.0-beta.6/dependencies>
- Connection methods (beta.6): `call_timeout`, `set_call_timeout`,
  `change_password`, `close`, `commit`, `rollback`, `create_lob`,
  `db_domain`, `db_name`, `execute`, `execute_batch`, `execute_named`,
  `get_type`, `instance_name`, `last_warning`, `max_identifier_length`,
  `ping`, `query`, `query_named`, `query_row`, `query_row_named`,
  `serial_num`, `service_name`, `session_id`, `set_action`,
  `set_client_identifier`, `set_client_info`, `set_module`, `statement`,
  `version`. **There is no `cancel` / break method** (python-oracledb's
  `Connection.cancel()` has no counterpart yet). **[V]** same page.
- `Config`: `set_connect_string` (Easy Connect, descriptor or a
  `tnsnames.ora` alias), `set_config_dir` (where `tnsnames.ora` is),
  `set_wallet_location` / `set_wallet_password` (`ewallet.pem`),
  `set_auth_mode` (SYSDBA and friends), `set_proxy_user`,
  `set_transport_connect_timeout`, `set_program`, `set_machine`, ... **[V]**
  <https://docs.rs/oracledb/latest/oracledb/struct.Config.html>
- Types: NUMBER (`OracleNumber`), DATE / TIMESTAMP / TZ / LTZ
  (`OracleTimestamp`), INTERVAL DS / YM, RAW, ROWID / UROWID, LOB
  locators (CLOB, NCLOB, BLOB, BFILE), LONG, LONG RAW, JSON, VECTOR,
  BOOLEAN, XMLTYPE, objects and collections. **[V]** constants listed on
  <https://docs.rs/oracledb/latest/oracledb/>
- TLS: depends on `rustls ^0.23.42` **with default features** and on
  `webpki-roots`. **[V]** dependencies URL above. rustls 0.23's default
  features turn on the `aws_lc_rs` provider, so adding the crate would
  pull aws-lc-rs into the build, against the project's ring-only rule,
  and its roots would be Mozilla's bundled set, not the operating
  system's. **[U]**: confirm with `cargo tree -e features -i aws-lc-rs`
  in the spike, and whether the crate lets a caller give its own
  `rustls::ClientConfig` (no such method is on `Config` in beta.6 **[V]**).
- Native Network Encryption (NNE, the pre-TLS Oracle encryption that many
  on-premises servers still require): thin drivers do not support it, by
  Oracle's decision ("Thin mode won't support NNE via upper management
  decision"). **[V]** for python-oracledb:
  <https://python-oracledb.readthedocs.io/en/stable/user_guide/appendix_b.html>,
  <https://github.com/oracle/python-oracledb/discussions/503>. **[U]** for
  the Rust crate, assumed the same (it is the same protocol stack).
- Size of the community: 57,813 downloads in total; 3 dependents. **[V]**
  <https://crates.io/crates/oracledb>

### 2. `oracle` (rust-oracle, on ODPI-C, needs Oracle Client)

- Crate `oracle` 0.6.3, published 2025-01-02, nothing since (almost two
  years). An issue "Repo still maintained?" opened 2026-09-27, and
  "Update ODPI-C to latest version" opened 2026-08-08. License
  `UPL-1.0/Apache-2.0`. Depends on `odpic-sys`. **[V]**
  <https://crates.io/crates/oracle>, <https://github.com/kubo/rust-oracle/issues>
- Needs a C compiler at build time (ODPI-C is compiled in) and "Oracle
  client 11.2 or later" at run time. **[V]** README on
  <https://docs.rs/oracle/latest/oracle/>
- ODPI-C loads the Oracle Client library (`libclntsh`, `oci.dll`) at run
  time with `dlopen` / `LoadLibrary`, so the binary links nothing from
  Oracle and starts without it. **[U]** (ODPI-C installation document,
  not re-read for this plan).
- Blocking API. Has `Connection::break_execution()` to cancel a running
  call. **[U]** (known from earlier versions; check docs.rs 0.6.3).
- What it gives that thin cannot: NNE, Oracle 11.2 servers (with an older
  client), Kerberos/RADIUS, `sqlnet.ora`, SEPS wallets (`cwallet.sso`).
  **[V]** for thick mode in general, python-oracledb appendix A:
  <https://python-oracledb.readthedocs.io/en/stable/user_guide/appendix_a.html>
- Unsafe: all of it is inside `odpic-sys` and `oracle`, external crates,
  so the workspace's `forbid(unsafe_code)` is not touched. Loading a
  library from the user's disk is still a supply-chain and Gatekeeper
  question (below).

### 3. `sibyl` (OCI binding)

- Crate `sibyl` 0.7.1, updated 2026-06-26, 64,221 downloads, MIT. Features
  `blocking`, `nonblocking` with `tokio`, `actix` or `async-std` runtimes.
  **[V]** <https://crates.io/api/v1/crates/sibyl/0.7.1>
- Binds OCI directly, so it has every Instant Client requirement of
  `oracle` and fewer users. **[U]** about its async being real OCI
  non-blocking mode rather than threads.
- Not recommended: same distribution problem as `oracle`, smaller user
  base.

### 4. Other pure-Rust thin implementations

| Crate | State | Notes |
| --- | --- | --- |
| `oracle-rs` 0.1.7 | 2026-03-24, single author, 16k lines, MIT/Apache-2.0, MSRV 1.70 | Async on tokio, rustls without default features but `tokio-rustls` with defaults (likely aws-lc again **[U]**), `webpki-roots`. Claims 12.1+, wallets, LOBs. **[V]** <https://crates.io/api/v1/crates/oracle-rs>, <https://crates.io/api/v1/crates/oracle-rs/0.1.7/dependencies> |
| `oraclemcp-driver-cx` 0.9.3 | 2026-08-06, 1,431 downloads | The former `oracledb` 0.9 by an independent author, renamed when the name passed to Oracle; port of python-oracledb thin, `forbid(unsafe_code)`, but built on the `asupersync` runtime, not tokio. **[V]** <https://crates.io/crates/oraclemcp-driver-cx>, <https://docs.rs/oraclemcp-driver-cx/latest/oraclemcp_driver_cx/> |

Both are younger and less backed than Oracle's crate. `oracle-rs` is the
best fallback among pure-Rust crates because it is tokio-native, but one
author and no release since March 2026 is a real maintenance risk.

### 5. ODBC (`odbc-api`)

- `odbc-api` 30.1.0, 2026-11-10, 1.9M downloads, actively maintained.
  **[V]** <https://crates.io/crates/odbc-api>
- Needs a driver manager (unixODBC on Linux and macOS; built in on
  Windows) plus Oracle's ODBC driver, which itself needs Instant Client
  (Instant Client "ODBC Package"). **[V]** the ODBC package is listed on
  <https://www.oracle.com/database/technologies/instant-client/macos-arm64-downloads.html>
- Two layers to install and configure, generic type mapping, and the
  catalog is still read through Oracle's views. Only worth it as a last
  resort; not recommended.

## Oracle Instant Client: licensing and availability

- License: "Oracle Technology Network Development and Distribution License
  Terms for Instant Client". Distribution is allowed "provided that you do
  not charge your end users", **and** the distributor must have each end
  user execute a licence agreement with eleven listed terms (use limited
  to the end user's business operations, no reverse engineering, no
  benchmark publication, export compliance, Oracle as third-party
  beneficiary, audit rights, ...), must keep "executed end user agreements
  and records of end user information including name, address, date of
  distribution", and must indemnify Oracle. **[V]**
  <https://www.oracle.com/downloads/licenses/instant-client-lic.html>
- Oracle's FAQ: "Subject to the license, Instant Client can be bundled and
  redistributed for free." **[V]**
  <https://www.oracle.com/database/technologies/faq-instant-client.html>
- The licence's Open Source clause forbids combining it with GPL
  programs "in any manner that could cause ... the Oracle Program ... to
  become subject to the terms of the GPL". **[V]** same licence page.
  Tabletist is MIT (`LICENSE`, root `Cargo.toml` line 23), so this clause
  does not bite; the end-user agreement terms above do.
- Conclusion: **bundling is legally possible but operationally
  unsuitable** for a free, open-source app downloaded anonymously from
  GitHub, the AUR and Homebrew: it has no executed end-user agreement and
  keeps no record of who downloaded it. Downloading on demand from Oracle
  by the app is still a distribution by Oracle to the user, who accepts
  Oracle's terms on Oracle's site; the app cannot click "accept" for
  them. **[U]** (not legal advice; the owner should ask). The only clean
  option for a thick driver is "the user installs Instant Client
  themselves".
- Platforms. Instant Client exists for Linux x86-64, Linux aarch64,
  Windows x64, Windows 32-bit, macOS ARM64 and macOS Intel x86. **There is
  no Windows arm64 build.** **[V]**
  <https://www.oracle.com/database/technologies/instant-client/downloads.html>
- macOS ARM64 23.26 ships as notarized DMG and PKG (Basic 136 MB, Basic
  Light 67 MB). **[V]**
  <https://www.oracle.com/database/technologies/instant-client/macos-arm64-downloads.html>
  Intel and ARM are separate downloads: there is no universal build, so
  a universal Tabletist would have to find the slice matching the running
  architecture. **[V]** (two separate download pages, same URL).
- Windows x64 23.26 "requires the latest Microsoft Visual C++
  Redistributable". **[V]**
  <https://www.oracle.com/database/technologies/instant-client/winx64-64-downloads.html>
  Tabletist itself stays free of that runtime (release check above); the
  user would install it with Instant Client.
- macOS hardened runtime: a notarized app that `dlopen`s a library signed
  by another team needs the `com.apple.security.cs.disable-library-validation`
  entitlement. **[U]** (check `packaging/macos/` entitlements in the spike
  if the thick fallback is ever built).

## Comparison

| | `oracledb` (thin, Oracle) | `oracle` (ODPI-C) | `sibyl` | `oracle-rs` | ODBC |
| --- | --- | --- | --- | --- | --- |
| Pure Rust, nothing to install | yes | no (Instant Client) | no | yes | no (unixODBC + IC + driver) |
| Maintainer | Oracle | one person, quiet since 2025-01 | one person | one person | pacman82 + Oracle driver |
| Maturity | beta, API may change | stable, 3.8M downloads | small | 0.1, young | stable |
| Async | blocking (Send + Sync) | blocking | blocking or async | tokio | blocking |
| Cancel a running call | none in beta.6; `call_timeout` | `break_execution` [U] | OCIBreak [U] | [U] | `SQLCancel` [U] |
| TLS | rustls (defaults: aws-lc [U]) + webpki-roots | Oracle's own | Oracle's own | rustls / tokio-rustls | Oracle's own |
| NNE | no | yes | yes | no [U] | yes |
| Wallet | `ewallet.pem` | `cwallet.sso`, `ewallet.p12` | same as OCI | claimed [U] | same as OCI |
| tnsnames.ora | yes (`set_config_dir`) | yes | yes | [U] | yes |
| DB 11.2 | no | yes (with an old client) | yes | no | yes |
| DB 12.1 to 26ai | 12+ claimed, 19+ tested | yes | yes | 12.1+ claimed | yes |
| Windows arm64 | yes (pure Rust) [U] | no Instant Client | no | yes [U] | no |
| macOS universal | yes (pure Rust) [U] | two IC installs, per arch | same | yes | same |
| Licence | UPL / Apache-2.0 | UPL / Apache-2.0 + OTN for IC | MIT + OTN | MIT / Apache-2.0 | MIT + OTN |

## Recommendation

**Primary: `oracledb` (Oracle's pure-Rust thin driver), pinned to an exact
beta (`=26.0.0-beta.N`), called on `tokio::task::spawn_blocking` the way
`sqlite.rs` calls rusqlite.** Reasons: it is the only option that keeps the
project's "nothing to install, nothing to ship" promise on all five release
targets, including Windows arm64 and the universal macOS binary; it is
maintained by the database vendor, which ships the same protocol stack in
python-oracledb and node-oracledb; its licence is compatible; it reads
`tnsnames.ora` and PEM wallets, which covers Autonomous Database.

Conditions, each proved or fixed in phase 0:

1. It builds with ring only and the operating system's roots. If the
   crate hard-codes rustls defaults, open an upstream issue / PR for a
   feature (`ring`) and a way to pass a `ClientConfig`; until it lands,
   either accept aws-lc-rs (with cmake and NASM on the Windows runners, a
   decision for the owner) or `[patch]` a fork (not preferred).
2. A running statement can be stopped (see the cancel strategy in
   [oracle-support.md](oracle-support.md#cancel)).
3. It reads every type the Bookshop fixture needs and streams a large
   result through `Cursor` without holding it all in memory.

**Fallback A (if `oracledb` fails condition 1 or 3 and upstream does not
move):** `oracle-rs` (tokio-native, pure Rust), after the same spike.

**Fallback B (later, opt-in, not v1):** a "thick" path on the `oracle`
crate that uses an Instant Client the user installed, for NNE-only servers
and 11g. It would be its own optional cargo feature, off in release builds
until the owner decides on the macOS entitlement and the support burden.
Not available on Windows arm64.

Not recommended: `sibyl` (same burden as `oracle`, fewer users), ODBC (two
extra installs), `oraclemcp-driver-cx` (non-tokio runtime, very young).
