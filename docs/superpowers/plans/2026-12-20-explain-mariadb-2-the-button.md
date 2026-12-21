# MariaDB's Explain Button Implementation Plan (#476, step 2)

> **For agentic workers:** REQUIRED SUB-SKILL: Use rubypowers:subagent-driven-development (recommended) or rubypowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Give MariaDB connections the Explain button and its menu. Explain sends `EXPLAIN FORMAT=JSON`, Explain analyze sends `ANALYZE FORMAT=JSON`, and both show in step 1's plan tree. A write that Explain analyze meets gets MariaDB's own question, which, as MySQL's, has no Run and roll back.

**Architecture:** Step 1 (#492) added `Engine::MariaDb`, which a MySQL session gets once its server's version starts with "MariaDB", and the reader for MariaDB's JSON. This step gives `Engine::MariaDb` its words in `Explain::prefix`, which turns the button on (`Workspace::explains`). `read_result` also reads MariaDB's one cell under `EXPLAIN`, the column a typed or sent `EXPLAIN FORMAT=JSON` comes back in, with the same reader. The question before a write takes MariaDB's own words. `is_explain` takes the engine, so that a typed MariaDB `ANALYZE SELECT …` is said to be an EXPLAIN already and not wrapped again.

**Tech Stack:** Rust; egui (both looks); gettext `.po` files; Starlight docs; mysql_async server tests against MariaDB on 53307.

**Design:** the canvas (https://claude.ai/artifact/4FtP3GnsXevWfpBsotjVb6), page "SQL editor":
- group "MariaDB plan (#476)": items 8 and 9 of step 1's decisions (the statements; the button once the version says MariaDB);
- `MacExplainWriteMariaDb` and `OmarchyExplainWriteMariaDb` with note n476c: MariaDB's write question, drawn 2026-12-20 from MySQL's boards. Igor chose on 2026-12-20 that it works as MySQL's (no Run and roll back), in place of step 1's note of a Run and roll back with a warning.

Never commit design material or screenshots, and keep them out of tests.

**Decided on 2026-12-20 (Igor):**
1. MariaDB's write question is MySQL's: Explain without running (the default) and Cancel. Its words name MariaDB, and its list says MyISAM, Aria and other tables without transactions, and AUTO_INCREMENT values.
2. On MariaDB, a typed `ANALYZE …` (not `ANALYZE TABLE`) at the caret is an EXPLAIN already: the status line says "This statement is already an EXPLAIN: run it with Run", and nothing is sent.

## Departures from the boards

None planned.

## File structure

| File | What changes |
| --- | --- |
| `crates/tabletist-db/src/plan/explain.rs` | MariaDB's words; `is_explain` takes the engine |
| `crates/tabletist-db/src/plan.rs` | `read_mysql` reads MariaDB's `EXPLAIN` cell too |
| `crates/tabletist-core/src/model.rs` | `explains`' doc; its test expects MariaDB's button |
| `src/app.rs` | `is_explain`'s engine; the MariaDB button and question tests |
| `src/ui/explain_ask.rs`, `src/ui/explain_ask_tests.rs` | MariaDB's words and list, both looks |
| `crates/tabletist-db/tests/mysql.rs` | the button's words on MariaDB; `EXPLAIN FORMAT=JSON` read |
| `assets/i18n/*` | five new messages |
| `docs/src/content/docs/sql-editor.md` | the button on MariaDB |

---

### Task 1: MariaDB's words, and its `EXPLAIN` cell read (tabletist-db)

**Files:** `crates/tabletist-db/src/plan/explain.rs`, `crates/tabletist-db/src/plan.rs`

- [ ] **Step 1: Write the failing tests** in `plan/explain.rs`'s tests:

```rust
#[test]
fn mariadb_is_asked_for_its_json_and_its_analyze() {
    let all = statements(Dialect::MySql, "SELECT 1;\nSELECT title FROM books;");
    let statement = statement_at(&all, 12).cloned().unwrap();
    let estimate = explained(Engine::MariaDb, &statement, Explain::Estimate).unwrap();
    assert_eq!(estimate.text, "EXPLAIN FORMAT=JSON SELECT title FROM books");
    let analyze = explained(Engine::MariaDb, &statement, Explain::Analyze).unwrap();
    assert_eq!(analyze.text, "ANALYZE FORMAT=JSON SELECT title FROM books");
    assert_eq!(
        Explain::Analyze.in_statement(Engine::MariaDb, "ANALYZE FORMAT=JSON ".len() + 1),
        Some(1)
    );
}

#[test]
fn mariadb_s_analyze_is_an_explain_and_its_analyze_table_is_not() {
    for text in ["ANALYZE SELECT 1", "analyze format=json select 1", "ANALYZE UPDATE t SET a = 1"] {
        assert!(is_explain(Engine::MariaDb, Dialect::MySql, text), "{text}");
    }
    for text in ["ANALYZE TABLE books", "ANALYZE LOCAL TABLE books", "ANALYZE NO_WRITE_TO_BINLOG TABLE books", "ANALYZE"] {
        assert!(!is_explain(Engine::MariaDb, Dialect::MySql, text), "{text}");
    }
    // MySQL's and PostgreSQL's ANALYZE gathers statistics.
    assert!(!is_explain(Engine::MySql, Dialect::MySql, "ANALYZE SELECT 1"));
    assert!(!is_explain(Engine::Postgres, Dialect::Postgres, "ANALYZE books"));
}
```

`an_explain_is_known_by_its_first_word` passes `Engine::Postgres` first.

In `plan.rs`'s tests, `mariadb_s_analyze_cell_is_its_plan_and_only_its` gains: the same `mariadb_explain.json` fixture under a column named `EXPLAIN` reads as a plan on `Engine::MariaDb` that is not analyzed.

- [ ] **Step 2: Run them to see them fail:** `~/.cargo/bin/cargo test -p tabletist-db --lib plan::` (with `CARGO_TARGET_DIR` set to the worktree's `target/`). Expected: the first fails on `unwrap()` of `None`; the second does not compile (`is_explain` takes two arguments).

- [ ] **Step 3: Implement.** In `Explain::prefix`:

```rust
(Engine::MariaDb, Self::Analyze) => Some("ANALYZE FORMAT=JSON "),
(Engine::MariaDb, Self::Estimate) => Some("EXPLAIN FORMAT=JSON "),
(Engine::Sqlite, _) => None,
```

The doc says MariaDB's are JSON: its text `EXPLAIN` is a table, not a tree.

```rust
pub fn is_explain(engine: Engine, dialect: Dialect, text: &str) -> bool {
    let words = words(dialect, text);
    match words.first().map(String::as_str) {
        Some("EXPLAIN") => true,
        // MariaDB's ANALYZE runs a statement and explains it; ANALYZE
        // TABLE, there and elsewhere, gathers statistics.
        Some("ANALYZE") => {
            matches!(engine, Engine::MariaDb)
                && !matches!(
                    words.get(1).map(String::as_str),
                    None | Some("TABLE" | "LOCAL" | "NO_WRITE_TO_BINLOG")
                )
        }
        _ => false,
    }
}
```

In `read_mysql`, MariaDB's column is `ANALYZE` or `EXPLAIN`:

```rust
let named = match engine {
    Engine::MySql => column.name == "EXPLAIN",
    Engine::MariaDb => matches!(column.name.as_str(), "ANALYZE" | "EXPLAIN"),
    Engine::Postgres | Engine::Sqlite => false,
};
```

- [ ] **Step 4: Run the tests to see them pass**, then fix `src/app.rs`'s one call: `is_explain(engine, dialect, &statement.text)`.

- [ ] **Step 5: Commit** "Give MariaDB its Explain words and read its EXPLAIN FORMAT=JSON".

### Task 2: The button and the question (app)

**Files:** `crates/tabletist-core/src/model.rs`, `src/app.rs`, `src/ui/explain_ask.rs`, `src/ui/explain_ask_tests.rs`, `assets/i18n/*`

- [ ] **Step 1: Write the failing tests.**
  - `model.rs`'s `the_button_is_where_a_plan_engine_is`: MariaDB `explains()`.
  - `app.rs`: `mariadb_has_no_explain_yet` becomes `mariadb_explains_with_its_json_and_its_analyze`, which expects `ANALYZE FORMAT=JSON SELECT 2` read-only with no limit, then `EXPLAIN FORMAT=JSON SELECT 2`. Add `mariadb_s_typed_analyze_is_not_wrapped`: nothing sent, and `said` is the EXPLAIN words. Add `mariadb_s_refused_write_asks_without_run_and_roll_back`, which is MySQL's test with "MariaDB 11.4.2".
  - `explain_ask_tests.rs`: MariaDB's question in both looks has its words, MariaDB's list, and no Run and roll back, as MySQL's test does.
- [ ] **Step 2: Run them to see them fail.**
- [ ] **Step 3: Implement.** In `explain_ask.rs`'s `words`:

```rust
(Engine::MariaDb, Ok(())) => (
    msgid("Explain it without running it?"),
    msgid("MariaDB refused it in a read-only transaction, so it writes. Explain analyze won't run it: on MariaDB a rollback does not undo every write."),
),
(Engine::MariaDb, Err(NoWrites::ReadOnlyConnection | NoWrites::Files)) => (
    msgid("This connection is read-only"),
    msgid("MariaDB refused this statement in a read-only transaction, so it writes. Explain analyze can't run it here."),
),
```

The list in `never_runs` is matched on `ask.engine`. MariaDB's is "A rollback on MariaDB does not undo:", then "Changes to MyISAM, Aria and other tables without transactions." and the shared "AUTO_INCREMENT values it takes.". The terminal line is "a rollback on mariadb does not undo: myisam, aria and other tables without transactions · auto_increment values it takes". Add the five messages to the catalogs with `assets/i18n/update.sh`, with ru and pt-BR translations.
- [ ] **Step 4: Run the tests to see them pass**, and also clippy `-D warnings` and `update.sh --check`.
- [ ] **Step 5: Commit** "Give MariaDB the Explain button and its own write question".

### Task 3: Against the server, and the docs

**Files:** `crates/tabletist-db/tests/mysql.rs`, `docs/src/content/docs/sql-editor.md`

- [ ] **Step 1:** `mysql_s_explain_button_words_read_as_plans` runs on both servers, keyed by `Engine::of` on the server's version. Its write is the multi-table UPDATE on MySQL and a one-table UPDATE on MariaDB. In `mariadb_s_analyze_reads_as_a_tree_and_a_write_is_refused`, `EXPLAIN FORMAT=JSON` now reads as an estimated plan with the same tables.
- [ ] **Step 2:** Run against MariaDB on 53307 (`TABLETIST_TEST_MYSQL_URL=mysql://tabletist:tabletist@localhost:53307/tabletist`), and against MySQL on 53306 where it is up. `tests/mysql.rs` is in ci.yml's `mysql integration` and `mariadb` jobs already.
- [ ] **Step 3:** The docs say what the button sends on MariaDB, and that its write question is MySQL's, with Aria.
- [ ] **Step 4: Commit** "Test MariaDB's Explain words against the server, and say them in the docs".

## Hand test (Bookshop demo on MariaDB, port 53307)

1. Connect to the Bookshop demo on MariaDB. The SQL editor has the Explain button.
2. `SELECT p.name, count(*) FROM publishers p JOIN book_covers c ON c.publisher_id = p.id GROUP BY p.name ORDER BY 2 DESC`. Explain analyze shows the tree with times, and Explain shows the estimates. Raw shows MariaDB's JSON.
3. `UPDATE book_covers SET kind = kind WHERE publisher_id = 17`, then Explain analyze: MariaDB's question, Explain without running and Cancel; Enter explains without running.
4. A typed `ANALYZE FORMAT=JSON SELECT 1`, then Explain: the status line says it is already an EXPLAIN. Run shows it as a tree.
5. Both looks (macOS and Omarchy).
