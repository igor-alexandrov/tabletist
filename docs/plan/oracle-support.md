# Oracle Database support: research and implementation plan

Status: plan only, nothing implemented. Written 2026-12-01 against `main`
at Tabletist 0.8.0 (root `Cargo.toml`). Companion files:

- [oracle-driver-evaluation.md](oracle-driver-evaluation.md): the Rust
  driver options, Instant Client licensing and platforms, with sources.
- [oracle-sql-semantics.md](oracle-sql-semantics.md): what Oracle's SQL
  does differently, and where Tabletist's code meets each difference.
- [oracle-test-infra.md](oracle-test-infra.md): Oracle in docker, the
  compose service, the CI job and `TABLETIST_TEST_ORACLE_URL`.

Precedent followed: the Files connection type, which added `Driver::Files`
and `Dialect::DuckDb` (`docs/superpowers/specs/2026-10-30-files-connection-design.md`,
`docs/superpowers/plans/2026-10-30-files-connection-1-read-only.md`). Like
it, Oracle is delivered in runs, a pull request each, and the run 1 plan
should be cut from this document into `docs/superpowers/plans/` in that
format (checkbox tasks with full code) once the owner has answered the open
questions below.

## Owner decisions (2026-12-01)

These answer the open questions in section 11 and override the plan text
wherever the two disagree.

- **Local use only.** Tabletist is built and run locally for the owner.
  GitHub is only a place to keep the code. So: no release or packaging
  work (section 6 is out of scope), no CI job (section 7 is out of scope),
  no AUR or Homebrew changes, no signing or notarization. Tests run by hand
  against a local docker Oracle. The `AGENTS.md` checks (fmt, clippy, test,
  doc) still run locally before each commit.
- **Driver:** `oracledb` (thin, pure Rust), pinned to an exact version.
  Fallback `oracle-rs`.
- **Thick mode from the start.** The design includes an opt-in thick mode
  through the `oracle` crate and an Instant Client the user installs.
  Because the app is local-only, the Instant Client licence and bundling
  problems (section 6, driver evaluation) do not apply: nothing is
  redistributed. Thick mode is behind a cargo feature or a runtime
  setting so the default build stays pure Rust. The owner's machine is
  Apple Silicon, so use the arm64 Instant Client. It must cover what thin
  mode cannot (native network encryption). 11g is not a goal.
- **ring only.** If `oracledb` cannot build on ring, patch or fork it, or
  use the fallback. aws-lc is not accepted.
- **Minimum server: 19c.**
- **v1 is read-only** (browse and query). Editing and DDL come in a
  second run.
- **Form:** host, port and service name up front, with SID, TNS alias and
  wallet under an Advanced section.
- **Schemas:** show all, including Oracle-maintained ones. No hiding
  setting.
- **Agents:** Off or Read.
- **Test server:** docker `gvenzl/oracle-free` (23ai) only.
- **Design board:** not needed. The form is built directly with the
  Advanced section.
- **Spike scope:** phase 0 proves both thin mode and thick mode on Apple
  Silicon, including that an arm64 macOS Instant Client exists and works
  with the `oracle` crate (not verified by the research).

## 1. Summary and recommendation

- **Driver: `oracledb`**, Oracle's own pure-Rust "thin" driver
  (`26.0.0-beta.6`, UPL-1.0 OR Apache-2.0, maintained by Oracle, blocking
  API), pinned to an exact version and called on `spawn_blocking` as
  rusqlite is in `sqlite.rs`. It needs no Oracle Instant Client, so all
  five release targets (Linux x86_64/aarch64, Windows x64/arm64, macOS
  universal) keep "download and run". Fallback: `oracle-rs` (pure Rust,
  tokio). A thick, Instant-Client-based path on the `oracle` crate is a
  possible later opt-in for servers that require Native Network
  Encryption, never bundled. Evidence:
  [oracle-driver-evaluation.md](oracle-driver-evaluation.md).
- **Ship first: v1, read-only browse and query**, Oracle 12.2+ (19c and
  23ai tested), over TCP, TLS (TCPS), wallet and SSH tunnel, with agents
  limited to Off or Read without hidden tables or masked columns.
  Editing and DDL (v2) follow in a second run once the read path is
  stable on the beta driver.
- **Phase 0 first**: a one-week, time-boxed spike that proves the driver
  builds on ring with the operating system's roots, cancels a running
  query, streams and types the Bookshop data, on all five targets. Stop or
  switch driver if it fails.
- **Effort** (one developer who knows the code base): phase 0 3 to 5 days;
  v1 5 to 8 weeks; v2 3 to 5 weeks; v3 4 to 8 weeks. Assumptions in
  section 10.

## 2. Scope levels

