# Oracle connections, run 2: editing and DDL. Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Lift the read-only fence of run 1: an Oracle connection edits rows in the grid, inserts and deletes, shows the review SQL, checks for conflicts, runs Write-mode scripts, and offers the DDL actions the other engines have.

**Architecture:** `tabletist-db` gains `oracle/write.rs` and the write half of `dialect.rs` (`update_row`, `insert_row`, `delete_row`, `delete_run`, `select_row` with `FOR UPDATE NOWAIT`, `busy`, `value_literal`, `pending_literal`). `tabletist-core`'s `edit.rs` and `review.rs` learn Oracle's empty-string-is-NULL and a `ROWID` row key. `src/ui/ddl.rs` writes Oracle's syntax. The "read-only fixed on" of run 1 is lifted.

**Spec:** `docs/superpowers/specs/2026-12-01-oracle-connection-design.md` (what v1 does not do). **Research:** `docs/plan/oracle-support.md` section 5 (Phase 2), `docs/plan/oracle-sql-semantics.md`. **Needs:** run 1 merged (`docs/superpowers/plans/2026-12-01-oracle-1-read-only.md`). **Base:** the head of `oracle-support` after run 1.

**Status:** not started. This plan is cut from the plan's Phase 2 and the run 1 spec; it is to be refined (as the Files runs' plans were, "planned from what the one before merged") once run 1 is in, because it depends on what run 1's adapter looks like. Every file path below is as the codebase is on 2026-12-01.

---

## Decided

| Question | Decision |
| --- | --- |
| Local use only, no CI, release or packaging | As run 1 |
| Safety | Run 2 lifts the forced read-only. Open read-only stays the default for production, as for the others. A save to production asks first, with its statements on screen |
| 19c minimum | As run 1; tests on 23ai only; 19c not tested |

## Where Oracle differs, and what each means for editing

