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

## Progress (2026-12-01, end of day 1)

Branch `oracle-support`, 62 commits ahead of `main`, nothing pushed. All four
`AGENTS.md` checks pass on the merged tree with the Oracle container running
(6,000+ tests, no failures). Detail and open items: [../todo.md](../todo.md).

| Piece | State |
| --- | --- |
| Research, plan, spike (phase 0) | Done. Driver `oracledb` patched and vendored, cancel works, thick mode proven on this Mac |
| `Driver::Oracle` and `Dialect::Oracle` in every match | Done |
| Vendored `oracledb`, spec fields, `oracle://` URLs, `connections.toml` | Done |
| Connect, error mapping, cancel, 10 s floor | Done (TCPS, wallet, TNS alias, SSH tunnel not run against a server) |
| Catalog: schemas, objects, structure | Done, except sequences (needs a decision) |
| SQL dialect, tokenizer, `;` and `/` splitter, statement classes, reserved words, autocomplete, formatter | Done |
| Agent (MCP) gate, Off or Read | Done at the gate level, not run against a live Oracle |
| Connect dialog and connections list | Done, tested headless only, nobody has looked at it |
| Compose service, init scripts, CI job | Done, the CI job has not run on GitHub |
| Spec, run plans, website pages | Done |
| **Rows: fetch, count, open, stream, export, lookup** | **Not built** (stubs return "not supported") |
| **Script execution and the read-only fence** | **Not built** |
| **DDL view** | **Not built** |
| **Thick mode (`oracle-thick`) and its setting** | **Not built** |

Deviations from this plan found in review (the code is right, the text above
is not): the URL tab only accepts `oracle://` URLs and writes none; the alias
form is `oracle:///?alias=NAME&tns_admin=DIR`; a plain service connection
saves as `connections.toml` version 3 (version 11 only with a SID, alias,
descriptor or wallet); the wallet password mode is a flat `wallet_password`
key; Oracle sequences are not listed; a PL/SQL block sent by an agent is
refused as a block (`NotAllowed`), not as several statements.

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

## Phase 0 report

Run 2026-12-01 on macOS arm64 (Apple Silicon), Rust 1.98.0, against
`gvenzl/oracle-free:slim-faststart` (Oracle AI Database 26ai Free, 23.26.3.0.0,
PDB `FREEPDB1`, SID `FREE`, app user `tabletist`) in docker (OrbStack).
Everything below was run on this Mac only. Other targets (Linux, Windows,
macOS x86_64) were **not built**; where they matter it is said, and the claim
comes from reading dependencies. The working code is in
[spike/](spike/) (reference, not a workspace member; the patch to `oracledb`
is `spike/oracledb-ring-cancel-nne.patch`).

### Result table

