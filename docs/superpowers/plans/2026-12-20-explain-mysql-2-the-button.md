# MySQL's Explain Button Implementation Plan (#475, step 2)

> **For agentic workers:** REQUIRED SUB-SKILL: Use rubypowers:subagent-driven-development (recommended) or rubypowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Give MySQL connections the Explain button and its menu. Explain sends `EXPLAIN FORMAT=TREE`, Explain analyze sends `EXPLAIN ANALYZE`, and the result shows in step 1's plan tree. A write that Explain analyze meets gets MySQL's own question, which has no Run and roll back.

**Architecture:** The engine that writes a connection's plans becomes the key for the Explain words and for reading a result as a plan. It used to be the SQL dialect. That matters because MySQL and MariaDB share `Driver::MySql` and `Dialect::MySql` but write different plans.
- `plan::Engine::of(driver, server_version)` names that engine, or `None` where the button explains nothing:
  - MariaDB, until #476;
  - a MySQL session whose version is not known yet;
  - BigQuery and Files.
- `Explain::prefix`, `in_statement`, `explained` and `read_result` take the engine.
- `Explained` and `ExplainAsk` carry it.
- `Engine::rolls_back` says whether the question may offer Run and roll back.

**Tech Stack:** Rust; egui (both looks); gettext `.po` files; Starlight docs.

**Design:** These were approved by Igor:
- Canvas group "MySQL plan (#475)". Note n475 items 6 and 8 cover the button.
- The boards MacExplainWriteMySql and OmarchyExplainWriteMySql, with note n475b, cover MySQL's write question (approved 2026-12-20).

**Not in this step:**
- MariaDB's button (#476). Its session adds `Engine::MariaDb` with its own words when it has plans to read.
- SQLite's button (#490, open). Whichever of #490 and this step merges second takes the other's arms in `Explain::prefix`.

---

## Departures from the boards

None planned.

## File structure

| File | What changes |
| --- | --- |
| `crates/tabletist-db/src/plan.rs` | `Engine::of`, `Engine::rolls_back`; `read_result` keyed by `Option<Engine>` |
| `crates/tabletist-db/src/plan/explain.rs` | `prefix` / `in_statement` / `explained` keyed by `Engine`; MySQL's words |
| `crates/tabletist-core/src/model.rs` | `Explained.engine`, `ExplainAsk.engine` + `ExplainAsk::runs`, `finish_run`/`SqlRun::new` take `Option<Engine>`, `Workspace::plan_engine`, `explains` |
| `src/app.rs` | explain, refusal and answer take the engine; tests on MySQL and MariaDB |
| `src/ui/sql_results.rs` | an error's place through `explained.engine` |
| `src/ui/explain_ask.rs` | MySQL's words, no Run and roll back, no `e` hint where nothing rolls back |
| `src/ui/workspace.rs` | the status line's ask keys read `ExplainAsk::runs` |
| `crates/tabletist-db/tests/mysql.rs` | the button's words against the server; a write refused read-only |
| `assets/i18n/*` | four new messages |
| `docs/src/content/docs/sql-editor.md` | the button on MySQL |

---

### Task 1: The engine keys the Explain words (tabletist-db)

**Files:**
- Modify: `crates/tabletist-db/src/plan.rs` (the `Engine` enum, `read_result`, and the tests that call `read_result`)
- Modify: `crates/tabletist-db/src/plan/explain.rs`

- [ ] **Step 1: Write the failing tests** in `plan/explain.rs`'s tests:

```rust
#[test]
fn mysql_is_asked_for_its_tree_and_its_analyze() {
    let all = statements(Dialect::MySql, "SELECT 1;\nSELECT title FROM books;");
    let statement = statement_at(&all, 12).cloned().unwrap();
    let tree = explained(Engine::MySql, &statement, Explain::Estimate).unwrap();
    assert_eq!(tree.text, "EXPLAIN FORMAT=TREE SELECT title FROM books");
    assert_eq!(tree.range, statement.range);
    let analyze = explained(Engine::MySql, &statement, Explain::Analyze).unwrap();
    assert_eq!(analyze.text, "EXPLAIN ANALYZE SELECT title FROM books");
    assert_eq!(
        Explain::Analyze.in_statement(Engine::MySql, "EXPLAIN ANALYZE ".len() + 1),
        Some(1)
    );
}
```