| Level | What the user gets | Recommendation |
| --- | --- | --- |
| **v1: read-only browse and query** | Oracle in the Type row; Host/Port/Service, SID, TNS alias, wallet, URL, SSH; TLS modes; sidebar of schemas (Oracle-maintained ones hidden), tables, views, materialized views, sequences, synonyms; Structure (columns, keys, indexes, constraints, comments); DDL view (`DBMS_METADATA` with a catalog-built fallback); rows with filter, sort, paging, count, export; SQL editor with Oracle tokenizer, keywords, autocomplete, `;` and `/` script splitting, PL/SQL blocks run in Write mode only; cancel; history; quick open; agents Off or Read. Every Oracle connection is forced read-only (as Files run 1 was: `Connection::connect_with` opens it read-only whatever is asked). | **Ship first.** One pull request. |
| **v2: editing and DDL** | Grid edits, insert, delete, the review SQL and conflict check (`SELECT ... FOR UPDATE NOWAIT`, ORA-00054 as busy), `ROWID` as the key of a table without a primary key, empty-string-is-NULL handled, comment edits, DDL actions the other engines have (`src/ui/ddl.rs`), Write mode scripts with the implicit-commit warning. | Second pull request. |
| **v3: parity and Oracle extras** | Agents' hidden tables and masked columns (needs plan reading), `DBMS_OUTPUT` after a block, `EXPLAIN PLAN` view, packages/procedures/triggers/types in the tree with their source, SYSDBA auth, `EXEC`, PL/SQL formatter, Easy Connect Plus options in the form, optional thick mode. | Later, item by item, on demand. |

## 3. Driver decision (short form)

| Requirement | `oracledb` thin | `oracle` (ODPI-C) | `oracle-rs` | ODBC |
| --- | --- | --- | --- | --- |
| Nothing to install for the user | yes [V] | no: Instant Client [V] | yes [V] | no |
| Windows arm64 | yes (pure Rust) [U] | impossible: no IC build [V] | yes [U] | impossible |
| macOS universal DMG | yes [U] | per-arch IC, entitlement [U] | yes [U] | no |
| Vendor-maintained | yes, beta [V] | no, last release 2025-01 [V] | no, one author [V] | n/a |
| rustls on ring, OS roots | not by default: rustls defaults (aws-lc) and webpki-roots [V deps, U effect] | n/a | rustls no-defaults, tokio-rustls defaults [V deps, U effect] | n/a |
| Cancel a running call | no API in beta.6 [V] | yes [U] | [U] | yes [U] |
| NNE-only servers, 11g | no [V for thin] | yes [V] | no | yes |

Sources and detail: [oracle-driver-evaluation.md](oracle-driver-evaluation.md).
[V] verified with a URL there, [U] to prove in phase 0.

## 4. Architecture

Oracle is a sixth `Driver` and a sixth `Dialect`, wired exactly as the
others; nothing in the interface talks to the driver.

```
src/ui/connect_dialog  ── Action ──>  App::apply (src/app.rs)
                                         │
crates/tabletist-core/src/backend.rs  (backend runtime, never the UI thread)
                                         │  tabletist_db::Connection
crates/tabletist-db/src/lib.rs   Inner::Oracle(Box<oracle::Conn>)
                                         │  impl Adapter (adapter.rs)
crates/tabletist-db/src/oracle.rs  + oracle/{catalog,script,write,views,hidden}.rs
                                         │  spawn_blocking
                                    oracledb::Connection (blocking, Send + Sync)
```

Key points:

- `crates/tabletist-db/src/spec.rs` lines 13-22: `Driver::Oracle`
  (`#[serde(rename = "oracle")]`), `default_port` 1521 (lines 25-31),
  `label` "Oracle", `dialect()` (lines 44-52) maps to `Dialect::Oracle`.
  `ConnectSpec` (lines 108-132) gains Oracle-only optional fields, each
  `skip_serializing_if = "Option::is_none"` as `bigquery_key` is:
  `oracle: Option<OracleTarget>` with `enum OracleTarget { Service(String),
  Sid(String), Alias { name, tns_admin: PathBuf }, Descriptor(String) }`
  and `wallet: Option<PathBuf>`. The wallet password goes into
  `Secrets` (the keyring), never into the file, and is never logged.
  Reuse `database` for the service name if the owner prefers fewer fields
  (open question 6).
- `crates/tabletist-db/src/dialect.rs` lines 11-20: `Dialect::Oracle`.
  Every method that matches gets an Oracle arm; `placeholder` (line 311)
  stops being a constant.
- `crates/tabletist-db/src/lib.rs`: `Inner::Oracle` (beside lines
  105-108), connect arm (lines 126-140), and every forwarding `match
  &self.inner` (16 sites). `CancelInner::Oracle` (lines 889-933).