| # | Item | Result | Evidence |
| --- | --- | --- | --- |
| 0.1 | `oracledb` builds with ring only | **PARTIAL**: FAIL as published, PASS with a small patch to a vendored copy | `oracledb 26.0.0-beta.6` (still the newest on crates.io on 2026-12-01) depends on `rustls ^0.23.42` with default features and calls `rustls::crypto::aws_lc_rs::default_provider()` as fallback. Unpatched: `cargo tree -i aws-lc-rs` shows `aws-lc-rs v1.19.0 -> rustls v0.23.46 -> oracledb`, and `aws-lc-sys v0.47.0` is compiled. No cargo feature turns it off (the crate has one feature, `arrow`). Patched copy (rustls `default-features = false, features = ["ring","std","tls12","logging"]`, fallback provider `ring`): `cargo tree -i aws-lc-rs` and `-i aws-lc-sys` print "did not match any packages", `ring v0.17.14` is the provider. Release build of a binary that only streams rows is 3.2 MB (std included) |
| 0.1b | Roots: ring vs webpki-roots vs OS roots | **PARTIAL** | The crate hard-codes `webpki_roots::TLS_SERVER_ROOTS` in `CustomClientCertResolver::new` and offers no way to pass a `ClientConfig` or a CA file (a wallet's `ewallet.pem` without a private key is added to that store). Patch replaces it with `rustls-native-certs` (version 0.8, the one the workspace already locks). **Compiles; TCPS to a server was NOT tested** (the free image has no TLS listener configured, building a wallet was out of the time box). 0.2 stays open |
| 0.3 | Builds on the five targets | **NOT RUN** | Only macOS arm64 built. The crate is pure Rust (aes, sha, pbkdf2, rustls on ring, whoami, chrono, uuid, rand), no C, no `cc` build script of its own; with the patch `ring` is the only C/asm dependency, as in the workspace today |
| 0.4 | Connect forms | **PASS** (Easy Connect, descriptor with SERVICE_NAME, descriptor with SID); TNS alias, wallet, SSH tunnel not run | See snippet 1. Easy Connect `host:port/FREEPDB1`, `//host:port/FREEPDB1`, `tcp://host:port/FREEPDB1?connect_timeout=5`: 57 to 93 ms each. `(DESCRIPTION=...(CONNECT_DATA=(SID=FREE)))` connects (lands in `CDB$ROOT`, so only SYSTEM works there; a PDB needs a service name). A bare word with no `tnsnames.ora` is read as a TNS alias and fails with "no configuration directory specified" |
| 0.5 | Types | **PASS with 5 traps** | See "Types" below |
| 0.6 | Streaming 1M rows | **PASS** | `select level, 'row '||level, sysdate, level*1.5 from dual connect by level <= 1000000`: first row 0.25 to 1.0 ms, total 0.53 s (`fetch_array_size(1000)`), 1.5 s (default array size or 100), RSS flat at 7 to 8 MB. A half-read cursor can be dropped and the connection is immediately usable (240 us). Use `conn.statement(sql)?.fetch_array_size(1000).prefetch_rows(1000).build()?.query(&[])` |
| 0.7 | Cancel | **PASS** with a small patch (a `CancelHandle`); upstream has none | See "Cancel" below |
| 0.8 | Errors | **PASS** with 2 gaps | `Error::db_error_code() -> Option<usize>`; `ErrorKind::DbError(DbError)` with `code()`, `message()` (full "ORA-00942: ..." text, no ORA-prefix stripping), `offset()` (character offset of the error in the SQL, handy for the editor). 01017, 00942, 00900, 00936, 01476, 00054 (NOWAIT) all read structurally. Gaps: unreachable host and DNS failure are `ErrorKind::StreamOperation` with the `io::Error` (`Connection refused (os error 61)`) only in `std::error::Error::source()`, no ORA-12541; unknown service is `ErrorKind::InvalidServiceName(conn_id, service, host, port)` "(Similar to ORA-12514)", no code |
| 0.9 | sqlparser `OracleDialect` | **PASS with a list of failures** | Exists in 0.63.0 (and 0.64.0 is current). 44 of 53 cases parse; failures listed below |
| 0.10 | (not in the brief) NNE | **FAIL as published, fixed by patch** | With the server set to `SQLNET.ENCRYPTION_SERVER=REQUIRED`, thin mode **panics** (`todo!()` at `src/messages/connect.rs:100`, `flags1 & NSI_NA_REQUIRED`), it does not return an error. Patch turns it into `ErrorKind::NativeNetworkEncryptionRequired`. Thick mode connected to the same server (27 ms) |
| 0.11 | Thick mode on Apple Silicon | **PASS** | See "Thick mode" below |

### Confirmed driver decision

**`oracledb` 26.0.0-beta.6 (thin), through a vendored and patched copy**, with
`oracle` (ODPI-C) as the opt-in thick path. The unpatched crate cannot be used
under this project's rules (aws-lc, no cancel, a panic on NNE). All three
defects are small (about 80 changed lines, `spike/oracledb-ring-cancel-nne.patch`),
so the choice is: a `[patch.crates-io]` entry pointing at a vendored copy in
the repo (`vendor/oracledb`, exact version) or a fork under
`giovanni-ahold/` as a git dependency pinned to a commit. A fork is cleaner
(the diff is reviewable and rebases onto each beta); the vendored copy needs
no network. Send the three changes upstream too (`oracle/rust-oracledb`). The
`oracle-rs` fallback was **not needed** and was not tried.

What a pin cannot hide: the beta has no semver promise. Keep every call to
`oracledb` inside `crates/tabletist-db/src/oracle/` so a beta bump touches one
module.

### Cancel strategy (decision)

Mechanisms tried, in the order of the plan:

| Mechanism | Result |
| --- | --- |
| Upstream API | None. `Connection` has no `cancel`/`break`; `Connection` methods lock an internal `Mutex<Client>` for the whole call, so nothing else can be done on the same connection while a statement runs (`src/connection/conn_impl.rs`). Only `set_call_timeout` exists |
| `set_call_timeout(Some(2s))` | **Works**: the driver sends an INTERRUPT marker, waits for the reset, returns `ErrorKind::CallTimeoutExceeded` after 2.00 s, and the connection stays usable (verified with a query right after). A timeout, not a user cancel |
| `ALTER SYSTEM CANCEL SQL 'sid,serial'` from a second session as the app user | **FAIL**: `ORA-01031: insufficient privileges` (the app user has only `CREATE SESSION`; `session_privs` shows nothing else) |
| Same as SYSTEM | **Works**: cancels in about 1 s, victim gets `ORA-01013`, connection reusable. Needs `ALTER SYSTEM`, which almost no real user has. If the cancel arrives after the statement ended, the **next** call on that session gets a stale `ORA-01013` (seen once) |
| `ALTER SYSTEM KILL SESSION` as SYSTEM | Works (`ORA-00028 session has been terminated`), kills the connection; also needs privilege |
| Close the socket from another thread | Not tried: `oracledb` does not expose the socket. It would also leave the server running the statement until it next touches the network |
| **Patch: `CancelHandle`** (chosen) | **Works** on plain TCP, no privilege needed |

The patch (`spike/oracledb-ring-cancel-nne.patch`, `src/transport.rs`):

- the socket always has a 100 ms read timeout (`CANCEL_SLICE`); a timed-out
  read is retried by `Transport::receive_packet` (partial packets are kept in
  `read_buf`, so no data is lost) unless an `AtomicBool` flag is set or the
  user's `call_timeout` has passed since the last bytes;
- `Connection::cancel_handle() -> CancelHandle` (`Clone + Send + Sync`) shares
  that flag; `CancelHandle::cancel()` sets it;
- when the flag is seen, the read returns `CallTimeoutExceeded`, and the
  driver's existing recovery path (INTERRUPT marker, RESET, wait) runs, the
  same one `call_timeout` uses;
- the flag is cleared when the next request starts (`send_packets` of a DATA
  packet), so a cancel that arrives when nothing runs is dropped.

Measured (cartesian join `count(*)` that runs for ever, cancel requested at
1.5 s): returned after 1.51 s with `CallTimeoutExceeded`, next query on the
same connection answered in 0.6 ms, a transaction opened before the cancel was
still open (rollback made `count(*)` 0), a stale `cancel()` did not hit the
next call, and `call_timeout` still worked (1.01 s for a 1 s limit). The
latency is at most one slice (100 ms).

Not verified: TCPS (the slice logic reads through `rustls::StreamOwned`,
which keeps partial state when the socket read times out, so it should work;
test it with 0.2). A cancel during a fast streaming fetch never blocks in a
read, so the UI thread should simply stop iterating and drop the `Cursor`
(verified: the connection is usable after dropping a half-read cursor).
The write timeout of `set_call_timeout` was dropped by the patch (read
timeout only); restore it if wanted.

**Strategy for v1:** use `CancelHandle` (store it beside the connection,
`cancel_handle()` is called once after connect, before the connection moves
into `spawn_blocking`). Map `CallTimeoutExceeded` to the app's "cancelled"
state when the user asked for it. Keep a **floor**: if a cancel gets no answer
in 10 s (or the connection reports `DeadConnection`/`StreamOperation`), drop the
connection and reconnect. Offer `ALTER SYSTEM CANCEL SQL` only as an optional
extra when the user has the privilege; not needed. Thick mode: the `oracle`
crate's `Connection::break_execution()` works (1.51 s, `ORA-01013`, connection
reusable), and `Connection` is `Send + Sync` behind an `Arc`.

