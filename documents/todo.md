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

- [ ] Rows: fetch, count, open, stream, export, lookup (`oracle/rows.rs`), with
  `fetch_lobs()` and the type rendering table from the Phase 0 report.
- [ ] Script execution and the read-only fence: refuse non-queries before the
  server sees them (`oracle/script.rs`); cancel wiring in the editor.
- [ ] DDL view with `DBMS_METADATA` and a catalog fallback (`oracle/ddl.rs`).
- [ ] Thick mode: optional `oracle-thick` cargo feature on the `oracle` crate,
  with the "Client library folder" setting. Instant Client is in
  `/Users/giovanni/oracle-instantclient/instantclient_23_26`.
- [ ] Settings page entry for the thick-mode client library folder.
- [ ] Merge the dialect, agents, catalog and connect dialog branches, and run
  the four `AGENTS.md` checks on the result.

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
