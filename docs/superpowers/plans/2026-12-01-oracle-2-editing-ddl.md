# Oracle connections, run 2: editing and DDL. Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Lift run 1's read-only fence on Oracle: edit cells, insert and delete rows, run Write-mode scripts and the DDL actions the other engines have, with Oracle's own rules (`ROWID` keys, empty text is NULL, `FOR UPDATE NOWAIT`, DDL that commits).

**Architecture:** `Dialect::Oracle` gains its write SQL (`update_row`, `insert_row`, `delete_row`, `delete_run`, `select_row` with a lock, `busy`, `value_literal`, `pending_literal`); `crates/tabletist-db/src/oracle/write.rs` and `oracle/ddl.rs` (new) run it on the adapter; `edit.rs` and `review.rs` in `tabletist-core` learn Oracle's empty string and `ROWID`; `src/ui/ddl.rs` and `structure.rs` write Oracle's syntax.

**Spec:** `docs/superpowers/specs/2026-12-01-oracle-connection-design.md` (run 2 is named there, its detail is here). **Base:** run 1 merged. **Plan:** `documents/plan/oracle-support.md`, Phase 2.

**Status:** not started. Plan to be re-read against what run 1 built before work begins; nothing in this run was measured in Phase 0, so every Oracle fact below marked **[K]** is known behaviour to be pinned by a test first.

---

## What lifts, and what stays

- "Open read-only" is a real switch again for Oracle (it was ticked and fixed). A new Oracle connection stays read-only until the person unticks it; production stays careful as for the others (a save asks first).
- The SQL editor's **Read-only** mode stays as run 1 has it: the app refuses every non-query itself, because `SET TRANSACTION READ ONLY` does not stop DDL and an autonomous-transaction function can write. **Write** mode runs scripts (below).
- Agents stay Off or Read. Writes by agents are not a feature of any engine.
- Not in this run: `DBMS_OUTPUT`, a plan view, program units in the tree, SYSDBA, hidden tables and masked columns for agents, PL/SQL formatter, anything else under "What v1 does not do" in the spec that this plan does not name.
- Thin mode loses the original zone of a `TIMESTAMP WITH TIME ZONE` (spec, Values). An edit of such a cell in thin mode is refused with a sentence ("This column's time zone cannot be kept in thin mode. Set a Client library folder, or edit it in SQL."), because writing back the UTC reading would change the value.

## Oracle facts this run depends on

| Fact | Consequence | Status |
| --- | --- | --- |
| `''` is NULL in `VARCHAR2` and `CHAR` | Saving empty text stores NULL; the review says so; the conflict check compares `IS NULL` | [K] |
| A table without a primary key has `ROWID` | `SELECT ROWID, t.*` and `WHERE ROWID = :n` key such a table; invalid after row movement (a partition key update, `ALTER TABLE ... MOVE`, shrink) | [K], and `ROWID` reads as text **[V]** |
| `SELECT ... FOR UPDATE NOWAIT` raises `ORA-00054`; `WAIT n` times out with `ORA-30006` | `Dialect::busy` says "row is locked" for both; on 23ai the message has a second `ORA-40097` line **[V]** | [K] / [V] |
| DDL commits implicitly before and after | A Write script holding DDL warns that what ran before it is already committed | [K] |
| CLOB, BLOB, LONG, `LONG RAW` cannot be compared with `=` | Out of the conflict check; a LOB cell edits through `DBMS_LOB` or is read-only (decided in Task 4) | [K] |
| `DATE` has a time to the second | The cell editor is a moment's, not a date's | [K] |
| 23ai identity and `DEFAULT ON NULL` | Insert leaves them out | [K] |

## Checks

As run 1, plus the write suite:

```bash
docker compose up -d --wait oracle
TABLETIST_TEST_ORACLE_URL=oracle://tabletist:tabletist@localhost:51521/FREEPDB1 \
  cargo test --locked -p tabletist-db --test oracle --test insert_audit --test delete_rows --test agent --test ddl
```

The `writer` user from `compose/oracle-init/` (CREATE SESSION only) is for the privilege failures. Tests that write use tables the test creates in the `tabletist` schema and drops after.

## File structure