In `plan.rs`'s tests:

```rust
#[test]
fn the_engine_is_told_by_driver_and_server_version() {
    use crate::Driver;
    assert_eq!(Engine::of(Driver::Postgres, None), Some(Engine::Postgres));
    assert_eq!(Engine::of(Driver::Sqlite, None), Some(Engine::Sqlite));
    assert_eq!(Engine::of(Driver::MySql, Some("MySQL 8.4.3")), Some(Engine::MySql));
    // MariaDB's plans are #476's; a version not known yet names neither.
    assert_eq!(Engine::of(Driver::MySql, Some("MariaDB 11.4.2")), None);
    assert_eq!(Engine::of(Driver::MySql, None), None);
    for driver in [Driver::BigQuery, Driver::Redis, Driver::Files] {
        assert_eq!(Engine::of(driver, Some("x")), None);
    }
    assert!(Engine::Postgres.rolls_back());
    assert!(!Engine::MySql.rolls_back());
}

#[test]
fn no_engine_reads_no_plan() {
    let columns = [column("EXPLAIN")];
    let rows = [vec![Value::Text(mysql::tests::TREE.into())]];
    assert_eq!(read_result(None, &columns, &rows, false), ResultPlan::None);
    assert!(matches!(
        read_result(Some(Engine::MySql), &columns, &rows, false),
        ResultPlan::Plan { .. }
    ));
}
```

Use the `column` helper the existing MySQL `read_result` tests in `plan.rs` use, and the `TREE` fixture const of `plan::mysql::tests`.

- [ ] **Step 2: Run them to see them fail**

Run: `~/.cargo/bin/cargo test -p tabletist-db --lib plan`
Expected: compile errors: `Engine::of` and `rolls_back` don't exist yet, and `explained` still takes a `Dialect`.

- [ ] **Step 3: Implement.** In `plan.rs`, below `enum Engine`:

```rust
impl Engine {
    /// The engine whose plans a session on `driver` gets, its server
    /// having named itself `version` (`MySQL 8.4.3`), or `None` where
    /// the plan view reads none of them: MariaDB's are #476's, and a
    /// MySQL session whose version is not known yet may be either.
    pub fn of(driver: crate::Driver, version: Option<&str>) -> Option<Self> {
        use crate::Driver;
        match (driver, version) {
            (Driver::Postgres, _) => Some(Self::Postgres),
            (Driver::Sqlite, _) => Some(Self::Sqlite),
            (Driver::MySql, Some(version)) if !version.starts_with("MariaDB") => Some(Self::MySql),
            (Driver::MySql, _) | (Driver::BigQuery | Driver::Redis | Driver::Files, _) => None,
        }
    }

    /// Whether a write Explain analyze measures can be rolled back whole,
    /// so that the question before it may offer Run and roll back. Not on
    /// MySQL: a rollback leaves MyISAM tables and AUTO_INCREMENT changed.
    pub fn rolls_back(self) -> bool {
        match self {
            Self::Postgres => true,
            Self::MySql | Self::Sqlite => false,
        }
    }
}
```

Make `read_result` take `engine: Option<Engine>` in place of `dialect`. Its match becomes:

```rust
match engine {
    Some(Engine::Postgres) => {}
    Some(Engine::MySql) => return read_mysql(columns, rows),
    Some(Engine::Sqlite) => return sqlite::read_result(columns, rows, truncated),
    None => return ResultPlan::None,
}
```

Its doc gets this line: "`engine` is [`Engine::of`] the session: none reads no plan."

