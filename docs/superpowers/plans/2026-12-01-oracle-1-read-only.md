# Oracle connections, run 1: read-only end to end. Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A sixth connection type, Oracle, that opens Oracle Database 19c and later read-only: schemas, tables, views, materialized views, sequences and synonyms browsed, described and queried, with the SQL editor, cancel, export and agents Off or Read.

**Architecture:** `tabletist-db` gains `Driver::Oracle` and `Dialect::Oracle` (done), a vendored and patched copy of Oracle's pure-Rust thin driver `oracledb` 26.0.0-beta.6 (`vendor/oracledb`), an adapter in `crates/tabletist-db/src/oracle.rs` and `oracle/{catalog,script,views,hidden}.rs` that is the only code that names the driver, and an optional thick mode (`oracle/thick.rs`, cargo feature `oracle-thick`, the `oracle` crate and an Instant Client the user installs, chosen by the **Client library folder** setting). The app saves the target in `connections.toml` (version 11), edits it in the connection dialog (host, port, service up front; SID, TNS alias and wallet under Advanced, both looks) and lists it.

**Tech Stack:** Rust, egui (crmne fork), `oracledb` (vendored, ring only), `oracle` 0.6.3 (optional), sqlparser's `OracleDialect`.

**Spec:** `docs/superpowers/specs/2026-12-01-oracle-connection-design.md`. **Research:** `documents/plan/oracle-support.md` (owner decisions and the Phase 0 report), `documents/plan/oracle-sql-semantics.md`, `documents/plan/oracle-test-infra.md`. **Base:** branch `oracle-support`.

---

## Run 1 of two

Run 2 (`2026-12-01-oracle-2-editing-ddl.md`) lifts the read-only fence. Local use only: no release, packaging, CI job, AUR, Homebrew, signing or notarization work, and no `.github/workflows` change. The Oracle tests run by hand.

## Decided with the owner (2026-12-01)

| Question | Decision |
| --- | --- |
| Driver | `oracledb` beta.6, vendored and patched (ring, `CancelHandle`, no NNE panic); `oracle-rs` not needed |
| aws-lc | Not accepted |
| Thick mode | From the start, opt-in: `oracle-thick` cargo feature and a Client library folder setting; empty is thin |
| Minimum server, v1 | 19c; read-only |
| Form | Host, port, service up front; SID, TNS alias, wallet under Advanced; no design board |
| Schemas | All shown; no hiding setting |
| Agents | Off or Read; hidden tables and masked columns refused |
| Test server | docker `gvenzl/oracle-free` only |

## Where run 1 differs from the research plan

| The plan says | Run 1 does | Why |
| --- | --- | --- |
| Oracle-maintained schemas hidden by default | All shown | Owner decision |
| A `ci.yml` job `oracle` and an `AGENTS.md` CI paragraph | None; `AGENTS.md` keeps the local commands | Local use only |
| Packaging section (macOS, Linux, Windows, AUR, Homebrew) | Not done | Local use only |
| Oracle 12.2+ | 19c named as the minimum; nothing refuses an older server | Owner decision; only 23ai was tested |
| Cancel by `ALTER SYSTEM CANCEL SQL` as an extra | Not built | Needs a privilege almost nobody has |
| `dbms_session.sleep` or `connect by level < 1e12` as the slow query | A cartesian join of two `connect by` row sources | Measured: the first is not granted, the second stops at ORA-30009 |

## Known unverified (Phase 0 left these open)

TCPS and a private CA (0.2), a wallet, a TNS alias and an SSH tunnel to Oracle (0.4), any target but macOS arm64 (0.3), 19c and older servers, `DBMS_METADATA`, a large dictionary. Tasks that depend on them say so; the pull request must not call them done without a run.

## Checks

Every task ends with these, all passing:

```bash
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace --all-targets
RUSTDOCFLAGS='-D warnings' cargo doc --locked --workspace --no-deps
```

and, from Task 5 on, the Oracle suite:

```bash
docker compose up -d --wait oracle
TABLETIST_TEST_ORACLE_URL=oracle://tabletist:tabletist@localhost:51521/FREEPDB1 \
  cargo test --locked -p tabletist-db --lib --test oracle --test agent --test ddl --test export --test lookup
```

Without the variable the Oracle tests print "skipped" and pass. A change that adds a user-facing string also runs `assets/i18n/update.sh`. The thick path is checked with `cargo test --locked -p tabletist-db --features oracle-thick` and an Instant Client folder in `TABLETIST_TEST_ORACLE_CLIENT_LIB`.