- `crates/tabletist-db/src/dialect.rs`: Oracle's write SQL and `busy`.
- `crates/tabletist-db/src/oracle/{write,ddl}.rs` (new), `oracle.rs`, `oracle/script.rs`: the adapter's writes and Write-mode scripts.
- `crates/tabletist-db/src/{write,catalog}.rs`: the row key.
- `crates/tabletist-core/src/{edit,review,dates,model}.rs`: empty text is NULL, the `ROWID` key, the date kind, Write mode on.
- `src/ui/{ddl,structure,sql_results,workspace}.rs`, `src/ui/connect_dialog/{sheet,terminal}.rs`: the DDL actions, the read-only box, the warnings.
- `crates/tabletist-db/tests/{oracle,insert_audit,delete_rows,ddl}.rs`, `src/ui/{ddl_tests,ddl_act_tests,comment_tests}.rs`: tests.
- `docs/_guide/editing-data.md`, `docs/_reference/connections.md`, `docs/_guide/speed-and-security.md`, `README.md`: the website.

---

### Task 1: `ROWID` as a row key

**Files:** `crates/tabletist-db/src/catalog.rs`, `crates/tabletist-db/src/oracle/catalog.rs`, `crates/tabletist-core/src/model.rs`, `crates/tabletist-core/src/edit.rs`.

- [ ] A table with a primary or unique key keys by it; one without keys by `ROWID`, fetched as `SELECT ROWID AS "TABLETIST$ROWID", t.*` and kept off the shown columns. A view, an index-organised table without `ROWID` support and an external table are read-only with a sentence.
- [ ] Tests (server): a keyless table edits one row by `ROWID`; two identical rows stay apart; a `ROWID` that moved (after `ALTER TABLE ... ENABLE ROW MOVEMENT` and a partition key update) is a conflict, not a wrong-row write.
- [ ] Commit: "Key an Oracle table without a primary key by ROWID".

### Task 2: Update, insert and delete SQL

**Files:** `crates/tabletist-db/src/dialect.rs` (`update_row`, `insert_row`, `delete_row`, `delete_run`, `value_literal`, `pending_literal`).