Change every test in `plan.rs` and `plan/sqlite.rs` that calls the crate's `read_result(Dialect::X, …)`:
- `Dialect::Postgres` becomes `Some(Engine::Postgres)`.
- `Dialect::MySql` becomes `Some(Engine::MySql)`.
- `Dialect::Sqlite` becomes `Some(Engine::Sqlite)`.
- A test that checked BigQuery or DuckDB reads nothing now passes `None`.

In `plan/explain.rs`:
- `use crate::Dialect;` becomes `use crate::Dialect; use super::Engine;`. `Dialect` stays for `is_explain`.
- `prefix` becomes:

```rust
/// The words put before the statement for `engine`. Text, never
/// `FORMAT JSON`: Raw shows the engine's own words (the spec's
/// Decision 7). MySQL's estimates are `FORMAT=TREE`, as its
/// `EXPLAIN ANALYZE` writes them. `None` where the engine has no
/// such mode.
pub fn prefix(self, engine: Engine) -> Option<&'static str> {
    match (engine, self) {
        (Engine::Postgres, Self::Analyze) => Some("EXPLAIN (ANALYZE, BUFFERS) "),
        (Engine::Postgres, Self::Estimate) => Some("EXPLAIN "),
        (Engine::MySql, Self::Analyze) => Some("EXPLAIN ANALYZE "),
        (Engine::MySql, Self::Estimate) => Some("EXPLAIN FORMAT=TREE "),
        (Engine::Sqlite, _) => None,
    }
}
```

- `in_statement(self, engine: Engine, position)` and `explained(engine: Engine, statement, how)` pass `engine` through.
- The module doc names MySQL's `EXPLAIN FORMAT=TREE` / `EXPLAIN ANALYZE`.
- The existing tests change:
  - `Dialect::Postgres` becomes `Engine::Postgres` in `explained` and `in_statement` calls.
  - `only_postgres_is_explained` becomes `sqlite_is_not_explained_yet`. It asserts that `explained(Engine::Sqlite, …)` is `None` for both modes.

- [ ] **Step 4: Run the tests**

Run: `~/.cargo/bin/cargo test -p tabletist-db --lib plan`
Expected: PASS. The workspace build fails until Task 2.

- [ ] **Step 5: Commit**: `git commit -am "Key the Explain words and plan reading by the engine, and give MySQL its words (#475)"`. Commit after Task 2 if the workspace must build at every commit. It must, so take Tasks 1 and 2 as one commit.

### Task 2: The model carries the engine (tabletist-core) and the app sends MySQL's words

**Files:**
- Modify: `crates/tabletist-core/src/model.rs`: `Explained` (≈6899), `ExplainAsk` (≈4170), `SqlRun::new` (≈6760), `finish_run` (≈7680), `explains` (≈8073), and the tests that build them
- Modify: `crates/tabletist-core/src/fixtures.rs:771`
- Modify: `src/app.rs`: `explain_statement` (≈8709), `explain_refused`, `answer_explain`, the `finish_run` call (≈6138), and tests
- Modify: `src/ui/sql_results.rs:1288`

- [ ] **Step 1: Write the failing tests.** In `model.rs` tests, beside `only_postgres_explains`, rename that test to `the_button_is_where_a_plan_engine_is` and make it:

```rust
#[test]
fn the_button_is_where_a_plan_engine_is() {
    let mut workspace = crate::fixtures::workspace();
    workspace.driver = tabletist_db::Driver::Postgres;
    assert!(workspace.explains());
    workspace.driver = tabletist_db::Driver::MySql;
    // Not before the server says which it is.
    assert!(!workspace.explains());
    workspace.server_version.value = Some("MySQL 8.4.3".into());
    assert!(workspace.explains());
    assert_eq!(workspace.plan_engine(), Some(tabletist_db::plan::Engine::MySql));
    workspace.server_version.value = Some("MariaDB 11.4.2".into());
    assert!(!workspace.explains());
    for driver in [
        tabletist_db::Driver::Sqlite,
        tabletist_db::Driver::BigQuery,
        tabletist_db::Driver::Redis,
        tabletist_db::Driver::Files,
    ] {
        workspace.driver = driver;
        assert!(!workspace.explains(), "{driver:?}");
    }
}
```