### Types: how the driver exposes each, and how to render it as text

Run on 23.26 with `spike/types.rs`. Metadata comes from `Cursor::columns()`:
`Metadata::db_type().name()` (`DB_TYPE_*`), `data_type()` (a ready SQL type
string such as `VARCHAR2(10)`, `TIMESTAMP(6) WITH TIME ZONE`, `VECTOR(3,float32)`),
`precision()`, `scale()`, `max_size()`, `nullable()`. Values come from
`Row::get::<T>(i)`; a NULL is `Err(ErrorKind::ValueWasNull)` for non-`Option` T,
so always read `Option<T>` (or match that error as the spike does).

| Oracle type | `DB_TYPE_*` | Read as | Faithful text | Trap |
| --- | --- | --- | --- | --- |
| NUMBER, NUMBER(p,s), NUMBER(38), INTEGER, FLOAT | NUMBER | `OracleNumber` (`to_string()`), also `i64`, `f64`, `String` | `OracleNumber` Display is exact decimal: `12345678901234567890123456789012345678`, `123456789012345678901234567890.123456789`, `0.3333333333333333333333333333333333333333` (40 digits) | `1e125` and `1e-130` print fully expanded (126 and 131 digits); decide a cut-off or scientific form in the grid. Never go through `f64` |
| BINARY_DOUBLE / BINARY_FLOAT | BINARY_DOUBLE / BINARY_FLOAT | `f64` / `f32` | Rust `{}` is shortest round-trip (`3.14159265358979`, `0.1`); infinity prints `inf`, NaN `NaN` | Oracle writes `Inf`, `Nan`; map them |
| VARCHAR2, NVARCHAR2, CHAR, NCHAR, LONG | VARCHAR / NVARCHAR / CHAR / NCHAR / LONG | `String` | exact, UTF-8; CHAR keeps its blank padding; emoji in VARCHAR2 and NVARCHAR2 round-trip | `''` is NULL on Oracle (comes back as NULL) |
| DATE | DATE | `OracleTimestamp` | `to_string()` gives `2026-12-01T14:05:07`; build the Oracle form from `year() month() day() hour() minute() second()` | No time zone. Year before 1 prints `-100-01-01` (not zero-padded, no BC): format it yourself |
| TIMESTAMP(n) | TIMESTAMP | `OracleTimestamp` | `nanoseconds()` is always 9 digits when non-zero (`.123456000`); trim to the column's `scale()` | |
| TIMESTAMP WITH TIME ZONE | TIMESTAMP_TZ | `OracleTimestamp` | **Not faithful**: the value is normalised to UTC and the offset or region is gone (`+05:30` input reads `04:41:12.5Z`; `Europe/Amsterdam` input reads `2025-12-31T23:00:00Z`) | Thin mode cannot give the original zone. For app-built queries (table browse) select `to_char(col, 'YYYY-MM-DD HH24:MI:SS.FF TZR')`; for free SQL show UTC and mark it. **Thick mode keeps the offset** (`2026-12-01 10:11:12.500000000 +05:30`) |
| TIMESTAMP WITH LOCAL TIME ZONE | TIMESTAMP_LTZ | `OracleTimestamp` | Arrives as UTC (`Z`); convert to the session time zone (`SESSIONTIMEZONE`) to show what Oracle shows | |
| INTERVAL DAY TO SECOND | INTERVAL_DS | `OracleIntervalDS` | ISO `P3DT4H5M6.789000000S` from `to_string()`; Oracle form `+03 04:05:06.789000000` from `days() hours() minutes() seconds() nanoseconds()` | Convert |
| INTERVAL YEAR TO MONTH | INTERVAL_YM | `OracleIntervalYM` | ISO `P12Y5M`; Oracle form `+12-05` from `years() months()` | Convert |
| CLOB, NCLOB | default: **LONG / LONG_NVARCHAR** | `String` | exact | **The whole LOB is fetched into memory with the row**: a 64 MB CLOB made RSS 261 MB. Always use `conn.statement(sql)?.fetch_lobs().build()?.query(..)`: the column is then `DB_TYPE_CLOB`/`NCLOB`, read as `Lob` (`io::Read`, returns UTF-8, `get_size()` in UTF-16 units, 100-byte prefix of a 64 MB CLOB in 3.6 ms) and render a prefix with a "load more" |
| BLOB | default: **LONG_RAW** | `Vec<u8>` | hex | Same: use `fetch_lobs()` and read a prefix |
| RAW, LONG RAW | RAW / LONG_RAW | `Vec<u8>` | upper-case hex (`DEADBEEF00FF`) | |
| ROWID, UROWID | ROWID / UROWID | `String` (via `Rowid` Display) | `AAAR5HAAYAAAAANAAA` | |
| JSON (21c+) | JSON | `JsonValue` | Walk the tree | `JsonObject` is a `HashMap`, so key order is lost, and numbers are `OracleNumber`. For faithful text select `json_serialize(col returning clob)` in app-built queries |
| BOOLEAN (23ai) | BOOLEAN | `bool` | `true` / `false` | 23ai only |
| VECTOR (23ai) | VECTOR | `Vector` (not `String`: `get::<String>` fails with "unsupported conversion from vector to String") | needs its own formatter | Out of scope for v1 |
| `dump()`, expressions | VARCHAR | `String` | | |