- [ ] Binds `:1`..; quoting from run 1; literals for the review SQL: strings with `''`, `DATE '2026-12-01'` and `TIMESTAMP '...'`, `HEXTORAW('...')` for RAW, `NULL`; `INSERT` leaves out identity and defaults; `delete_run` for a selection by key or `ROWID` list in batches of at most 1000 (Oracle's limit of 1000 expressions in an `IN` list).
- [ ] Unit tests with the exact SQL text for each; a test per kind of literal.
- [ ] Commit: "Write Oracle's update, insert and delete SQL".

### Task 3: Conflict check and busy errors

**Files:** `crates/tabletist-db/src/dialect.rs` (`select_row` with `lock`, `busy`), `crates/tabletist-db/src/oracle/write.rs`, `crates/tabletist-db/tests/oracle.rs`.

- [ ] `select_row(lock: true)` ends `FOR UPDATE NOWAIT`; `busy` is true for ORA-00054 and ORA-30006; the save is one transaction (`commit` on success, `rollback` on any failure).
- [ ] Tests (two sessions): a row locked by another session says it is busy and writes nothing; a row changed by another session is a conflict; a clean save commits.
- [ ] Commit: "Check for conflicts on Oracle with FOR UPDATE NOWAIT".

### Task 4: Empty string is NULL, LOBs and the date kind

**Files:** `crates/tabletist-core/src/edit.rs`, `review.rs`, `dates.rs`, `src/ui/date_line.rs`, `src/ui/calendar.rs`.

- [ ] Empty text on a `VARCHAR2` or `CHAR` column is written as NULL, and the review says "Saved as NULL: Oracle stores an empty string as NULL." The conflict check compares `IS NULL`, never `= ''`.
- [ ] A `NOT NULL` column refuses an empty cell before the server does.
- [ ] LOB columns, `LONG`, `LONG RAW`, intervals, `XMLTYPE`, `VECTOR`, object types: read-only cells (decision, to be confirmed with the owner before this task: the alternative is `DBMS_LOB`-based CLOB editing).
- [ ] `DATE` edits as a moment without a zone; `TIMESTAMP WITH TIME ZONE` is refused in thin mode (above).
- [ ] Tests: saving `''` reads back NULL and the review says so; a `NOT NULL` refusal; `DATE` keeps its time; the `dates.rs` per-dialect match names Oracle.
- [ ] Commit: "Handle Oracle's empty string, LOBs and DATE in edits".

### Task 5: Write-mode scripts

**Files:** `crates/tabletist-db/src/oracle/script.rs`, `script.rs`, `src/ui/sql_results.rs`.

- [ ] `ScriptMode::Write`: each statement and PL/SQL block runs; committed when all succeed, rolled back after the first error. A script holding DDL warns before it runs: "DDL commits on Oracle. What ran before it is already saved." (check `mysql/script.rs` for MySQL's wording on the same implicit commit and reuse it).
- [ ] A `;` is not sent for SQL, and is for a block ending `END;`. `UPDATE` or `DELETE` with no `WHERE` and `TRUNCATE` ask first, as on the others.
- [ ] Tests: a script with an insert and an error rolls back; a script with `CREATE TABLE` then an error keeps the table and says so; a block runs; the warning text.
- [ ] Commit: "Run Oracle scripts in Write mode, warning about DDL's commit".

### Task 6: DDL actions

**Files:** `src/ui/ddl.rs`, `src/ui/ddl_tests.rs`, `src/ui/ddl_act_tests.rs`, `crates/tabletist-db/src/ddl.rs`, `oracle/ddl.rs`.

- [ ] The actions the other engines have, in Oracle's syntax: `ALTER TABLE ... ADD`, `MODIFY` (type, nullability, default), `DROP COLUMN`, `RENAME COLUMN`, `RENAME TO`, `ADD CONSTRAINT`, `DROP CONSTRAINT`, `CREATE INDEX`, `DROP INDEX`, `DROP TABLE [PURGE]`, `TRUNCATE TABLE`. Names are quoted by run 1's rule. Each shows its statement before running, and says it commits.
- [ ] A type change that Oracle refuses on a non-empty column (ORA-01439) shows the server's words.
- [ ] Tests: `ddl_tests.rs` and `ddl_act_tests.rs` Oracle cases for each action's text; `tests/ddl.rs` runs each against the server and reads the structure back.
- [ ] Commit: "Add Oracle's DDL actions".

### Task 7: Comment edits

**Files:** `src/ui/structure.rs`, `src/ui/comment_tests.rs`, `crates/tabletist-db/src/oracle/ddl.rs`.

- [ ] `COMMENT ON TABLE` and `COMMENT ON COLUMN`; an empty comment is written `''`, which Oracle stores as an empty comment (check: `[U]`, it may also read back NULL).
- [ ] Tests: set, change and clear a table's and a column's comment, read back through `ALL_TAB_COMMENTS` and `ALL_COL_COMMENTS`.
- [ ] Commit: "Edit Oracle comments".

### Task 8: Lift the read-only fence

**Files:** `crates/tabletist-db/src/spec.rs` (or `Connection::connect_with`), `src/ui/connect_dialog/{sheet,terminal}.rs`, `tests/{insert_audit,delete_rows}.rs`.

- [ ] Oracle connections open with the access the connection asks, not always read-only; the box in the dialog works; production's rules apply; the "Oracle connections open read-only in this version." note goes (a new note says what editing does, in the Files form's manner: "Oracle stores an empty string as NULL. DDL commits at once.").
- [ ] Tests: `tests/insert_audit.rs` and `tests/delete_rows.rs` get an Oracle arm; a read-only connection still refuses a write at the adapter; the form saves `read_only = false` and reloads.
- [ ] Run `assets/i18n/update.sh`.
- [ ] Commit: "Let Oracle connections be edited".

### Task 9: Website

- [ ] `docs/_guide/editing-data.md` (Oracle notes: empty string, `ROWID`, DDL commits, thin's time zones), `docs/_reference/connections.md` ("Oracle" section: Open read-only now switchable), `docs/_guide/speed-and-security.md`, `README.md`; take out the "reads only" wording of run 1's pages. `cd docs && bin/check`.
- [ ] Commit: "Document editing on Oracle".