SQLite stays without the button until #490. #490 changes this one line.

In `src/app.rs` tests, next to `postgres_sql`:

```rust
/// A SQL editor on MySQL 8.4 (or the server `version`) with `text`
/// typed, its cursor at `cursor`.
fn mysql_sql(harness: &mut Harness, version: &str, text: &str, cursor: usize) -> (ConnTabId, TabId) {
    let (tab, id) = new_sql(harness);
    let workspace = harness.app.workspace_mut(tab).unwrap();
    workspace.driver = Driver::MySql;
    workspace.server_version.value = Some(version.into());
    type_sql(harness, tab, id, text, cursor);
    (tab, id)
}

#[test]
fn mysql_explains_with_its_tree_and_its_analyze() {
    let mut harness = Harness::new();
    let (tab, id) = mysql_sql(&mut harness, "MySQL 8.4.3", "SELECT 2", 0);
    explain(&mut harness, tab, id, Some(Explain::Analyze));
    assert_eq!(
        sent_run(&harness),
        (
            vec!["EXPLAIN ANALYZE SELECT 2".to_owned()],
            tabletist_db::ScriptMode::ReadOnly,
            u32::MAX
        )
    );
    harness.answer_sql(Ok(script_outcome(vec![rows_outcome(1)])), None);
    explain(&mut harness, tab, id, Some(Explain::Estimate));
    assert_eq!(sent_run(&harness).0, ["EXPLAIN FORMAT=TREE SELECT 2"]);
}

#[test]
fn mariadb_has_no_button_yet() {
    let mut harness = Harness::new();
    let (tab, id) = mysql_sql(&mut harness, "MariaDB 11.4.2", "SELECT 2", 0);
    let before = harness.app.backend.sent.len();
    explain(&mut harness, tab, id, Some(Explain::Analyze));
    assert_eq!(harness.app.backend.sent.len(), before, "nothing sent");
}
```

- [ ] **Step 2: Run them to see them fail**

Run: `~/.cargo/bin/cargo test -p tabletist --lib mysql_explains mariadb_has_no`
Expected: compile errors from Task 1's signatures, then failures.

- [ ] **Step 3: Implement.**

`model.rs`:

```rust
pub struct Explained {
    pub how: tabletist_db::plan::Explain,
    /// Whose words were put before the statement: an error's place in
    /// what was sent is found through them.
    pub engine: tabletist_db::plan::Engine,
    pub statement: tabletist_db::sql::Statement,
}
```

`ExplainAsk` gains `pub engine: tabletist_db::plan::Engine` ("whose refusal it was: its words, and whether Run and roll back can be offered") and:

```rust
impl ExplainAsk {
    /// Whether Run and roll back is offered: the session can write, and
    /// the engine rolls a write back whole.
    pub fn runs(&self) -> bool {
        self.writes.is_ok() && self.engine.rolls_back()
    }
}
```

`Workspace`:

```rust
/// The engine whose plans this workspace's results are read as, where
/// the plan view reads them (`plan::Engine::of`).
pub fn plan_engine(&self) -> Option<tabletist_db::plan::Engine> {
    tabletist_db::plan::Engine::of(self.driver, self.server_version.value.as_deref())
}

/// Whether the SQL editors of this workspace have the Explain button:
/// where its plans are read, and the engine has Explain's words.
pub fn explains(&self) -> bool {
    self.plan_engine().is_some_and(|engine| {
        tabletist_db::plan::Explain::Estimate.prefix(engine).is_some()
    })
}
```

`SqlRun::new(…, engine: Option<tabletist_db::plan::Engine>)`:
- the error position uses `explained.how.in_statement(explained.engine, at)`;
- the plan is `read_result(engine, …)`.