Other facts: a row of NULLs for all columns reads cleanly; `RID` (`select rowid`)
is a `DB_TYPE_ROWID`; the `oracle` (thick) crate returns TSTZ as text with the
offset and INTERVAL DS as `+03 04:05:06.789000`.

### sqlparser 0.63 `OracleDialect` (item 0.9)

`sqlparser::dialect::OracleDialect` exists in 0.63.0 (`spike/sqlparser_oracle.rs`,
53 shapes). **Parse OK (44):** plain select, CTE, recursive CTE with column list,
`FETCH FIRST n ROWS ONLY`, `OFFSET .. FETCH NEXT`, `FETCH FIRST .. PERCENT WITH TIES`,
`CONNECT BY` with `START WITH`, `NOCYCLE`, `(+)` joins, ANSI outer join,
`PIVOT`, `UNPIVOT`, analytic functions with frames, `LISTAGG .. WITHIN GROUP`,
`q'[..]'`, `q'{..}'`, `q'!..!'`, `nq'[..]'`, `ROWNUM`, `MINUS`, `DECODE`/`NVL`/`NVL2`,
date/timestamp/interval literals, `:name` and `:1` binds, quoted identifiers,
`@dblink`, `SAMPLE (10)`, `CROSS APPLY`, `JSON_TABLE`, `XMLTABLE`, optimizer
hints, `FOR UPDATE [NOWAIT | SKIP LOCKED]`, `INSERT`, `MERGE`, `TRUNCATE`,
`REGEXP_*`, `TABLE(sys.odcinumberlist(..))`, `LNNVL`, trailing `;`, `VALUES`,
`DROP TABLE IF EXISTS`, `seq.NEXTVAL`, multi-table `(+)`.
**Fail (9 cases, 8 distinct shapes; `ORDER SIBLINGS BY` is counted twice), all safe failures for a read-only gate (a refusal, not a pass):**

