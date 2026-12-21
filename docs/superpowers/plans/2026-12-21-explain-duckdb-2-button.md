# Explain button on Files connections (#477, 2 of 2) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use rubypowers:subagent-driven-development (recommended) or rubypowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Give Files connections the Explain button, sending DuckDB's JSON EXPLAIN, and show the Files card (not the question) when Explain analyze meets a write. This closes #477.

**Architecture:** PR 1 (#482) taught the plan tree DuckDB's JSON, and `Engine::of` already maps Files to `Engine::DuckDb`. The button appears where `Explain::prefix` gives words, so giving DuckDB a prefix turns it on. A refused Explain analyze on Files skips #474's question (`explain_refused`) and ends as a run, whose refused write `blocked()` now shows as the Files card. Files' SQL guard stops refusing `UPDATE … SET` inside an EXPLAIN (Igor's answer of 2026-12-21: SET and RESET are refused only as the explained statement's first word).

**Tech Stack:** Rust, egui, DuckDB 2.0 through `tabletist-db`.

**Design:** canvas page "SQL editor", group g477, note n477 (approved 2026-12-19). Row 7: "A write: Files scripts only read, so DuckDB refuses it and nothing runs. Messages shows DuckDB's words and the Files card (\"Files are edited in their tables\", no button that writes), as after Run. No ask." The estimate boards' note names the button: macOS "Explain analyze runs it, measures each operation and rolls it back.", terminal "explain analyze measures". No departures.

---

### Task 1: Files' guard lets an EXPLAIN of an UPDATE through

**Files:** Modify `crates/tabletist-db/src/sql.rs` (`refusal`, its DuckDB test).

- [ ] **Step 1: Failing test.** In `duckdb_refuses_what_outlives_the_rollback_or_reaches_past_the_files`, add to the refused list `("EXPLAIN SET threads = 1", "EXPLAIN SET")`, `("EXPLAIN (ANALYZE, FORMAT JSON) RESET threads", "EXPLAIN RESET")`, `("EXPLAIN ANALYZE SET VARIABLE x = 1", "EXPLAIN SET")`, and to the allowed list `"EXPLAIN (ANALYZE, FORMAT JSON) UPDATE orders SET status = 'x'"`, `"EXPLAIN (FORMAT JSON) UPDATE bookshop_dev.orders SET status = 'x' WHERE id = 1"`, `"EXPLAIN ALTER TABLE t ALTER c SET DEFAULT 1"`. Keep `EXPLAIN COPY` anywhere: add `("EXPLAIN (FORMAT JSON) INSERT INTO t SELECT * FROM (COPY x TO 'y')", "EXPLAIN COPY")` only if it parses as words; else leave the existing COPY rows.
- [ ] **Step 2:** `cargo test -p tabletist-db --lib duckdb_refuses` fails on the allowed UPDATE.
- [ ] **Step 3: Implement.** A helper `explained_first_word(statement, tokens) -> Option<String>`: the code tokens (no whitespace or comment), past `EXPLAIN`, past `ANALYZE`/`ANALYSE`, past one bracketed option list, then that token's word. In the DuckDB arm:

```rust
if word(0) == "EXPLAIN" {
    // SET and RESET are statements only where one starts: an UPDATE's
    // SET is its own word. Where the explained statement cannot be
    // found, every word counts, as before.
    let first = explained_first_word(statement, &tokens);
    let starts_only = |word: &&String| match first {
        Some(_) => !matches!(word.as_str(), "SET" | "RESET"),
        None => true,
    };
    if let Some(named) = first.as_deref().and_then(refused) {
        return Some(format!("EXPLAIN {named}"));
    }
    if let Some(named) = words.iter().skip(1).filter(starts_only).find_map(|word| refused(word)) {
        return Some(format!("EXPLAIN {named}"));
    }
}
```

- [ ] **Step 4:** the test passes; `cargo test -p tabletist-db --lib sql::` all pass.
- [ ] **Step 5:** commit.

### Task 2: DuckDB's Explain words

**Files:** Modify `crates/tabletist-db/src/plan/explain.rs`, `crates/tabletist-core/src/model.rs` (`explains` doc).

- [ ] **Step 1: Failing test** in `explain.rs`: `duckdb_is_asked_for_its_json`: on `Engine::DuckDb`, `Analyze` gives `"EXPLAIN (ANALYZE, FORMAT JSON) SELECT 1"`, `Estimate` gives `"EXPLAIN (FORMAT JSON) SELECT 1"`, and `in_statement(Analyze, DuckDb, 32)` is `Some(1)` (31 characters of prefix).
- [ ] **Step 2: Implement:** `(Engine::DuckDb, Self::Analyze) => Some("EXPLAIN (ANALYZE, FORMAT JSON) ")`, `(Engine::DuckDb, Self::Estimate) => Some("EXPLAIN (FORMAT JSON) ")`. Its doc: DuckDB's text is boxes, so JSON (the canvas' Raw is JSON). `rolls_back` stays false for DuckDB: Files never asks.
- [ ] **Step 3:** tests pass; commit.