`finish_run(…, engine: Option<Engine>)` passes it through. The tests change in two places:
- `finish_run` calls pass `Some(tabletist_db::plan::Engine::Postgres)` where they passed `Dialect::Postgres`.
- `fixtures.rs:771` passes `tabletist_db::plan::Engine::of(driver, None)`, keeping its driver. Read the helper and use the engine its dialect stood for.

The `Explained { how, statement }` literals in tests get `engine: tabletist_db::plan::Engine::Postgres`, and the `ExplainAsk { … }` literal gets `engine: …::Postgres`.

`src/app.rs`:
- `explain_statement`:
  - Take `let Some(engine) = workspace.plan_engine() else { return };` beside `dialect`. `dialect` is still needed for `statements` and `is_explain`.
  - `explained(engine, &statement, how)`.
  - Build `Explained { how, engine, statement }`.
- `explain_refused`:
  - Read `workspace.plan_engine()` with `driver`.
  - Return `false` when it is `None`.
  - Put `engine` into `ExplainAsk`.
- `answer_explain`:
  - Take `engine` from the ask.
  - `ExplainAnswer::RunAndRollBack` sends nothing unless `engine.rolls_back()`, beside the `sql_writes` check.
  - `explained(engine, …)`.
  - `Explained { how, engine, statement }`.
- The `finish_run` call (≈6138) passes `workspace.plan_engine()`. Read it where `dialect` is read for that block, before `sql` is borrowed.

`src/ui/sql_results.rs:1288`: `position.and_then(|at| explained.how.in_statement(explained.engine, at))`. Drop the `zip(driver.dialect())`. If `driver` is then unused there, take it off the function's parameters and its callers.

- [ ] **Step 4: Run the tests**

Run:
- `~/.cargo/bin/cargo test -p tabletist-core --lib`
- `~/.cargo/bin/cargo test -p tabletist --lib explain`
- `~/.cargo/bin/cargo clippy --workspace --all-targets -- -D warnings`

Expected: PASS and clean.

- [ ] **Step 5: Commit** Tasks 1 and 2 together.

### Task 3: MySQL's write question

**Files:**
- Modify: `src/ui/explain_ask.rs`, `src/ui/workspace.rs:2880,3077,3636`, `src/app.rs` (tests), `src/ui/explain_ask_tests.rs`

- [ ] **Step 1: Write the failing tests.** In `src/app.rs`, beside `refused_explain`:

```rust
#[test]
fn mysql_s_refused_write_asks_without_run_and_roll_back() {
    let mut harness = Harness::new();
    let tab = harness.connect_fake_as(false);
    let workspace = harness.app.workspace_mut(tab).unwrap();
    workspace.driver = Driver::MySql;
    workspace.server_version.value = Some("MySQL 8.4.3".into());
    harness.app.apply(Action::NewSqlTab(tab));
    let id = harness.app.workspace(tab).unwrap().active_tab.unwrap();
    type_sql(&mut harness, tab, id, "UPDATE users SET name = 'x'", 0);
    explain(&mut harness, tab, id, Some(Explain::Analyze));
    harness.answer_sql(Ok(script_outcome(vec![refused_write()])), None);
    let Some(Dialog::ExplainWrite(ask)) = &harness.app.dialog else {
        panic!("no question: {:?}", harness.app.dialog);
    };
    assert_eq!(ask.writes, Ok(()));
    assert!(!ask.runs(), "MySQL's rollback does not undo every write");
    // An answer that is not offered sends nothing.
    let before = harness.app.backend.sent.len();
    answer_explain(&mut harness, crate::model::ExplainAnswer::RunAndRollBack);
    assert_eq!(harness.app.backend.sent.len(), before);
}
```

`refused_write()` gives SQLSTATE 25006, which `refuses_writes` reads for `Driver::MySql` too.

In `src/ui/explain_ask_tests.rs`, add a test that draws a MySQL ask in each look. Build it from the file's existing PostgreSQL helper, with `engine: Engine::MySql`, and check four things:
- the title "Explain it without running it?" (`explain it without running it?` in Omarchy) is shown;
- "Run and roll back" (`run and roll back`) is not;
- "A rollback on MySQL does not undo:" is shown on macOS;
- Enter answers `WithoutRunning`.