| Shape | Error |
| --- | --- |
| `CONNECT BY ... ORDER SIBLINGS BY` | "Expected: end of statement, found: order" (`NOCYCLE` alone is fine) |
| `AS OF TIMESTAMP` (flashback query) | found: `timestamp` |
| `MODEL DIMENSION BY ... RULES` | found: `dimension` |
| `PIVOT XML` | "Expected: (, found: xml" |
| `WITH FUNCTION f ... SELECT` (12c inline PL/SQL) | "Expected: AS, found: f" |
| `MIN(x) KEEP (DENSE_RANK FIRST ORDER BY ..)` | found: `(` |
| `EXPLAIN PLAN FOR ...` | found: `for` |
| anonymous PL/SQL block `BEGIN ... END;` | found: `null` |

The `KEEP (DENSE_RANK ...)` and `SIBLINGS` failures are common in real reporting
SQL, so the agent gate will refuse some honest reads until sqlparser is
fixed (upstream issue or a PR). PL/SQL and `EXPLAIN PLAN` are not statements
the parser is meant to read; handle them before parsing (as the plan's
script splitter does). A statement that parses is not proof it parsed
correctly; the spike only checked "no error".

### Thick mode (item 0.11)

**Instant Client for macOS arm64 exists and is a public download, no Oracle
login.** Version 23.26.3.0.0 (Oracle's page
<https://www.oracle.com/database/technologies/instant-client/macos-arm64-downloads.html>
lists Basic, Basic Light, SDK, SQL*Plus, Tools, ODBC, JDBC, each as DMG and PKG).
Downloaded
`https://download.oracle.com/otn_software/mac/instantclient/2326300/instantclient-basiclite-macos.arm64-23.26.3.0.0.dmg`
(66.6 MB; `instantclient-basic-...` is the larger one) with `curl`, mounted
with `hdiutil attach -nobrowse`, and copied to
`/Users/giovanni/oracle-instantclient/instantclient_23_26` (118 MB with the
JDBC jars; the needed libraries are `libclntsh.dylib.23.1` 58 MB,
`libclntshcore.dylib.23.1` 3.6 MB and `libnnz.dylib` 8.2 MB, and the
`libclntsh.dylib` link). The libraries are arm64, signed by Oracle with the
hardened runtime flag. Licence: the DMG carries `BASIC_LITE_LICENSE`, "Oracle
Free Distribution, Hosting, and Use Terms and Conditions" (a different text
from the OTN licence that the driver evaluation quoted for older packages; read
it before redistributing; for local use nothing is redistributed).