| Oracle | Consequence |
| --- | --- |
| `''` is NULL in `VARCHAR2` and `CHAR` | An edit that sets a cell to empty text stores NULL, and the grid shows NULL. The review says so, and the conflict check compares with `IS NULL`, never `= ''` |
| DDL commits implicitly | A Write-mode script holding DDL has already committed what ran before it; the editor warns before it runs (MySQL's wording in `crates/tabletist-db/src/mysql/script.rs` is the model: read it and reuse it) |
| `ROWID` | The key of a table without a primary key: `SELECT ROWID, t.* ...`. It changes when a row moves (partition key update, shrink, export/import), which the review notes; a conflict check catches a moved row as "not found" |
| LOBs cannot be compared with `=` | A CLOB or BLOB column is left out of the conflict check (`DBMS_LOB.COMPARE` is not used); a `LONG` is never edited |
| `FOR UPDATE NOWAIT` | The conflict check locks the row: ORA-00054 means busy, as does ORA-30006 (`WAIT n` timeout); on 23ai ORA-00054 carries a second ORA-40097 line in its message |
| `TIMESTAMP WITH TIME ZONE` is UTC in thin mode | A TSTZ column is not editable in thin mode (the offset would be lost on write back); thick mode keeps it. The grid says why |
| No `LIMIT`, binds `:n` | As run 1, in the write SQL |

## Checks

As run 1, with the Oracle suite:

```bash
docker compose up -d --wait oracle
TABLETIST_TEST_ORACLE_URL=oracle://tabletist:tabletist@localhost:51521/FREEPDB1 \
  cargo test --locked -p tabletist-db --lib --test oracle --test agent --test ddl --test export --test lookup --test insert_audit --test delete_rows
```

A write test uses its own table (made and dropped by the test) and never the Bookshop's, so tests do not depend on order; the compose `writer` user (no `CREATE`) is for the "not allowed to create" case.

## File structure

- `crates/tabletist-db/src/oracle/write.rs` (new): the write adapter, one transaction per save, commit when every statement succeeded, rollback after the first error.
- `crates/tabletist-db/src/dialect.rs`: the write SQL, `busy`, the literals.
- `crates/tabletist-db/src/oracle/script.rs`: Write mode (run 1's read-only gate stays for Read-only mode).
- `crates/tabletist-db/src/{ddl,write,class}.rs`, `agent.rs` (agents stay Read, unchanged: say so in a test).
- `crates/tabletist-core/src/{edit,review,dates,model,backend}.rs`: empty is NULL, the `ROWID` key, the date kinds, the form's box.
- `src/ui/{ddl,structure,cell_editor,date_line,calendar}.rs`, `src/ui/connect_dialog/*`: the DDL actions, the comment edit, the open-read-only box.
- `crates/tabletist-db/tests/{oracle,insert_audit,delete_rows}.rs`, `src/ui/{ddl_tests,ddl_act_tests,comment_tests,oracle_tests}.rs`.
- `docs/_guide/editing-data.md`, `docs/_reference/connections.md`, `docs/_guide/speed-and-security.md`.

---

### Task 1: `ROWID` as a row key

**Files:**
- Modify: `crates/tabletist-db/src/dialect.rs`, `crates/tabletist-db/src/oracle/catalog.rs`, `crates/tabletist-core/src/edit.rs`, `crates/tabletist-core/src/model.rs`, `crates/tabletist-db/tests/oracle.rs`

- [ ] Tests first: a table with no primary key reads a hidden `ROWID` with each page and its edits address `WHERE ROWID = :n`; a table with a key uses the key; a view has neither and is not editable (the grid says why); a unique key that is not the primary one is not used.
- [ ] Select `ROWID` beside the columns for a keyless table (the column is not shown), carry it as the row's key, and write it with `CHARTOROWID` or as a bind of the driver's `Rowid` type (decide against the driver: the spec's types table says it reads as a string).
- [ ] Checks. Commit: "Use ROWID as the key of an Oracle table without a primary key".

### Task 2: Update, insert and delete SQL

**Files:**
- Modify: `crates/tabletist-db/src/dialect.rs`, `crates/tabletist-db/src/oracle/write.rs` (new), `crates/tabletist-db/src/write.rs`, `crates/tabletist-db/src/lib.rs`, `crates/tabletist-db/tests/{oracle,insert_audit,delete_rows}.rs`

- [ ] Unit tests in `dialect.rs` with the exact SQL text: `update_row` (`UPDATE "T" SET "C" = :1 WHERE "ID" = :2`), `insert_row` (a `RETURNING` of the new key into a bind where the table has an identity or sequence default, else a plain insert), `delete_row`, `delete_run` (a range or a list, in chunks of at most 1,000 values in an `IN`, Oracle's limit on `IN` lists), `value_literal` and `pending_literal` for each type of the run 1 table (numbers as given, `DATE '2026-12-01'` and `TIMESTAMP '...'`, `TO_TIMESTAMP_TZ` for a TSTZ in thick mode, `HEXTORAW('..')` for RAW, `'' ` as `NULL`).
- [ ] `oracle/write.rs`: one transaction per save; commit when every statement succeeded, rollback after the first error; a write on a read-only connection is `Error::ReadOnly` (the session itself is not read-only: the app's gate is, as in run 1). `Connection::connect_with` stops forcing read-only for Oracle.
- [ ] Server tests: update, insert (with an identity column), delete by key, by `ROWID`, a run of deletes; the save is atomic (a failing second statement leaves the first rolled back); `tests/insert_audit.rs` and `tests/delete_rows.rs` get Oracle arms.
- [ ] Checks. Commits: "Write Oracle's update, insert and delete SQL"; "Save Oracle edits in one transaction".

### Task 3: The conflict check and busy errors

**Files:**
- Modify: `crates/tabletist-db/src/dialect.rs`, `crates/tabletist-db/src/oracle/write.rs`, `crates/tabletist-core/src/edit.rs`, `crates/tabletist-db/tests/oracle.rs`

- [ ] `select_row` with `lock = true`: `FETCH FIRST 2 ROWS ONLY` may not combine with `FOR UPDATE` on Oracle (unverified: test it on 23ai first); if it does not, write `SELECT ... FROM t WHERE key = :1 FOR UPDATE NOWAIT`, checking the count in the app. Test the exact SQL on 23ai.
- [ ] `Dialect::busy` is true for ORA-00054 and ORA-30006 (also read ORA-00054's second ORA-40097 line on 23ai: match the code, not the text). LOB columns are left out of the comparison; a `LONG` never compared.
- [ ] Tests: two sessions, the first edits a row and does not commit, the second's save reports "busy" (and does not hang: `NOWAIT`); a row changed by another session after it was read is reported as a conflict with the review's three choices, as for the other engines; a row deleted by another session is "not found".
- [ ] Checks. Commit: "Check Oracle rows for conflicts with FOR UPDATE NOWAIT".

### Task 4: Empty text is NULL

**Files:**
- Modify: `crates/tabletist-core/src/edit.rs`, `crates/tabletist-core/src/review.rs`, `src/ui/cell_editor.rs`, `crates/tabletist-db/tests/oracle.rs`

- [ ] Tests first: saving `''` in a `VARCHAR2` or `CHAR` column reads back NULL; the review SQL shows `NULL`, not `''`, with a line "Oracle stores empty text as NULL"; a column that is `NOT NULL` refuses `''` with that reason before the server sees it (ORA-01400 otherwise); the grid shows the cell as NULL after the save; the conflict check compares with `IS NULL`.
- [ ] `edit.rs` and `review.rs` take Oracle's rule where they take the other dialects'.
- [ ] Checks. Commit: "Treat empty text as NULL when editing Oracle rows".

### Task 5: Write-mode scripts and the implicit-commit warning

**Files:**
- Modify: `crates/tabletist-db/src/oracle/script.rs`, `crates/tabletist-db/src/script.rs`, `crates/tabletist-db/src/sql.rs`, `src/ui/sql_results.rs`, `crates/tabletist-db/tests/oracle.rs`

- [ ] `ScriptMode::Write` for Oracle: committed when every statement succeeded, rolled back after the first error; PL/SQL blocks and `CREATE ... PACKAGE` run (the run 1 splitter already reads them), `/` ends a block; SQL*Plus commands stay refused; Read-only mode still refuses everything but a query.
- [ ] A write script holding DDL warns before it runs: "DDL on Oracle commits what ran before it. ..." with MySQL's wording as the model; the script's earlier statements are already committed when the DDL runs, and the result says where it stopped.
- [ ] A run that would change every row (`UPDATE`/`DELETE` with no `WHERE`, `TRUNCATE`) asks first, as on every connection.
- [ ] Tests: a block with a `DELETE` is committed; an error halfway rolls back the DML before it and does not undo a DDL before it; the warning appears for `CREATE TABLE`, `DROP`, `TRUNCATE`, `ALTER`; Read-only mode refuses all of them still.
- [ ] Checks. Commit: "Run Oracle scripts in Write mode and warn about DDL's implicit commit".

### Task 6: DDL actions

**Files:**
- Modify: `src/ui/ddl.rs`, `src/ui/structure.rs`, `crates/tabletist-db/src/ddl.rs`, `crates/tabletist-db/tests/ddl.rs`, `src/ui/{ddl_tests,ddl_act_tests}.rs`

- [ ] The actions the other engines have (read `src/ui/ddl.rs` for the list), with Oracle's syntax: `ALTER TABLE t ADD (...)`, `ALTER TABLE t MODIFY (...)`, `ALTER TABLE t DROP COLUMN c`, `ALTER TABLE t RENAME COLUMN a TO b`, `ALTER TABLE t RENAME TO u`, `CREATE INDEX`, `DROP INDEX`, `ALTER TABLE t ADD CONSTRAINT ...`, `DROP TABLE t` (with `PURGE` only if asked). Each is previewed as the statement and runs through Write mode, so the implicit-commit warning is moot (one statement); no statement is wrapped in a transaction that cannot hold it.
- [ ] Oracle-specific: `MODIFY` cannot change a column's type when it holds data (ORA-01439), the form says so; a `NOT NULL` add on a non-empty table without a default is refused by the server (ORA-01758), the review says why; an identity column is shown, not created, in v2.
- [ ] Tests: `tests/ddl.rs` Oracle arm per action on a scratch table; `ddl_tests.rs` and `ddl_act_tests.rs` Oracle cases (41 and 40 lines name a dialect each today, so each loop over the dialects gets Oracle).
- [ ] Checks. Commit: "Add the DDL actions to Oracle connections".

### Task 7: Comment edits

**Files:**
- Modify: `crates/tabletist-db/src/dialect.rs`, `src/ui/structure.rs`, `src/ui/comment_tests.rs`

- [ ] `COMMENT ON TABLE t IS '...'` and `COMMENT ON COLUMN t.c IS '...'` (quote doubled; an empty comment is `''`, which Oracle stores as removing it); read back from `ALL_TAB_COMMENTS` and `ALL_COL_COMMENTS`.
- [ ] Tests: set, change, clear a table and a column comment, a comment with a quote.
- [ ] Checks. Commit: "Edit Oracle table and column comments".

### Task 8: The form and the website

**Files:**
- Modify: `src/ui/connect_dialog/oracle.rs`, `src/ui/oracle_tests.rs`, `docs/_guide/editing-data.md`, `docs/_reference/connections.md`, `docs/_guide/speed-and-security.md`, `docs/_guide/what-is-tabletist.md`, `README.md`

- [ ] The **Open read-only** box is a switch again (ticked by default for production, as for the others); the note "Oracle connections open read-only in this version." goes. A connection saved by run 1 (read-only forced) keeps `read_only = true`.
- [ ] The pages: Oracle's editing notes (empty text is NULL, `ROWID` keys, a conflict check that locks the row and says busy, DDL commits, the TSTZ limit in thin mode), and the pages' "reads only" wording from run 1 removed or changed. `cd docs && bin/check`.
- [ ] Tests: the box toggles and saves, `connections.toml` round trips `read_only = false`.
- [ ] Checks. Commits: "Let Oracle connections open read-write"; "Document editing on Oracle".

---

### After Task 8

- [ ] Re-run the whole Oracle suite on a clean container; `git log --oneline` reads like the story.
- [ ] Update the spec's "What v1 does not do" and "Measured, and not" for what run 2 learned; say which parts are still unverified (19c, thick mode on TSTZ writes, any non-macOS platform).