Follow that file's own test shape. Read it first and copy its PostgreSQL test with the engine changed.

- [ ] **Step 2: Run them to see them fail**

Run: `~/.cargo/bin/cargo test -p tabletist --lib mysql_s_refused explain_ask`

- [ ] **Step 3: Implement** in `src/ui/explain_ask.rs`.
- `words(engine, writes)`:

```rust
fn words(engine: Engine, writes: Result<(), NoWrites>) -> (Msgid, Msgid) {
    match (engine, writes) {
        (Engine::MySql, Ok(())) => (
            // Translators: the title of the question before Explain
            // analyze of a statement that writes, on MySQL, where it is
            // never run: only its estimates are offered.
            msgid("Explain it without running it?"),
            msgid(
                "MySQL refused it in a read-only transaction, so it writes. Explain analyze won't run it: on MySQL a rollback does not undo every write.",
            ),
        ),
        (Engine::MySql, Err(NoWrites::ReadOnlyConnection | NoWrites::Files)) => (
            msgid("This connection is read-only"),
            msgid(
                "MySQL refused this statement in a read-only transaction, so it writes. Explain analyze can't run it here.",
            ),
        ),
        (_, Ok(())) => (/* today's PostgreSQL pair */),
        (_, Err(NoWrites::ReadOnlyConnection | NoWrites::Files)) => (/* today's */),
        (_, Err(NoWrites::Unconfirmed)) => (/* today's */),
    }
}
```

Spell out today's PostgreSQL arms exactly as they are now. Don't use placeholders.

- `runs` becomes `ask.runs()` everywhere in the file.
- Under the statement, the sheet shows today's list when `runs`. When `ask.engine == Engine::MySql && ask.writes.is_ok()`, it shows MySQL's:
  - lead: "A rollback on MySQL does not undo:";
  - lines: "Changes to MyISAM and other tables without transactions." and "AUTO_INCREMENT values it takes.".
- The terminal's dim line in that case is "a rollback on mysql does not undo: myisam and other tables without transactions · auto_increment values it takes".
- The terminal hints where nothing rolls back are `enter` (explain without running) and `esc` (cancel), with no `e` hint. Its `enter` hint carries the "Explain without running" button name, since there is no second one. Typed `e` still answers. Keep the read-only PostgreSQL variant's hints as they are: only the MySQL ask drops `e`.
- The module doc and `terminal`'s doc say that MySQL's question offers no Run and roll back.

In `src/ui/workspace.rs`:
- `explain_writes: Result<(), NoWrites>` becomes two fields read off the dialog: `explain_runs: bool` from `ask.runs()` (true with no question open), and `explain_e: bool` from `ask.engine.rolls_back() || ask.writes.is_err()` (true with no question open).
- The pairs:
  - `pairs[0].1` becomes "explain without running" when `!explain_runs`;
  - the `ExplainWithoutRunning` pair is dropped when `!explain_e`.

- [ ] **Step 4: Run the tests and checks**

Run:
- `~/.cargo/bin/cargo test -p tabletist --lib explain`
- `~/.cargo/bin/cargo clippy --workspace --all-targets -- -D warnings`

Expected: PASS.

- [ ] **Step 5: Commit**: `git commit -am "Ask MySQL's own question when Explain analyze meets a write (#475)"`

### Task 4: Words, docs and the server test