**The `oracle` crate (ODPI-C) builds and connects.** `oracle = "0.6.3"`
(`odpic-sys 0.1.1`, ODPI-C compiled by `cc`, so Xcode command line tools are
needed; no cmake, no pkg-config, no Instant Client at build time). The debug
binary links only `CoreFoundation` and `libSystem`; `libclntsh` is `dlopen`ed
at the first `Connection::connect` or `InitParams::init`. 29 crates in the
tree, no rustls. Connected to the container, `server_version()` 23.26.3.0.0,
`Version::client()` 23.26.3.0.0 (`spike/thick_oracle_crate.rs`).

Runtime library lookup (ODPI-C `dpiOci.c`, `dpiContext_createWithParams`, and
what was run):

1. If `InitParams::new().oracle_client_lib_dir("/path")?.init()?` was called,
   **only that directory is searched** (tested: `Ok(true)` with the right
   directory; with `/nonexistent` it fails with `DPI-1047 ... Cannot locate a
   64-bit Oracle Client library` naming every path tried, and later connects
   fail with the same error). Call it once, before the first connect.
2. Otherwise: the directory of the module that holds ODPI-C (the app's
   executable, since ODPI-C is linked in), then the OS default (`dlopen("libclntsh.dylib")`,
   which honours `DYLD_LIBRARY_PATH` and `DYLD_FALLBACK_LIBRARY_PATH`), then
   `$ORACLE_HOME/lib` (tested: `ORACLE_HOME=/tmp/oh` with `lib` a symlink to the
   client worked).
3. With none set it fails: `DPI-1047` (tested). `~/Downloads/instantclient_*` and
   `~/lib` were **not** tested; do not rely on them.