## File structure

- `vendor/oracledb/` (new, `VENDORED.md`): the patched driver; root `Cargo.toml` excludes it from fmt and clippy.
- `crates/tabletist-db/Cargo.toml`, `Cargo.lock`: `oracledb` as a path dependency; `oracle` optional behind `oracle-thick`.
- `crates/tabletist-db/src/spec.rs`: `Driver::Oracle` (done), `OracleTarget`, `ConnectSpec::oracle`, `wallet`, the `oracle:` URL.
- `crates/tabletist-db/src/oracle.rs` and `oracle/{catalog,script,views,hidden,thin,thick}.rs` (new): the adapter, `CancelInner::Oracle`.
- `crates/tabletist-db/src/{dialect,sql,sql/format,complete,reserved,class,ddl,agent,agent/hidden,agent/hidden/masked,lib,fixtures,catalog}.rs`: Oracle's rules.
- `crates/tabletist-db/tests/oracle.rs` (exists as an empty shape from the infra work; filled here), `tests/{agent,ddl,export,lookup}.rs`: Oracle arms.
- `crates/tabletist-core/src/connections/file.rs`: `[connections.oracle]`, version 11. `settings.rs` (+ `settings/`): `oracle.client_library`. `model.rs`, `backend.rs`, `edit.rs`, `dates.rs`, `completion.rs`, `labels.rs`, `session.rs`, `managed.rs`: what each feature does on Oracle.
- `src/ui/connect_dialog/{mod,choice,sheet,terminal,agents}.rs`, `src/ui/connect_dialog/oracle.rs` (new), `src/ui/{picker,start,structure,ddl,workspace,sql_results,sql_text}.rs`, `src/ui/oracle_tests.rs` (new), `src/ui/settings/` (the Client library folder field).
- `crates/tabletist-mcp/src/tools/connections.rs`: agents are told the engine is Oracle.
- `compose.yaml`, `compose/oracle-init/*.sql`, `AGENTS.md` (the local Oracle command).
- `assets/i18n/*`; `docs/_reference/{connections,settings-and-files}.md`, `docs/_guide/{speed-and-security,getting-started,what-is-tabletist}.md`, `README.md`, `docs/index.md`.

---

### Done on branch `oracle-support`

- [x] **Phase 0 spike.** The report and the spike code are in `documents/plan/oracle-support.md` (end) and `documents/plan/spike/` (`5efb721f`). Driver confirmed, cancel strategy fixed.
- [x] **`Driver::Oracle` and `Dialect::Oracle` with arms everywhere** (`a2b7f5ad` db, `5aae7e65` core, `5d505c3c` interface, `9f8ad5ef` MCP, `6ab034d9` tests). `Driver::Oracle.default_port() == 1521`, serde `"oracle"`, label "Oracle", `dialect()` in `crates/tabletist-db/src/spec.rs`. Behaviour not built yet takes the closest safe arm, and no `_` arm was added (`tests/engines.rs` green).
- [x] **Compose service and init scripts** (`02bb96ca`, `f5c0ee3c`, `61723a63`, `966839eb`): service `oracle` on `127.0.0.1:51521`, `gvenzl/oracle-free:23-slim-faststart`, `compose/oracle-init/01-users.sql` to `04-oracle-23.sql` (`billing`, `tabletist_dba`, `writer`, the Bookshop, 23ai-only objects), `AGENTS.md` names `TABLETIST_TEST_ORACLE_URL`.
- [x] **Vendoring `oracledb` as published** (`e656fd40`, `vendor/oracledb`, `VENDORED.md`).

### Task 1: Patch the vendored driver (in progress by another agent)

- [ ] Apply `documents/plan/spike/oracledb-ring-cancel-nne.patch` to `vendor/oracledb` as three commits, one defect each: (a) rustls `default-features = false` with `ring`, `rustls-native-certs` in place of `webpki_roots` (`CustomClientCertResolver::new`); (b) `Connection::cancel_handle() -> CancelHandle` (`src/transport.rs`: a 100 ms read slice, an `AtomicBool`, cleared when the next DATA packet is sent); (c) `ErrorKind::NativeNetworkEncryptionRequired` instead of `todo!()` in `src/messages/connect.rs`.
- [ ] Root `Cargo.toml`: `exclude = ["vendor/oracledb"]`. `crates/tabletist-db/Cargo.toml`: `oracledb = { path = "../../vendor/oracledb" }` with its comment. Check: `cargo tree -i aws-lc-rs` and `-i aws-lc-sys` print "did not match any packages".
- [ ] Tests inside the vendored crate cannot run in CI; the adapter's tests in Task 6 and 11 are the proof (cancel, NNE message).