**Files:**
- Modify: `assets/i18n/tabletist.pot`, `assets/i18n/ru.po`, `assets/i18n/pt-BR.po`
- Modify: `docs/src/content/docs/sql-editor.md`
- Modify: `crates/tabletist-db/tests/mysql.rs` (it is already in `ci.yml`'s MySQL and MariaDB jobs)

- [ ] **Step 1: The server test**, beside `mysql_s_plans_read_as_trees`:

```rust
#[tokio::test]
async fn mysql_s_explain_button_words_read_as_plans() {
    let Some(connection) = connect().await else {
        return;
    };
    if on_mariadb(&connection).await {
        return;
    }
    use tabletist_db::plan::{Engine, Explain};
    let query = "SELECT u.name FROM users u JOIN orders o ON o.user_id = u.id";
    for how in [Explain::Analyze, Explain::Estimate] {
        let prefix = how.prefix(Engine::MySql).unwrap();
        let plan = mysql_plan(&connection, &format!("{prefix}{query}"))
            .await
            .unwrap_or_else(|| panic!("{how:?} reads as a plan"));
        assert_eq!(plan.analyzed(), how == Explain::Analyze, "{plan:?}");
    }
    // Explain analyze is sent read-only: a write is refused, 25006.
    let refused = run_read_only(
        &connection,
        &format!("{}UPDATE users SET name = name", Explain::Analyze.prefix(Engine::MySql).unwrap()),
    )
    .await;
    assert!(is_refused_write(&refused), "{refused:?}");
}
```

Use the helpers that `tests/mysql.rs` already has for a read-only script run and for the 25006 match. Read the tests near lines 1764, 1835 and 2193 and use what they use. Don't add a new helper when one fits.

`mysql_plan` (step 1) calls `read_result`. Change it to pass `Some(Engine::MySql)`.

- [ ] **Step 2: Docs.**
- The Plans section of `sql-editor.md` says the Explain button is there on MySQL: Explain sends `EXPLAIN FORMAT=TREE`, and Explain analyze sends `EXPLAIN ANALYZE` read-only.
- A write is never run on MySQL. The question offers Explain without running, because a rollback does not undo MyISAM tables or AUTO_INCREMENT.
- MariaDB has no button yet.

- [ ] **Step 3: Translations.** Run `assets/i18n/update.sh`, then fill these in `ru.po` and `pt-BR.po`:
  - "Explain it without running it?"
  - the two MySQL "refused it" sentences
  - "A rollback on MySQL does not undo:"
  - the two list lines
  - the terminal line

Then run `assets/i18n/update.sh --check`. Expected: OK.

- [ ] **Step 4: Everything**

Run:
- `~/.cargo/bin/cargo fmt --all`
- `~/.cargo/bin/cargo clippy --workspace --all-targets -- -D warnings`
- `~/.cargo/bin/cargo test --workspace --no-fail-fast`

Expected: all pass except the local Valkey probe.

Run the MariaDB server test with `TABLETIST_TEST_MYSQL_URL=mysql://tabletist:tabletist@localhost:53307/tabletist` (where it is up). Expected: the new test returns early on MariaDB.

- [ ] **Step 5: Commit, push, PR** "Give MySQL the Explain button (#475, step 2)". The PR body has:
- "Closes #475";
- the departures, if any;
- the checks;
- the hand-test list below.

## Hand test on the MySQL Bookshop (port 53306)

Do each in both looks.
- [ ] The toolbar has **Explain analyze ⌘E** with ▾ (`explain analyze ctrl+e ▾`), and the menu has both modes.
- [ ] With the caret in the step 1 hand test's Bookshop query, Explain analyze shows the tree with times. The bar reads "Explain analyze · statement at line N · time". Raw shows MySQL's `EXPLAIN ANALYZE` text.
- [ ] Explain (from the menu) shows the estimates tree. Raw starts with `->`, as `FORMAT=TREE` writes it.
- [ ] Explain analyze on `UPDATE books b JOIN publishers p ON p.id = b.publisher_id SET b.title = b.title` (MySQL measures multi-table writes only; a single-table `UPDATE` gets MySQL's "doesn't yet support" error in Messages) opens "Explain it without running it?". It has Explain without running and Cancel, and no Run and roll back. Enter shows the estimates, and nothing is written.
- [ ] On a read-only connection, the same opens "This connection is read-only" with MySQL named.
- [ ] A MariaDB connection (port 53307) has no Explain button.