So the setting design is: a path in Tabletist's settings, passed to
`oracle_client_lib_dir`; no `DYLD_*` and no rpath is needed. (macOS strips
`DYLD_*` from hardened-runtime apps, which is another reason for the explicit
directory. A locally built, ad-hoc-signed app has no library-validation
restriction, so Oracle's differently signed dylibs load; a notarized build would
need `com.apple.security.cs.disable-library-validation`, out of scope here.)

Behaviour in thick mode (same container): connect 27 to 38 ms once the library
is loaded; the first run in a session took 2.3 s (cold load of the 58 MB
library, probably Gatekeeper's first check), the next processes 330 to 360 ms
including the load. `TIMESTAMP WITH TIME ZONE` keeps its offset
(`2026-12-01 10:11:12.500000000 +05:30`). `break_execution()` from another
thread cancelled the runaway query in 1.51 s with `ORA-01013` and the
connection stayed usable. With the server forced to
`SQLNET.ENCRYPTION_SERVER=REQUIRED` and `SQLNET.CRYPTO_CHECKSUM_SERVER=REQUIRED`
(set in the container, then removed again) thick mode connected and thin mode
failed, so NNE is covered. TNS wallets `cwallet.sso` and Kerberos were not
tried. Native encryption **only** in thick: it is the reason for the mode.

**Cargo design that keeps the default build pure Rust:** in
`crates/tabletist-db/Cargo.toml`

```toml
[features]
oracle-thick = ["dep:oracle"]
[dependencies]
oracle = { version = "=0.6.3", optional = true, default-features = false }
```

and `#[cfg(feature = "oracle-thick")]` around a second implementation of the
Oracle adapter (`oracle/thick.rs`) behind the same trait as the thin one
(`oracle/thin.rs`); the choice at runtime is a connection or app setting
("Client library folder": empty means thin). The default `cargo build` pulls
neither `oracle` nor `odpic-sys` nor a C compiler. Without the feature, a
connection that asks for thick mode returns a clear error. Because
`oracle::Connection` and `oracledb::Connection` have different value types,
the common part is the row-to-`Value` conversion each module owns, not a shared
trait over rows. `oracle` 0.6.3 is two years old (last release 2025-01-02)
and uses ODPI-C of that time; it worked against Instant Client 23.26 here.

### Gotchas (all of them)

1. **`oracledb` beta.6 pulls aws-lc and webpki roots, has no cancel, and panics
   (`todo!()`) when the server requires NNE.** All three fixed by the patch;
   without the NNE fix one wrong server crashes the backend thread (a
   `spawn_blocking` panic becomes a `JoinError`, still do not rely on it).
2. **CLOB/BLOB are inlined by default** (types `LONG`/`LONG_RAW`): use
   `fetch_lobs()` for every user query or a 1 GB LOB is read into memory.
3. **TIMESTAMP WITH TIME ZONE loses its zone in thin mode** (UTC only).
4. **`Connection` calls lock one mutex**: only one thing runs per connection;
   anything else (a cancel, a second query) must use another connection or the
   `CancelHandle`.
5. **A stale `ORA-01013`** can hit the next call on the session when a server
   side `CANCEL SQL` lands late. The `CancelHandle` patch clears its flag per
   request so it does not have this problem, but the server-side route does.
6. **A cancelled statement reports `CallTimeoutExceeded`**, the same error as a
   real `call_timeout`: remember which of the two was asked for.
7. **Errors for refused connections have no ORA code** (`StreamOperation` with
   an `io::Error` source; `InvalidServiceName` for ORA-12514); wrong password
   is `ORA-01017` ("invalid credential or not authorized; logon denied", the
   same text for a locked or unknown user).
8. **`SID=` connects to the CDB root** on a container database: users of the
   PDB are not there. The form must default to a service name.
9. **`dbms_session.sleep` and `dbms_lock.sleep` are not granted to the app
   user**: a "slow query" test must be a computation (a cartesian join of two
   `connect by` row sources). `connect by level < 1e12` alone is stopped by
   `ORA-30009` ("Not enough memory for CONNECT BY operation") after 0.1 s on
   Free, so it is not a runaway query (the plan's example needs replacing).
10. **`for update nowait` on 23ai** returns `ORA-00054` with a long second
    `ORA-40097` line in the same message.
11. **A `connect_string` that is not an
    Easy Connect string is treated as a TNS alias and needs `set_config_dir`.
12. **sqlparser** refuses `KEEP (DENSE_RANK ..)`, `ORDER SIBLINGS BY`, flashback
    `AS OF`, `MODEL`, `PIVOT XML`, `WITH FUNCTION` and PL/SQL blocks.
13. The container image was started with `-p 127.0.0.1:51522:1521`; plain
    `-p 51522:1521` produced an "invalid IP 51522" port binding in this shell
    and a database that stopped on `ORA-29701` (CSS) the first time, so the
    first container was recreated. Not an Oracle problem, a harness one.
14. Windows and Linux were not built; the spike makes no claim about them
    beyond the dependency reading in 0.1 and 0.3.

### Snippets that worked

Connect (Easy Connect; for a descriptor pass it to `set_connect_string` as is):

```rust
let cfg = oracledb::Config::default()
    .set_credentials("tabletist", "tabletist")
    .set_connect_string("127.0.0.1:51522/FREEPDB1")?;
let conn = oracledb::connect(cfg)?;
let cancel = conn.cancel_handle()?; // only in the patched crate
println!("{:?} sid={:?} serial={:?}", conn.version()?, conn.session_id()?, conn.serial_num()?);
```

Stream rows and read a type (see `spike/stream.rs`, `spike/types.rs`):

```rust
let mut st = conn.statement(sql)?.fetch_array_size(1000).prefetch_rows(1000).fetch_lobs().build()?;
let mut cur = st.query(&[])?;
let names: Vec<_> = cur.columns().iter().map(|m| (m.name().to_string(), m.data_type())).collect();
for row in cur {
    let row = row?;
    let n: Option<oracledb::OracleNumber> = row.get(0)?;
    let ts: Option<oracledb::OracleTimestamp> = row.get(1)?;
}
```

Cancel (patched crate; `spike/cancel2.rs`):

```rust
let h = conn.cancel_handle()?;
std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(1500)); h.cancel(); });
match conn.query(sql, &[]).and_then(|mut c| c.next().transpose()) {
    Err(e) if matches!(e.kind(), oracledb::ErrorKind::CallTimeoutExceeded) => { /* cancelled, conn still usable */ }
    other => { /* ... */ }
}
```

Errors:

```rust
match e.kind() {
    oracledb::ErrorKind::DbError(d) => (d.code(), d.message(), d.offset()),
    oracledb::ErrorKind::NativeNetworkEncryptionRequired => /* patched crate */,
    _ => /* e.source() has the io::Error */,
}
```

Thick (`spike/thick_oracle_crate.rs`):

```rust
oracle::InitParams::new().oracle_client_lib_dir("/Users/giovanni/oracle-instantclient/instantclient_23_26")?.init()?;
let conn = std::sync::Arc::new(oracle::Connection::connect("tabletist", "tabletist", "127.0.0.1:51522/FREEPDB1")?);
let c2 = conn.clone();
std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(1500)); c2.break_execution() });
```

### Effect on the plan

- Phase 0 outcome: **go**, with a vendored or forked `oracledb` (not the crate
  as published). Items still open from the table: 0.2 (TCPS with a private CA
  and an `ewallet.pem` wallet), 0.3 (other targets, not needed for local use),
  0.4 TNS alias, wallet and SSH tunnel.
- Section 3's "no cancel API" risk (risk 3) is closed by the `CancelHandle`
  patch; "TLS stack clash" (risk 2) is closed by the ring patch; add a risk for
  maintaining the patch across beta bumps.
- Run 1 gets: the patch (commit 1, vendored crate or fork), the thin adapter
  with `fetch_lobs()` and the type table above, the `CancelHandle` wired as
  `cancel_handle` in `crates/tabletist-db`, and the optional `oracle-thick`
  feature after the thin path works.
