# Oracle support: to do and open decisions

Working list for the Oracle branch (`oracle-support`). Dated 2026-12-01. The
plan is in `documents/plan/oracle-support.md`; this file holds what is still open
or waiting on a decision. Delete an item when it is done.

## Decisions waiting on the owner

- [ ] **Sequences in the sidebar.** The catalog (`crates/tabletist-db/src/oracle/catalog.rs`)
  does not list Oracle sequences, because `ObjectKind` has only `Table`,
  `View` and `MaterializedView`. Options:
  - Add `ObjectKind::Sequence`. It touches about eight exhaustive matches
    across `tabletist-core`, `tabletist-mcp` and `src/ui`, and every other
    engine needs an arm (PostgreSQL also has sequences).
  - Leave sequences out of v1 and list them later (v3 in the plan).

## Open from the agents' reports

- [ ] **Synonyms** are listed as the kind of their target (table, view or
  materialized view), because the model has no synonym kind. Synonyms to
  sequences, packages, other synonyms and database links are not listed.
- [ ] **View text** has no place in `Structure`. The DDL view commit must show it.
- [ ] **Agent gate wiring** (from the agents branch `oracle-agent`):
  - call `agent::kept` inside the Oracle run path, so a direct caller cannot skip it;
  - bind `agent::oracle_binds` through the driver as NUMBER and VARCHAR2;
  - add live agent tests in `tests/agent.rs`, gated on `TABLETIST_TEST_ORACLE_URL`;
  - fix `src/ui/connect_dialog/agents.rs::guards_tables`, which still shows
    the Tables and Masked controls for Oracle (needs new i18n strings).
- [ ] **Oracle arm in `tests/ddl.rs`** and the other generic engine tests, once DDL exists.
- [ ] **Commit history clean-up before the upstream PR:** two driver commits
  (`0d0727ee`, `dd155d73`) fail `tests/engines.rs` until `36d2144f`, and
  `cargo doc` fails until `9f3da30f`. Squash the fixes into the commits they
  belong to, and check the tree is identical.

## Not built yet (plan phase 1)

These are the pieces that make Oracle usable. Until rows exist, you can
connect and browse the catalog but not open a table.

- [ ] **Rows** (`oracle/rows.rs`): fetch, count, open, stream, export, lookup.
  Use `fetch_lobs()` and the type rendering table in the Phase 0 report.
  Needs the `:n` placeholders and `OFFSET .. FETCH` text from `dialect.rs` (done).
- [ ] **Script execution and the read-only fence** (`oracle/script.rs`): refuse
  non-queries before the server sees them, using `StatementClass` from the
  dialect work; `SET TRANSACTION READ ONLY`; wire cancel into the editor.
- [ ] **DDL view** (`oracle/ddl.rs`): `DBMS_METADATA.GET_DDL` with a catalog
  fallback (ORA-31603). Covers view text, which `Structure` has no field for.
- [ ] **Thick mode**: optional `oracle-thick` cargo feature on the `oracle`
  crate, with the "Client library folder" setting. Instant Client is in
  `/Users/giovanni/oracle-instantclient/instantclient_23_26`.

## Provisional bits left by the dialect work

- [ ] `TO_CHAR` fails on a BLOB or a CLOB over 4000 bytes, so the contains
  filter and lookup do not work on those.
- [ ] `select_row` has no `FOR UPDATE` on Oracle (it cannot combine with
  `FETCH FIRST`); run 2 needs a separate locking statement.
- [ ] `INSERT` with no values still writes `DEFAULT VALUES`, which Oracle rejects (run 2).
- [ ] `can_quote()` exists but nothing calls it; `quote_ident` still doubles a `"`.
- [ ] `class.rs` has no Oracle type mapping (returns `Other`); belongs with rows.
- [ ] `busy()` reads the ORA number from `named.number` or the text; the adapter must set one.
- [ ] Region time zones (`Europe/Paris`) are not written as literals.
- [ ] Formatter: no layout for `CONNECT BY`; scripts with PL/SQL are not formatted per statement.

## Connect dialog leftovers

- [ ] Nobody has looked at the GUI: layout, spacing, the four-segment "Connect with"
  group, narrow windows, the single-line Descriptor field. Run the app and check.
- [ ] No keyboard `FormPick` for Oracle's folders, only the Choose buttons.
- [ ] An alias with no folder and no `TNS_ADMIN` is not caught by the form;
  the driver's error shows on Test.
- [ ] The Ask-mode wallet password prompt and the agents' read of it are untested.

## Not verified yet

- [ ] TCPS and the OS-roots path (the compose Oracle has no TLS listener).
- [ ] Wallet loading and a wallet password.
- [ ] A TNS alias against a real `tnsnames.ora`.
- [ ] The SSH tunnel to Oracle (the compose `ssh` service is not on the Oracle
  container's network).
- [ ] Native network encryption message against a server that requires it.
- [ ] The 10 s reconnect floor of the cancel path (no test).
- [ ] Oracle 19c (only 23ai Free is available locally).
- [ ] Linux and Windows builds (only macOS arm64 was built).
- [ ] The `CHECK ... IN (...)` value-list path against a live table.
- [ ] The Oracle CI job on GitHub (`oracle` in `.github/workflows/ci.yml`):
  it has not run yet. Enable Actions on the fork, push `oracle-support`, and
  re-run the job if the image pull is rate limited.

## For the upstream pull request

- [ ] Rebase `oracle-support` onto the latest `upstream/main`; never push `main`.
- [ ] Move useful material from `documents/plan/` into `docs/superpowers/` and
  drop the rest (the research files, the spike code and its patch).
- [ ] Describe the vendored `oracledb` (`vendor/oracledb/VENDORED.md`) in the
  pull request text: why it is patched, and that the three changes should go
  upstream to `oracle/rust-oracledb`.
- [ ] State that the upstream workflows (`release.yml`, `packaging.yml`) were
  not changed, and list what an Oracle job there would need.