### Task 2: Types of the target in `spec.rs`, and the `oracle:` URL

**Files:** `crates/tabletist-db/src/spec.rs`.

- [ ] Add `enum OracleTarget { Service(String), Sid(String), Alias { name: String, tns_admin: PathBuf } }` and `ConnectSpec::oracle: Option<OracleTarget>`, `ConnectSpec::wallet: Option<PathBuf>`, each `skip_serializing_if = "Option::is_none"` as `bigquery_key` is. The wallet password goes to `Secrets`, never into the spec.
- [ ] `TlsMode` for Oracle: `Disable` TCP, `Require` TCPS, `VerifyCa` and `VerifyFull` TCPS with `ssl_server_dn_match` for the full one; `Prefer` is not offered.
- [ ] URL parsing: `oracle://user@host:port/service`, `?sid=`, `?wallet=`, `?sslmode=`, `?sslrootcert=`, `oracle:ALIAS?tns_admin=`. A URL for an alias with an SSH tunnel is refused.
- [ ] Unit tests in `spec.rs`: each form round-trips, a password in the URL moves out, an alias with a tunnel is refused, bad port, empty service.
- [ ] Commit: "Add the Oracle connection target and its URL form".

### Task 3: Oracle's quoting, names, binds and paging in `dialect.rs`

**Files:** `crates/tabletist-db/src/dialect.rs`.

- [ ] `quote_ident` (no embedded `"`: such a name cannot exist), `ident` (bare only for a plain upper-case word that is not reserved, at most 128 bytes), `placeholder` becomes `:n` (it is a constant `?` today), `OFFSET n ROWS FETCH NEXT m ROWS ONLY` in `select_row`, `select_rows`, `shown_rows`, `export_rows`, `count_rows`, `lookup`; a key-less table orders by `ROWID`; `as_text` uses `TO_CHAR`, `DBMS_LOB.SUBSTR(c, 4000, 1)` for a CLOB, `RAWTOHEX` for RAW.
- [ ] Unit tests in `dialect.rs` with the exact SQL text for each, a mixed-case quoted table name, a reserved word, a name with `"` refused.
- [ ] Commit: "Write Oracle's names, binds and paging in the dialect".

### Task 4: Compose service and CI

- [x] Done by the infra work (see above). **Not done, on purpose:** the `ci.yml` job (local use only).

### Task 5: Connect

**Files:** `crates/tabletist-db/src/oracle.rs` (new), `oracle/thin.rs` (new), `crates/tabletist-db/src/lib.rs`, `tests/oracle.rs`.