### Task 3: A refused Explain analyze on Files shows the Files card

**Files:** Modify `src/app.rs` (`explain_refused`), `src/ui/sql_results.rs` (`blocked`); tests in `src/ui/explain_ask_tests.rs`.

- [ ] **Step 1: Failing tests** (`explain_ask_tests.rs`), both looks, a fake session with `driver = Driver::Files` and an `UPDATE orders SET status = 'x'` editor:
  - the Explain key sends `EXPLAIN (ANALYZE, FORMAT JSON) UPDATE orders SET status = 'x'`, read-only;
  - answered with DuckDB's refusal (`Error::Query { code: None, message: "TransactionContext Error: Cannot write to database \"memory\" - transaction is launched in read-only mode" }`), no dialog opens, and Messages shows "Files are edited in their tables" (lower case in the terminal), "A Files connection's scripts only read, so DuckDB refused the UPDATE. Nothing changed." and no button.
- [ ] **Step 2: Implement.** `explain_refused` returns false when `workspace.sql_writes() == Err(NoWrites::Files)`, before taking anything. `blocked()` keeps an Explain run only on Files:

```rust
let run = sql.last_run()?;
// After the Explain button only on Files, whose card offers nothing
// to send: elsewhere the card would send it again to write.
if run.explain.is_some() && workspace.sql_writes() != Err(NoWrites::Files) {
    return None;
}
```

  and names the editor's statement, not what was sent: `statement: run.explain.as_ref().map(|explained| &explained.statement).or_else(|| run.statements.get(index))`.
- [ ] **Step 3:** tests pass, and the PostgreSQL/MySQL question tests still pass; commit.

### Task 4: The estimate's note names the button; guide; translations

**Files:** `src/ui/plan_view.rs` (DuckDB's note before a run), `src/ui/plan_view_tests.rs`, `docs/src/content/docs/sql-editor.md`, `assets/i18n/*`.

- [ ] **Step 1:** the DuckDB estimate test expects the board's words: macOS "Explain analyze runs it, measures each operation and rolls it back.", terminal "explain analyze measures" (PostgreSQL's msgid "EXPLAIN ANALYZE measures", said in lower case).
- [ ] **Step 2:** change the two msgids; `bash assets/i18n/update.sh`; translate the new macOS one in ru and pt-BR in the words of PostgreSQL's beside it; `--check` passes.
- [ ] **Step 3:** guide: the Files paragraph says the Explain button sends `EXPLAIN (FORMAT JSON)` or `EXPLAIN (ANALYZE, FORMAT JSON)`, and that a write shows the Files card, nothing run.
- [ ] **Step 4:** clippy, fmt, `cargo test -p tabletist-db --lib`, `--test files`, `-p tabletist --lib`; commit.

### Task 5: PR

Push a new branch and open "Give Files connections the Explain button (#477, 2 of 2)", closing #477, with this hand-test list over a Files connection on the Bookshop exports (both looks):

- Explain (estimate) on `SELECT count(*) FROM orders o JOIN returns r ON r.order_id = o.id`: the tree, Rows (est.) only, the note naming Explain analyze.
- Explain analyze on it: Time (self), Rows, Estimate; the summary's Total time, Rows returned, Data read; Raw shows the JSON.
- Explain analyze on `CREATE TABLE t AS SELECT 1`: no question; the Files card and DuckDB's words; nothing created.
- Explain on `UPDATE orders SET status = 'x'`: DuckDB's own error (a file's view is no base table), no guard refusal.
- With a saved connection attached: Explain on `UPDATE <name>.orders SET … WHERE id = 1` gives an estimate tree; Explain analyze shows the Files card.
- An error inside the statement (`SELECT nope FROM orders`) is marked at its place in the editor.
- The Explain menu lists both modes; the mode picked last sticks.