- `crates/tabletist-db/src/oracle.rs` (new): the adapter. One
  `Arc<oracledb::Connection>` per session behind the same "one call at a
  time" discipline the SQLite adapter keeps; every call is
  `tokio::task::spawn_blocking`. Encryption flag from the connect string
  (TCPS) for `is_encrypted`.
- TLS: `TlsMode` (spec.rs lines 58-65) maps to the protocol: `Disable` =
  TCP; `Require` = TCPS without host-name check; `VerifyCa` / `VerifyFull`
  = TCPS with `ssl_server_dn_match`; `Prefer` has no Oracle meaning (the
  listener port decides TCP or TCPS): show only the modes that apply, as
  the dialog does per driver. A CA file (`ca_file`) needs the driver to
  accept a PEM root (wallet folder `ewallet.pem` does) [U].
- SSH: `ssh::Tunnel::open(ssh, host, port, ...)` (ssh.rs line 403) as for
  PostgreSQL and MySQL; the Easy Connect string names the tunnel's local
  port. TNS alias with SSH is refused (the alias has its own host).
- Read-only: Oracle's `SET TRANSACTION READ ONLY` does not stop DDL and
  an autonomous-transaction function can write
  ([oracle-sql-semantics.md](oracle-sql-semantics.md#transactions-and-the-read-only-fence)).
  The Oracle adapter refuses every non-query statement itself in
  `ScriptMode::ReadOnly`, before the server sees it, and the dialog says a
  truly read-only connection needs a `SELECT`-only user.

### Cancel

`oracledb` beta.6 has no break/reset call **[V]**. Options, in order:

1. **Upstream**: ask for `Connection::cancel()` (python-oracledb thin has
   it, the protocol supports it). Best answer; not in our control.
2. **`call_timeout`**: `set_call_timeout` bounds each round trip **[V]**.
   Use it for the editor's statement timeout, not for a user's Stop.
3. **A second session**: on Stop, open (or keep, as MySQL's `Spare`
   does in `CancelInner::MySql`) a second session and run
   `ALTER SYSTEM CANCEL SQL '<sid>, <serial#>'` (18c+) with `session_id()`
   and `serial_num()` from the first **[V methods, U privilege]**. Needs
   `ALTER SYSTEM`, which ordinary users lack.
4. **Drop the session**: close the socket from another thread (the
   connection is `Sync`) and reconnect. Always possible; the server
   notices later and rolls back. The tab reconnects and says so.

Phase 0 must establish which of 1, 3 and 4 work. v1 ships with 4 as the
floor and 3 when it is allowed.

### Exact inventory of files to change

Counted on 2026-12-01 with
`grep -rn "Driver::\|Dialect::" --include=*.rs . | grep -v target`:
**2,203 lines in 128 files** name a `Driver::` or `Dialect::` variant.
Every exhaustive `match` there fails to compile when the variants are
added (the point of `AGENTS.md`'s "name every variant" rule and
`tests/engines.rs`), so the compiler gives the to-do list; the count of
lines is an upper bound on the arms to write (tests and non-match uses
included).

| Area | Files (match-site lines) |
| --- | --- |
| DB core: dialect, SQL, agents | `crates/tabletist-db/src/sql.rs` (251), `dialect.rs` (215), `agent.rs` (208), `agent/hidden.rs` (36), `complete.rs` (35), `spec.rs` (33), `agent/views.rs` (32), `agent/hidden/masked.rs` (27), `sql/format.rs` (26), `lib.rs` (16), `class.rs` (14), `files.rs` (10), `ddl.rs` (7), `reserved.rs` (4), `fixtures.rs` (4), `write.rs` (2), `catalog.rs` (1) |
| Other engines' adapters (arms that mention all dialects) | `sqlite.rs` (19), `mysql.rs` (15), `duck.rs` (15), `duck/edit.rs` (15), `bigquery.rs` (14), `pg/hidden.rs` (9), `pg/write.rs` (8), `mysql/write.rs` (8), `duck/attach.rs` (8), `sqlite/write.rs` (7), `pg.rs` (6), `mysql/views.rs` (5), `mysql/hidden.rs` (5), `pg/views.rs` (4), `pg/script.rs` (3), `mysql/script.rs` (3), `sqlite/fence.rs` (2), `duck/database.rs` (2), `pg/ddl.rs` (1), `mysql/script/write.rs` (1) |
| Core (`crates/tabletist-core/src`) | `dates.rs` (99), `edit.rs` (98), `model.rs` (90), `labels.rs` (32), `connections/file.rs` (25), `review.rs` (22), `json_part.rs` (17), `completion.rs` (17), `backend/agents.rs` (17), `managed.rs` (16), `export.rs` (16), `format.rs` (12), `backend.rs` (11), `connections/join.rs` (10), `connections/groups.rs` (10), `session.rs` (9), `backend/export.rs` (5), `backend/attach.rs` (4), `key_picker.rs` (3), `env.rs` (3), `connections.rs` (2), `fixtures.rs` (1), `export_sheet.rs` (1) |
| Interface (`src/`) | `app.rs` (105), `ui/sql_results.rs` (27), `ui/workspace.rs` (20), `ui/sql_text.rs` (15), `ui/ddl.rs` (15), `ui/connect_dialog/mod.rs` (12), `ui/date_line.rs` (11), `ui/picker.rs` (10), `ui/export.rs` (9), `ui/start.rs` (7), `ui/mod.rs` (7), `app/commands.rs` (6), `ui/connect_dialog/join.rs` (6), `ui/structure.rs` (5), `ui/connect_dialog/choice.rs` (5), `shots.rs` (5), `ui/connect_dialog/terminal.rs` (4), `ui/connect_dialog/sheet.rs` (4), `ui/calendar.rs` (4), `ui/review.rs` (4), `app/history.rs` (4), `testing.rs` (3), `ui/connect_dialog/agents.rs` (2), `promo/server.rs` (2), `app/source_names.rs` (2), `ui/settings/editor_preview.rs` (1), `ui/cell_editor.rs` (1) |
| MCP server | `crates/tabletist-mcp/src/tools/connections.rs` (5), `tools/schema.rs` (1), `refusal.rs` (1), `tests/support/mod.rs` (1) |
| Tests that list engines | `src/ui/ddl_act_tests.rs` (41), `ddl_tests.rs` (40), `date_tests.rs` (29), `calendar_tests.rs` (29), `tests/engines.rs` (25), `crates/tabletist-db/tests/agent.rs` (27), `ui/files_tests.rs` (22), `ui/editor_results_tests.rs` (14), `crates/tabletist-db/tests/files.rs` (11), `tests/ddl.rs` (10), `ui/comment_tests.rs` (9), `tests/mysql.rs` (8), and 30 more files with 1 to 4 lines each |

Files to change that name no variant:

- `crates/tabletist-db/Cargo.toml` (+ `oracledb`, with a comment as
  every crate there has), `Cargo.lock`; root `Cargo.toml` unchanged.
- New: `crates/tabletist-db/src/oracle.rs`, `oracle/{catalog,script,views,write,hidden,ddl}.rs`
  (split as `pg/` and `mysql/` are), `crates/tabletist-db/tests/oracle.rs`,
  `compose/oracle-init/*.sql`.
- `compose.yaml` (service `oracle`), `.github/workflows/ci.yml` (job
  `oracle`), `AGENTS.md` ("Checks": the Oracle URL and compose service),
  `crates/tabletist-db/Cargo.toml` `description`.
- `crates/tabletist-core/src/connections/file.rs`: `VERSION` is 10
  (line 36); an Oracle connection's new fields need version 11, written
  only when an Oracle connection is saved (as `FILES_VERSION` was), so an
  older app still reads files without Oracle entries.
- `src/ui/connect_dialog/mod.rs` lines 54-65 (type description, which
  types are files) and 1233-1237 (URL placeholders: add
  `oracle://user@host:1521/service`); `choice.rs` line 22 (the Type
  row's options); a new `connect_dialog/oracle.rs` for the Service/SID/
  Alias/Descriptor choice and the wallet folder, both looks (macOS sheet
  and Omarchy terminal).
- `crates/tabletist-core/src/keymap.rs`: new commands only if the Oracle
  form needs a key of its own (a target choice can reuse `FormChoose`;
  a folder pick reuses `FormPick`, both from the Files run). Expect none.
- `assets/i18n/tabletist.pot`, `pt-BR.po`, `ru.po` through
  `assets/i18n/update.sh`.
- Website: `docs/_reference/connections.md` (Oracle section),
  `docs/_reference/settings-and-files.md` (new `connections.toml` keys,
  version 11), `docs/_guide/omarchy.md` (form keys, if any),
  `docs/_guide/speed-and-security.md` (read-only caveat, TLS, no NNE),
  `docs/_guide/getting-started.md` / `what-is-tabletist.md` (engine
  lists), `README.md`.
- `src/shots.rs` scenes: none required; Bookshop shots stay PostgreSQL.

## 5. Phases

Each phase lists files, tests, checks and commits. Every commit passes
the four checks in `AGENTS.md`:

```bash
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace --all-targets
RUSTDOCFLAGS='-D warnings' cargo doc --locked --workspace --no-deps
```

plus, from phase 1 on, the Oracle suite:

```bash
docker compose up -d --wait oracle
TABLETIST_TEST_ORACLE_URL=oracle://tabletist:tabletist@localhost:51521/FREEPDB1 \
  cargo test --locked -p tabletist-db --lib --test oracle --test agent --test ddl --test export --test lookup
```

### Phase 0: spike (time box: 5 working days)

Throwaway branch, nothing merged. Prove, in a scratch crate in the
workspace (so the same lints, MSRV and lockfile rules apply):

| # | What to prove | Success criterion |
| --- | --- | --- |
| 0.1 | `oracledb` builds with ring only | `cargo tree -i aws-lc-rs` empty on the release targets, or an agreed path (upstream feature, accepting aws-lc with cmake/NASM on Windows, or a patch) |
| 0.2 | It trusts the OS roots / a chosen CA | TCPS to a server with a private CA succeeds through `rustls-native-certs` or a PEM; fails cleanly without it |
| 0.3 | Builds and links on all five targets | `cargo build --release --target` for x86_64/aarch64 Linux, x64/arm64 Windows (cross from x64 as `release.yml` does), both macOS slices + `lipo`; no new DLL in `dumpbin /dependents` |
| 0.4 | Connect forms | Easy Connect, SID descriptor, TNS alias with `set_config_dir`, a wallet folder (Autonomous DB free tier), through an SSH tunnel's local port |
| 0.5 | Types | Every Bookshop column type plus DATE, TIMESTAMP TZ/LTZ, NUMBER(38), BINARY_DOUBLE, CLOB 1 MB, BLOB, RAW, ROWID, INTERVAL, LONG, JSON, BOOLEAN (23ai) round-trip as text faithfully |
| 0.6 | Streaming | 1M rows through `Cursor` with flat memory; first page under 200 ms on loopback |
| 0.7 | Cancel | Which of upstream cancel, `ALTER SYSTEM CANCEL SQL`, closing the socket from another thread stops `SELECT ... FROM dual CONNECT BY level < 1e9` within 2 s, and leaves the app usable |
| 0.8 | Errors | `ORA-` code and message reachable structurally (for `busy`, auth failure, NNE refusal) |
| 0.9 | sqlparser `OracleDialect` | Parses the 50 most common read shapes (CTE, `FETCH FIRST`, `CONNECT BY`, `(+)`, `PIVOT`, analytic functions); list what fails |
| 0.10 | CI cost | Measure pull + start of `slim`, `slim-faststart` on `ubuntu-latest` |

Exit: a one-page report appended to this file, the driver decision
confirmed or switched to `oracle-rs` (re-run 0.1 to 0.8 with it), and the
cancel strategy fixed. If neither pure-Rust driver passes 0.1 to 0.5,
stop and bring it to the owner: the remaining path is thick mode, which
changes the product promise.

### Phase 1 (v1, run 1): read-only end to end

One pull request. Ordered commits (each one topic, each green):

1. **Spec and plan.** `docs/superpowers/specs/<date>-oracle-connection-design.md`,
   `docs/superpowers/plans/<date>-oracle-1-read-only.md` cut from this
   file with the owner's answers.
2. **Add `Driver::Oracle` and `Dialect::Oracle` with arms everywhere.**
   All 128 files: the compiler lists them. For behaviour not built yet,
   the Oracle arm takes the closest existing behaviour that is safe and
   the adapter returns "not supported on Oracle yet" errors; no `_` arm.
   `Connection::connect` for Oracle returns `Error::Unsupported` until
   commit 4. Tests: `tests/engines.rs` unchanged and green; a test that
   `Driver::Oracle.default_port() == 1521` and its serde name is
   `"oracle"`; extend the generic per-dialect tests that loop over every
   dialect (find them with `grep -rn "for dialect in" crates src`).
   Large but mechanical; split by crate if review asks (db, core, app),
   each still compiling.
3. **Oracle quoting, names, placeholders, paging in `dialect.rs`.**
   `quote_ident` (no embedded `"`), `ident` (upper-case bare words),
   `placeholder` `:n`, `OFFSET/FETCH` in `select_row`, `select_rows`,
   `shown_rows`, `export_rows`, `count_rows`, `lookup`, `as_text`.
   Unit tests in `dialect.rs` for each, with the exact SQL text.
4. **Add the `oracledb` dependency and connect.** `Cargo.toml` entry with
   its comment (why, which features), `Cargo.lock`. `oracle.rs`: `Conn::
   connect` from `ConnectSpec` (Easy Connect / SID / alias / wallet / SSH),
   `is_encrypted`, `server_version` (`Connection::version()`),
   `session_zone` (`SESSIONTIMEZONE`), `cancel_handle` per phase 0.
   Error mapping to `crate::Error` with the ORA code kept. URL parsing of
   `oracle://` in `spec.rs`. Tests: URL round-trips (unit); connect,
   version, wrong password, unreachable host, NNE-required message (if
   reproducible) in `tests/oracle.rs` (skipped without the URL).
5. **Compose service and CI job.** `compose.yaml`, `compose/oracle-init/`,
   `ci.yml` job `oracle`, `AGENTS.md` "Checks" paragraph. Test: the job
   runs commit 4's tests.
6. **Catalog: schemas, objects, describe.** `oracle/catalog.rs`:
   `list_databases` (one entry: the PDB/service name), `list_schemas`
   (`ALL_USERS`, Oracle-maintained hidden), `list_objects` (tables, views,
   materialized views, sequences, synonyms), `describe` (columns, PK, UK,
   FK, checks, indexes, comments, identity). Tests against the Bookshop
   fixture written in Oracle DDL (`fixtures.rs` gains Oracle's
   `CREATE TABLE`s), including a mixed-case quoted table name and a
   synonym.
7. **Rows: fetch, count, open, stream, export, lookup.** Value conversion
   table from [oracle-sql-semantics.md](oracle-sql-semantics.md#values);
   LOB previews; `DATE` as a moment. Tests: each type's text, paging
   stable across pages, a 10k-row stream, export CSV byte-exact.
8. **DDL view.** `ddl()` through `DBMS_METADATA.GET_DDL` with catalog
   fallback (ORA-31603). Tests: own table, another schema's table without
   the role (fallback), view, sequence. Extend `tests/ddl.rs`.
9. **SQL editor: tokenizer, keywords, reserved words, statement split.**
   `sql.rs` Oracle arms (`q'[...]'`, no backslash escapes, `:name`),
   Oracle keyword and reserved lists, the `;`/`/` splitter with PL/SQL
   blocks. Unit tests: a script of SQL, an anonymous block, a `CREATE OR
   REPLACE PACKAGE BODY` with nested `BEGIN/END`, a `/` inside a string
   and a comment, a trailing `;` stripped from SQL and kept after `END`.
10. **Script run (read-only) and cancel.** `run_script` in ReadOnly mode:
    `SET TRANSACTION READ ONLY`, refuse non-queries before sending,
    rollback after. Cancel wired per phase 0. Tests: DML refused with the
    sentence, DDL refused, a long query cancelled within 2 s, the session
    still usable (or reconnected) after.
11. **Autocomplete and formatter.** `complete.rs`, `tabletist-core/src/completion.rs`
    (upper-case names, case-insensitive prefix), `sql/format.rs` (Oracle =
    PostgreSQL rules for SQL, blocks untouched). Headless UI test in
    `src/ui/complete_tests.rs` with an Oracle workspace.
12. **Agents: Off or Read.** `agent.rs` `OracleDialect` (lines 531-535),
    refused packages and user functions, `:` binds; `Refusal` for hidden or
    masked rules on Oracle (as `NotKeptOnFiles`); MCP `tools/connections.rs`
    tells agents the engine is Oracle. Tests: `tests/agent.rs` Oracle arm
    (allowed reads, `DBMS_` call refused, `UTL_HTTP` refused, DDL
    refused, hidden-table rule refuses every read).
13. **Connection dialog and list.** Type row option, Oracle fields (both
    looks), TLS modes shown for Oracle, wallet folder pick, URL tab,
    `connections.toml` version 11, list rows (`ui/picker.rs`), "Open
    read-only" fixed on. Headless tests in a new `src/ui/oracle_tests.rs`
    (dialog fields, save and reload, URL paste fills the form, version 11
    written only with an Oracle entry). Run `assets/i18n/update.sh`.
14. **Website and README.** Pages listed in section 4; screenshots none.
    `cd docs && bin/check`.

### Phase 2 (v2, run 2): editing and DDL

Files: `oracle/write.rs` (new), `dialect.rs` (`update_row`, `insert_row`,
`delete_row`, `delete_run`, `select_row` with `FOR UPDATE NOWAIT`,
`busy` for ORA-00054 / ORA-30006, `value_literal`, `pending_literal`),
`tabletist-core/src/edit.rs` and `review.rs` (empty text means NULL; LOB
columns out of the conflict check; `ROWID` key), `src/ui/ddl.rs` (the DDL
actions with Oracle syntax: `ALTER TABLE ... MODIFY`, `RENAME COLUMN`,
`COMMENT ON`), `ui/structure.rs`. The "read-only fixed on" from run 1 is
lifted.

Commits: (1) `ROWID` as a row key; (2) update/insert/delete SQL and their
unit tests; (3) conflict check and busy errors; (4) empty string = NULL in
edit and review, with a test that saving `''` reads back NULL and the
review says so; (5) Write-mode scripts with the implicit-commit warning
for DDL; (6) DDL actions; (7) comment edits; (8) website (editing page:
Oracle notes). Tests: `tests/oracle.rs` write suite, `tests/insert_audit.rs`
and `tests/delete_rows.rs` Oracle arms, `src/ui/ddl_tests.rs` and
`ddl_act_tests.rs` Oracle cases.

### Phase 3 (v3): parity, each item its own small pull request

Hidden tables and masked columns for agents (plan reading through
`EXPLAIN PLAN` + `DBMS_XPLAN` or `V$SQL_PLAN`), `DBMS_OUTPUT`, plan view,
program units in the tree, SYSDBA, Easy Connect Plus options, optional
thick mode (separate decision, see open question 2).

## 6. Packaging and distribution

With the thin driver nothing Oracle-specific is shipped:

| Platform | Change | Check |
| --- | --- | --- |
| macOS universal DMG (`release.yml` 137-158, `packaging/macos/`) | none: Rust code in both slices | `lipo -info`, notarization passes, Gatekeeper opens; no new entitlement |
| Linux tar.gz and AppImage (`packaging/linux/appimage.sh`) | none | AppImage runs on a clean Ubuntu; `ldd` shows no new library |
| Windows x64 and arm64 zip and installer (`packaging/windows/tabletist.iss`) | none | `dumpbin /dependents` check in `release.yml` 75-81 stays green |
| AUR (`packaging/arch/`), Homebrew cask and formula (`packaging/homebrew/`) | none; the formula builds from source, so a new C or cmake build dependency (aws-lc, if accepted) must be added there | `packaging.yml` builds the formula on macOS and Linux |

Binary size grows by the driver (pure Rust, no C): measure in phase 0
(expect a few MB) **[U]**.

If thick mode is ever added (open question 2): never bundled (licence,
[oracle-driver-evaluation.md](oracle-driver-evaluation.md#oracle-instant-client-licensing-and-availability));
the user installs Instant Client; the app looks in a configured folder,
`$ORACLE_HOME` / `$DYLD_LIBRARY_PATH`-free paths, and on macOS needs the
`disable-library-validation` entitlement in the signed app; not
available on Windows arm64; universal macOS needs the user to install the
slice for their CPU. That is a support burden the project has avoided so
far.

## 7. CI and docker

See [oracle-test-infra.md](oracle-test-infra.md): `gvenzl/oracle-free`
(multi-arch, native on Apple Silicon), compose service `oracle` on
`127.0.0.1:51521`, user `tabletist`/`tabletist`, PDB `FREEPDB1`,
`TABLETIST_TEST_ORACLE_URL=oracle://tabletist:tabletist@localhost:51521/FREEPDB1`,
a Linux-only `oracle` job in `ci.yml` mirroring the `postgres` job. Not
covered by CI: 19c/21c, NNE, RAC; test 19c by hand before release.

## 8. i18n, keymap, docs and website duties (from AGENTS.md)

- Every new user-facing string is a whole phrase with named placeholders
  (`"Can't connect to {service}: {message}"`), counts through `ngettext`,
  names drawn later marked with `i18n::msgid`. Run `assets/i18n/update.sh`
  in each commit that adds strings; CI's `translations` job runs it with
  `--check`. New strings show in English until `pt-BR.po` and `ru.po`
  have them.
- Expected new strings (for the owner's yes, as the Files plan listed
  them): "Oracle", "Service name", "SID", "TNS alias", "Folder with
  tnsnames.ora", "Wallet folder", "Wallet password", "Oracle-maintained
  schemas are hidden.", "Oracle connections open read-only in this
  version.", "This server requires Oracle Native Network Encryption,
  which Tabletist does not support. Ask for a TLS (TCPS) listener.",
  "Read-only mode can't stop DDL on Oracle; use a user with only SELECT
  grants.", "{command} is a SQL*Plus command, not SQL.", "The statement
  was stopped by closing the session; reconnected."
- Keys: only through `crates/tabletist-core/src/keymap.rs`; no key is
  spelled elsewhere (`tests/keys.rs`). Expect to reuse `FormChoose` and
  `FormPick`; if a new command is needed, add it with macOS and Omarchy
  keys and update `docs/_reference/keyboard-shortcuts.md`,
  `docs/_guide/macos.md`, `docs/_guide/omarchy.md`.
- Text only through `TextRole`s, focus only through `src/ui/focus.rs`.
- Views take `ui::Paint` and the state they show, return `Action`s, and
  never gain an `App` argument: the Oracle form section follows that.
- Website pages in section 4; links with `{% link %}`; no version named.
- No em dashes anywhere, in code comments, strings or pages.

## 9. Risks and unknowns, ranked

| # | Risk | Likelihood / impact | Mitigation |
| --- | --- | --- | --- |
| 1 | **The driver is a beta** with a changing API and young code (first beta 2026-08-06) | High / high | Exact pin, an adapter layer of our own, upgrade as its own commit; phase 0 tests; fallback `oracle-rs` |
| 2 | **TLS stack clash**: rustls default features (aws-lc-rs) and webpki-roots instead of ring and OS roots | High (deps verified) / medium | Phase 0.1-0.2; upstream feature request; owner decides whether aws-lc is acceptable |
| 3 | **No statement cancel** in the Rust thin driver | Certain today / high (a runaway query on production is the case cancel exists for) | Phase 0.7; upstream request; `ALTER SYSTEM CANCEL SQL` when allowed; close-and-reconnect floor |
| 4 | **Read-only fence weaker on Oracle** (DDL implicit commit, autonomous transactions) | Certain / high for agents | Client-side refusal of non-queries; agents refuse user functions and `DBMS_`/`UTL_`; documentation asks for a SELECT-only user |
| 5 | Servers that **require NNE**, and **11g** servers, cannot connect with a thin driver | Medium (on-premises estates) / medium | Clear error; thick mode as a later opt-in; say so on the website |
| 6 | Huge dictionaries (EBS, SAP) make catalog reads slow | Medium / medium | Per-schema queries with `OWNER = :1`, no `ALL_OBJECTS` scans across schemas, measure on a big schema |
| 7 | sqlparser `OracleDialect` misses common syntax, so agents' reads are refused | Medium / low (safe failure) | Phase 0.9 list; upstream fixes to sqlparser |
| 8 | CI time and flakiness from a 1+ GB image | Medium / low | faststart image, path filters, nightly run |
| 9 | 19c behaviour differs from 23ai in tests (e.g. `BOOLEAN`, `JSON`, `SEARCH_CONDITION_VC`) | Medium / medium | Version-gated tests ("a test that expects what only one of them does asks the server's version", as the MariaDB tests do); manual 19c run before release |
| 10 | 128-file change in one commit is hard to review | Certain / low | Mechanical commit kept separate from behaviour; split by crate |

## 10. Effort estimates

Assumptions: one developer who knows Tabletist's code (the Files run 1
took one plan of ~10,000 lines with full code); the phase 0 spike
succeeds with `oracledb`; Oracle Free in docker works on the developer's
machine; reviews turn around within a day; translations are done by the
existing translators, not counted.

| Phase | Estimate | Main uncertainty |
| --- | --- | --- |
| 0 spike | 3 to 5 days | TLS and cancel answers from upstream |
| 1 (v1) | 5 to 8 weeks | Dialog both looks (1 to 1.5 weeks), PL/SQL splitter, cancel |
| 2 (v2) | 3 to 5 weeks | `ROWID` keys and empty-string semantics in edit/review |
| 3 (v3) | 4 to 8 weeks, spread | Plan reading for agents; thick mode would add 2 to 4 weeks plus packaging |

If phase 0 forces `oracle-rs`: add 1 to 2 weeks to v1 for gaps. If it
forces thick mode: re-plan; packaging and support grow substantially.

## 11. Open questions for the owner

1. **Is a beta, vendor-maintained driver acceptable** for a shipped
   feature, with an exact pin? Or wait for `oracledb` 26.x stable?
2. **Thick mode**: ever, as an opt-in for NNE-only and 11g servers, with
   the user installing Instant Client? (Never bundled, by the licence.)
3. **aws-lc-rs**: if `oracledb` cannot build on ring, may the build take
   aws-lc (cmake and NASM on Windows runners and in the Homebrew formula),
   or must Oracle wait for an upstream fix?
4. **Minimum server version**: 12.2 (thin minimum is 12.1, Oracle tests
   19+), or 19c officially?
5. **v1 read-only only**, with Oracle connections forced read-only, as
   Files run 1 did? (Recommended.)
6. **Form**: separate Service / SID / TNS alias fields, or reuse
   `database` for the service and put the rest behind "Advanced"? Do the
   design boards (Tabletist canvas, Connections section) need an Oracle
   board first, as Files had?
7. **Schemas list**: hide Oracle-maintained schemas by default, with a
   setting to show them?
8. **CI**: run the Oracle job on every pull request, or only on paths
   under `crates/tabletist-db/` plus nightly?
9. **Agents on Oracle** in v1: Off or Read without hidden tables and
   masked columns (as Files), or keep agents Off on Oracle until v3?
10. **A 19c test server** for manual release checks: who provides it
    (an Oracle Cloud free Autonomous Database would also test wallets)?

## 12. What this research did not verify

- Building `oracledb` at all (no source or lockfile was changed, per the
  brief): every build, feature, and platform claim about it is **[U]**.
- That rustls defaults really reach aws-lc-rs in this workspace's
  feature resolution (dependency metadata says default features on).
- Behaviour on 12c, 18c, 21c; NNE errors as the Rust driver words them.
- `oracle` crate's `break_execution`, sibyl's async model, ODPI-C's
  dynamic loading details (from memory, not re-read).
- Oracle Free's licence text and its resource limits.
- Oracle SQL facts marked **[K]** in
  [oracle-sql-semantics.md](oracle-sql-semantics.md): standard behaviour,
  to be pinned by integration tests in phase 1.