- [ ] `Inner::Oracle(Box<oracle::Conn>)` and its connect arm, and every forwarding `match &self.inner` in `lib.rs`; `Conn::connect` builds the connect string from `ConnectSpec` (Easy Connect `host:port/service`, a `(DESCRIPTION=...)` descriptor for a SID, an alias with `Config::set_config_dir`, a wallet folder, the SSH tunnel's local port from `ssh::Tunnel::open`), `server_version` (`Connection::version()`), `session_zone` (`SESSIONTIMEZONE`), `is_encrypted` from TCPS.
- [ ] One `Arc<oracledb::Connection>` per session; every call on `spawn_blocking`; `cancel_handle()` taken once after connect (Task 11 uses it).
- [ ] Error mapping to `crate::Error` keeping the ORA code (`db_error_code()`, `DbError::{code, message, offset}`); unreachable host (`StreamOperation`, no ORA code) and `InvalidServiceName` worded by the app; `NativeNetworkEncryptionRequired` gets the sentence in the spec; a TNS alias with no folder says "Set a folder with tnsnames.ora."
- [ ] Tests in `tests/oracle.rs` (skipped without the URL): connect, version, wrong password (`ORA-01017`), unknown service, unreachable host, the SID form lands in `CDB$ROOT` (documented), the descriptor form.
- [ ] Not verified by anything here: TCPS, wallet, tunnel (say so in the commit body).
- [ ] Commit: "Connect to Oracle through the thin driver".

### Task 6: Catalog

**Files:** `crates/tabletist-db/src/oracle/catalog.rs` (new), `fixtures.rs`, `tests/oracle.rs`.

- [ ] `list_databases` (one: the service), `list_schemas` (`ALL_USERS`, every one), `list_objects` (tables, views, materialized views, sequences, synonyms, each query `OWNER = :1`), `describe` (columns, PK, UK, FK, check, indexes, comments, identity), through `ALL_*` views only.
- [ ] `fixtures.rs`: the Bookshop in Oracle DDL (also in `compose/oracle-init/02-bookshop.sql`).
- [ ] Tests: the Bookshop's structure, a mixed-case quoted table, a synonym, `billing.invoices` visible to `tabletist`, every schema listed.
- [ ] Commit: "Read Oracle's schemas, objects and structure".

### Task 7: Rows

**Files:** `crates/tabletist-db/src/oracle.rs`, `value.rs`, `tests/oracle.rs`, `crates/tabletist-core/src/dates.rs`.

- [ ] Fetch, count, open, stream, export, lookup. Statements built with `fetch_array_size(1000).prefetch_rows(1000).fetch_lobs()`; LOB columns read as a prefix with "load more".
- [ ] The value table of the spec: `OracleNumber` text (cut-off for `1e125`), `BINARY_DOUBLE` `Inf`/`Nan`, `DATE` as a moment, `TIMESTAMP` to scale, `TIMESTAMP WITH TIME ZONE` through `to_char(... TZR)` in app-built queries and marked UTC in free SQL, LTZ in the session zone, intervals converted from ISO, `ROWID`, `JSON` (`json_serialize` in app-built queries), `BOOLEAN`, a `VECTOR` and `XMLTYPE` placeholder.
- [ ] Tests: each type's text, paging stable across pages, 10k-row stream, export CSV byte-exact, 23ai-only types ask the server's version, `''` reads NULL, a 5 MB CLOB does not load whole.
- [ ] Commit: "Read Oracle's rows and values".

### Task 8: DDL view

**Files:** `crates/tabletist-db/src/ddl.rs`, `oracle/views.rs`, `tests/ddl.rs`.

- [ ] `ddl()` through `DBMS_METADATA.GET_DDL`, falling back to a statement built from the catalog on ORA-31603.
- [ ] Tests: own table, another schema's table as `tabletist` (fallback) and `tabletist_dba` (metadata), a view, a sequence. Extend `tests/ddl.rs`.
- [ ] Commit: "Show Oracle's DDL, with a catalog fallback".

### Task 9: SQL editor: tokenizer, keywords, splitter

**Files:** `crates/tabletist-db/src/sql.rs`, `reserved.rs`, `sql/format.rs`.

- [ ] Oracle arms: `q'[..]'` family and `nq'`, no backslash escapes, `:name`, `$` `#` in names; the Oracle keyword and reserved lists (copied once from the 19c reference); the `;` and `/` splitter that reads PL/SQL blocks; `sql::statement_at`; the formatter as PostgreSQL for SQL, blocks untouched.
- [ ] Unit tests: a script of SQL, an anonymous block, a `CREATE OR REPLACE PACKAGE BODY` with nested `BEGIN/END`, a `/` inside a string and a comment, a trailing `;` stripped from SQL and kept after `END`, `q'[ ; ]'`.
- [ ] Commit: "Split and tokenize Oracle SQL and PL/SQL".

### Task 10: Read-only scripts

**Files:** `crates/tabletist-db/src/oracle/script.rs`, `script.rs`, `tests/oracle.rs`.

- [ ] `run_script` in `ScriptMode::ReadOnly`: `SET TRANSACTION READ ONLY`, refuse every non-query (and every SQL*Plus command, with "{command} is a SQL*Plus command, not SQL.") before sending, roll back. `ScriptMode::Write` returns `Error::ReadOnly` on Oracle.
- [ ] Tests: DML, DDL, a PL/SQL block and `SELECT ... FOR UPDATE` refused with the sentence, a `WITH` query runs, nothing reaches the server for a refusal (a counter on the adapter).
- [ ] Commit: "Run Oracle scripts read-only, refusing what is not a query".

### Task 11: Cancel

**Files:** `crates/tabletist-db/src/lib.rs` (`CancelInner::Oracle`), `oracle.rs`, `tests/oracle.rs`.

- [ ] Stop calls `CancelHandle::cancel()`; `CallTimeoutExceeded` is "Stopped" when asked, "Timed out" for a real `call_timeout`. A cancel with no answer in 10 s, or `DeadConnection` or `StreamOperation`, drops the session and reconnects with "The statement was stopped by closing the session; reconnected." A streaming fetch stops by dropping the `Cursor`.
- [ ] Tests: a cartesian join of two `connect by level <= 1e5` sources stopped within 2 s, the next query answered, an open transaction kept, a stale cancel does not hit the next call, the 10 s floor reconnects (with a stub).
- [ ] Not verified: cancel over TCPS.
- [ ] Commit: "Stop a running Oracle statement".

### Task 12: Autocomplete

**Files:** `crates/tabletist-db/src/complete.rs`, `crates/tabletist-core/src/completion.rs`, `src/ui/complete_tests.rs`.

- [ ] Names in upper case, prefix matched without case; headless test with an Oracle workspace.
- [ ] Commit: "Complete Oracle names".

### Task 13: Agents Off or Read

**Files:** `crates/tabletist-db/src/agent.rs`, `agent/hidden.rs`, `agent/hidden/masked.rs`, `crates/tabletist-mcp/src/tools/connections.rs`, `tests/agent.rs`.

- [ ] `OracleDialect` for parsing, `:` binds; refuse `DBMS_*`, `UTL_*`, `SYS.*`, `DBMS_LOCK.SLEEP`, `DBMS_PIPE`, `HTTPURITYPE` and every user-defined function; `Refusal` for hidden or masked rules on Oracle (as `NotKeptOnFiles`); agents told the engine is Oracle.
- [ ] Tests: allowed reads, `DBMS_` and `UTL_HTTP` refused, DDL refused, a hidden-table rule refuses every read, the 8 shapes sqlparser does not parse are refused.
- [ ] Commit: "Let agents read Oracle, with the Files restrictions".

### Task 14: Connection dialog, settings and list

**Files:** `crates/tabletist-core/src/connections/file.rs` (`VERSION` 10 to 11, written only with an Oracle entry), `settings.rs`, `src/ui/connect_dialog/{mod,choice,sheet,terminal,agents,oracle}.rs`, `src/ui/picker.rs`, `src/ui/settings/`, `src/ui/oracle_tests.rs`.

- [ ] Type row option and hint, the fields up front, **Advanced** (collapsed, **Connect with** Service name, SID, TNS alias; Folder with tnsnames.ora; Wallet folder and password), TLS modes shown for Oracle, URL placeholder `oracle://user@host:1521/service`, the read-only box fixed on, the SSH tunnel disabled for an alias, list rows, **Client library folder** in Settings (`oracle.client_library`), version 11.
- [ ] Headless tests in `src/ui/oracle_tests.rs`, both looks: fields, save and reload, URL paste fills the form, version 11 only with an Oracle entry, Advanced opens by Enter, the setting round-trips. Run `assets/i18n/update.sh`.
- [ ] Commits: "Save Oracle connections in connections.toml" (core), "Add Oracle to the connection dialog" (UI), "Add the Client library folder setting".

### Task 15: Thick mode

**Files:** `crates/tabletist-db/Cargo.toml` (`[features] oracle-thick = ["dep:oracle"]`, `oracle = { version = "=0.6.3", optional = true, default-features = false }`), `oracle/thick.rs`.

- [ ] A second implementation behind the adapter trait, `#[cfg(feature = "oracle-thick")]`; `InitParams::new().oracle_client_lib_dir(dir)?.init()?` once before the first connect; `break_execution()` for cancel; TSTZ keeps its offset; a build without the feature answers "This build of Tabletist has no thick mode. Build with the oracle-thick feature."
- [ ] Check: a default `cargo build` pulls neither `oracle` nor `odpic-sys`; `cargo test --features oracle-thick` against an NNE-required container (`SQLNET.ENCRYPTION_SERVER=REQUIRED`) connects, thin gets the sentence.
- [ ] Commit: "Add an opt-in thick mode behind the oracle-thick feature".

### Task 16: Website and README

- [ ] `docs/_reference/connections.md` Oracle section, `docs/_reference/settings-and-files.md` (`connections.oracle`, version 11, `oracle.client_library`), `docs/_guide/speed-and-security.md` (read-only caveat, TLS, no NNE in thin), `docs/_guide/getting-started.md`, `docs/_guide/what-is-tabletist.md`, `docs/index.md`, `README.md`. `cd docs && bin/check`. These pages are written ahead of the code on branch `oracle-docs`; re-read each against what Tasks 5 to 15 built before merging.
- [ ] Commit: "Document Oracle connections".
