# Explain plan tree, run 2: the Explain button Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use rubypowers:subagent-driven-development (recommended) or rubypowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The SQL editor gets an Explain split button on PostgreSQL connections, in both looks. Its face runs the mode picked last (**Explain analyze ⌘E** or **Explain ⌘E**), and its ▾ opens a menu of the two modes. ⌥⌘E always runs Explain analyze. Explain analyze runs the statement at the caret in a read-only transaction. When PostgreSQL refuses it as a write, the app asks before it runs the statement again in a write transaction that is always rolled back. The plan shows in run 1's tree.

**Architecture:**
- **tabletist-db.** A third `ScriptMode`, `WriteRolledBack`: one read-write transaction that is always rolled back. Only PostgreSQL runs it; every other session refuses it before anything is sent. The new `plan::explain` module wraps the statement at the caret (`EXPLAIN (ANALYZE, BUFFERS) …` or `EXPLAIN …`) and maps an error's position back into it.
- **The run.** `RunInFlight` and `SqlRun` remember which statement they explain (`Explained`). Results, the footer and the status line name the mode, and the error mark lands in the editor's own text. Results draws the plan with run 1's view, unchanged.
- **The menu and the ask.** Both are `Dialog`s, as Copy as and the every-row question are, with keys of their own. The app keeps the pick (`App::explain`). It turns PostgreSQL's SQLSTATE 25006 into the ask, never a guess from the statement's name.

**Tech Stack:** Rust, egui (headless tests through `src/testing.rs`), tokio-postgres (the server tests), gettext catalogs in `assets/i18n/`.

**Spec:** `docs/superpowers/specs/2026-12-07-explain-plan-tree-design.md`, run 2 of its "Runs", with Decisions 1, 3, 6 and 7.

**Design:** the canvas (https://claude.ai/artifact/4FtP3GnsXevWfpBsotjVb6), page "SQL editor", group "Explain and the plan tree (#341)":
- `MacExplainMenu` and `OmarchyExplainMenu`: the split button and its menu.
- `MacExplainWrite` and `OmarchyExplainWrite`: the ask before a write.
- `MacPlanTree`, `MacPlanRaw`, `OmarchyPlanTree` and `OmarchyPlanRaw`: a run from the button, labelled "Explain analyze · statement at line 1 · 1,287 ms · rolled back".

Never commit design material or screenshots, and keep them out of tests.

**Runs as PRs:** three steps, a PR each. Each step ships on its own.
1. **Step 1 (Tasks 1–4):** the rolled-back write mode and the Explain statement, in tabletist-db. Nothing in the app calls them yet.
2. **Step 2 (Tasks 5–13):** the button, its menu, the keys, and the labels of a run from the button. Until step 3, Explain analyze of a write shows PostgreSQL's refusal in Messages.
3. **Step 3 (Tasks 14–20):** the ask before a write, in both looks.

Start each step from `main` once the step before it is merged: `git fetch origin main && git switch -c <branch> origin/main`. Never push to a PR that is merged: check `gh pr view <n> --json state` first.

---

## Decided before code

For Igor's yes or no. Each row is something the boards and the spec don't draw or don't say:

| The spec or the boards | This run builds | Why |
|---|---|---|
| (not drawn) A run of plain Explain from the button | Results bar: "Explain · statement at line 1 · 4 ms". macOS footer: "Explain · 4 ms", then the switch ("Read-only"). Terminal line: "ln 7:23 · explain · 4 ms" | The boards draw only Explain analyze's run. Nothing ran, so nothing is rolled back. |
| (not said) A pick in the Explain ▾ menu | Runs that mode at once, and the face shows it from then on | A split button's menu runs what it lists. ⌘E then repeats it. |
| (not said) Where the pick is kept | In the app, for every editor, until it quits. Explain analyze at first, as every board's face | The spec names no setting. A key in `settings.toml` can come later. |
| (not said) A selection, or the "Run: whole tab" setting | Explain takes the statement at the caret all the same | Explain explains one statement. |
| (not drawn) The ask on a read-only session (spec: "says the connection is read-only") | Title "This connection is read-only". Words: "PostgreSQL refused this statement in a read-only transaction, so it writes. Explain analyze can't run it here." Buttons Cancel and **Explain without running**, the default. Terminal foot: "enter explain without running · e explain without running · esc cancel" | The spec names the answers, not the words. |
| (not said) A production connection whose writes are asked about first (`NoWrites::Unconfirmed`) | The read-only ask, with the words "Read-write runs on a production connection are not available yet." | A rolled-back write still takes row locks and fires triggers on production. The app sends no write there without that question, which is not built yet. |
| (not said) What Results show while the ask is open | As `MacExplainWrite` draws it: the bar says "Explain analyze · statement at line 1 · waiting for your answer", and the body says "Nothing has run yet." Cancel brings the last result back | The refused attempt ran nothing. It is kept neither as a run nor in History. |
| (not said) The ask, while another dialog is open as the refusal comes back | No ask. The run ends like any refused run, and Messages show PostgreSQL's words | A dialog the person opened is not taken away. |
| (not said) Show all, Run without timeout and the refused-write card ("Run in a read-write transaction"), after a run from the button | Not offered | Each one sends the run's statements again under the tab's switch. After an Explain analyze of a write, that would commit it. |
| (not drawn) Where "This statement is already an EXPLAIN: run it with Run" is said | The toast on macOS and Windows, and the status line on Omarchy, where a copy's words go | The spec gives the words, not the place. |
| Terminal mode line: `MENU` and `ASK` in filled blocks | Words in the accent, as `PLAN` is drawn (#441) | The same as the plan's own mode. |
| Omarchy menu notes in a column | The names are padded to one width in the terminal's monospace font | It needs no new column feature in the menu. |
| (not drawn) The macOS menu bar's Query menu | No Explain items | Not drawn, and Run statement has none either. |

The ask's Enter: the boards make **Run and roll back** the primary button on macOS, and `enter run and roll back` on Omarchy. Enter answers that way in both looks: the run is rolled back.

Igor said yes to the four rows about the ask (the read-only session, `NoWrites::Unconfirmed`, Results while asking, another dialog open) on 2026-12-19, for #474.

## Files

**Step 1: tabletist-db**
- Modify `crates/tabletist-db/src/script.rs`: `ScriptMode::WriteRolledBack`, its words, and `ROLLED_BACK_WRITES`.
- Modify `crates/tabletist-db/src/lib.rs`: `run_script` refuses the mode everywhere but PostgreSQL, and on a read-only session. Update the crate's doc comment.
- Modify `crates/tabletist-db/src/pg/script.rs` and `crates/tabletist-db/src/pg/script/write.rs`: the rolled-back run.
- Modify `crates/tabletist-db/src/sqlite.rs`, `crates/tabletist-db/src/duck.rs`, `crates/tabletist-db/src/bigquery.rs` and `crates/tabletist-db/src/sql/shape.rs`: their matches name the new mode.
- Create `crates/tabletist-db/src/plan/explain.rs`: `Explain`, `explained`, `is_explain`. Modify `crates/tabletist-db/src/plan.rs` to declare it.
- Modify `crates/tabletist-db/tests/postgres.rs` and `crates/tabletist-db/tests/sqlite.rs`.
- Modify `crates/tabletist-core/src/model.rs` and `src/app.rs`: their matches on `ScriptMode` name the new mode.

**Step 2: the button, the menu and the keys**
- Modify `crates/tabletist-core/src/model.rs`:
  - `Explained`; `RunInFlight::explain` and `SqlRun::explain`; `SqlTab::start_explain`.
  - `SqlTab::explain_open` and `ExplainOpen`; `Workspace::explains`.
  - `ExplainMenu` and `Dialog::ExplainMenu`.
  - The new `Action`s.
- Modify `crates/tabletist-core/src/keymap.rs`: Explain and Explain analyze are built. Add `OpenExplainMenu`, `MoveInExplainMenu`, `PickExplain`, `CloseExplainMenu` and `When::ExplainMenu`.
- Modify `src/app.rs`: `App::explain` (the pick), `App::explain_statement`, the menu's actions, and `send_run_as`.
- Modify `src/ui/menu.rs`: `Item::below` (a second line) and `Item::radio` (the terminal's ● and ○).
- Create `src/ui/explain_button.rs`: the split button in both looks, and the menu with its keys.
- Modify `src/ui/sql_editor.rs`: the button in both toolbars, and the labels of a run from it in the footer and status summary.
- Modify `src/ui/sql_results.rs`: the bar's label; no card, Show all or Run without timeout after a run from the button.
- Modify `src/ui/workspace.rs`: the `MENU` mode line. Pass the pick to `sql_editor::show`.
- Modify `src/ui/keys.rs`: ⌘E, ⌥⌘E and `ctrl+shift+e`.
- Modify `src/ui/mod.rs`: draw the menu and read its keys; `mod explain_button;` and `#[cfg(test)] mod explain_button_tests;`.
- Create `src/ui/explain_button_tests.rs`.
- Modify `src/ui/keyboard_tests.rs`: Explain is no longer "not built yet".
- Modify `assets/i18n/*`, `docs/src/content/docs/sql-editor.md` and `docs/src/content/docs/keyboard-shortcuts.md`.

**Step 3: the ask**
- Modify `crates/tabletist-core/src/model.rs`: `ExplainAsk`, `ExplainAnswer`, `Dialog::ExplainWrite`, `Action::AnswerExplain`, `ExplainOpen::Asking` and `SqlTab::explain_refused`.
- Modify `crates/tabletist-core/src/keymap.rs`: `When::ExplainAsk`, with `ExplainRunAndRollBack`, `ExplainWithoutRunning` and `CancelExplain`.
- Modify `src/app.rs`: a refused Explain analyze opens the ask, and the answers.
- Create `src/ui/explain_ask.rs` and `src/ui/explain_ask_tests.rs`.
- Modify `src/ui/sql_results.rs`, `src/ui/sql_editor.rs` and `src/ui/workspace.rs`: "waiting for your answer", "Nothing has run yet.", "asking" and `ASK`.
- Modify `src/ui/mod.rs`, `assets/i18n/*` and the two docs pages.

Build with `~/.cargo/bin/cargo` (the mise shim fails here). Point `CARGO_TARGET_DIR` at this worktree's `target/`, never `/tmp`. The Bash tool is zsh: write `${VAR}:x`, and never name a variable `path`.

---

# Step 1: the rolled-back write and the Explain statement

### Task 1: `ScriptMode::WriteRolledBack`, refused everywhere but PostgreSQL

**Files:**
- Modify: `crates/tabletist-db/src/script.rs:10-42`
- Modify: `crates/tabletist-db/src/lib.rs:1-12`, `:84-96`, `:268-306`
- Modify: `crates/tabletist-db/src/sqlite.rs:150-155`, `:400-410`, and the test match at `:2700-2710`
- Modify: `crates/tabletist-db/src/duck.rs:2343-2347`
- Modify: `crates/tabletist-db/src/bigquery.rs:782-784`
- Modify: `crates/tabletist-db/src/sql/shape.rs:354-370`
- Modify: `crates/tabletist-core/src/model.rs:6417-6428`, `:6815-6818`, `:7761-7764`
- Modify: `src/app.rs:8513-8516`, `:8683-8688`
- Test: `crates/tabletist-db/tests/sqlite.rs`

- [ ] **Step 1: Write the failing test**

Append to `crates/tabletist-db/tests/sqlite.rs`:

```rust
#[tokio::test]
async fn a_rolled_back_write_run_is_refused_off_postgres_with_nothing_sent() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("fixture.db");
    tabletist_db::fixtures::write_sqlite_demo(&file).unwrap();
    let connection = writable(&file).await;
    let statements = tabletist_db::sql::statements(Dialect::Sqlite, "DELETE FROM users");
    let refused = connection
        .run_script(&statements, 10, ScriptMode::WriteRolledBack, &StopFlag::new())
        .await;
    assert!(matches!(refused, Err(Error::Unsupported(_))), "{refused:?}");
    let counted = connection
        .run_script(
            &tabletist_db::sql::statements(Dialect::Sqlite, "SELECT count(*) FROM users"),
            10,
            ScriptMode::ReadOnly,
            &StopFlag::new(),
        )
        .await
        .unwrap();
    let StatementOutcome::Rows { rows, .. } = &counted.results[0].outcome else {
        panic!("{counted:?}");
    };
    assert_ne!(rows[0][0], Value::Int(0), "nothing was deleted");
}

#[tokio::test]
async fn a_rolled_back_write_run_is_refused_on_a_read_only_session() {
    let (connection, _dir) = fixture().await;
    let statements = tabletist_db::sql::statements(Dialect::Sqlite, "SELECT 1");
    let refused = connection
        .run_script(&statements, 10, ScriptMode::WriteRolledBack, &StopFlag::new())
        .await;
    assert_eq!(refused, Err(Error::ReadOnly));
}
```

- [ ] **Step 2: Run it to see it fail**

Run: `~/.cargo/bin/cargo test -p tabletist-db --test sqlite rolled_back_write`
Expected: FAIL to compile with "no variant named `WriteRolledBack`".

- [ ] **Step 3: The mode**

In `crates/tabletist-db/src/script.rs`, add the variant after `Write`, and name it in both matches:

```rust
    /// One read-write transaction that is always rolled back, whatever
    /// its statements did: what Explain analyze runs a statement that
    /// writes in, to measure it. PostgreSQL only: every other session
    /// refuses it before anything is sent (`ROLLED_BACK_WRITES`).
    WriteRolledBack,
```

```rust
impl ScriptMode {
    /// The transaction a run of this mode is in, for a message.
    pub(crate) fn transaction(self) -> &'static str {
        match self {
            Self::ReadOnly => "the read-only transaction",
            Self::Write | Self::WriteRolledBack => "the transaction",
        }
    }
}

/// Why a session other than PostgreSQL's refuses a
/// [`ScriptMode::WriteRolledBack`] run.
pub(crate) const ROLLED_BACK_WRITES: &str =
    "a run that writes and is rolled back runs on PostgreSQL only";
```

In `refusal_sentence`, add the arm:

```rust
        ScriptMode::WriteRolledBack => format!(
            "Tabletist runs the statement in a transaction of its own and rolls it back, so \
             {what} is not allowed"
        ),
```

- [ ] **Step 4: `run_script` refuses it**

In `crates/tabletist-db/src/lib.rs`, replace the first check of `run_script` (`if mode == ScriptMode::Write && self.access == Access::ReadOnly`) with:

```rust
        let writes = match mode {
            ScriptMode::ReadOnly => false,
            ScriptMode::Write | ScriptMode::WriteRolledBack => true,
        };
        if writes && self.access == Access::ReadOnly {
            return Err(Error::ReadOnly);
        }
        if mode == ScriptMode::WriteRolledBack {
            match self.driver() {
                Driver::Postgres => {}
                Driver::MySql | Driver::Sqlite | Driver::BigQuery | Driver::Redis | Driver::Files => {
                    return Err(Error::Unsupported(script::ROLLED_BACK_WRITES));
                }
            }
        }
```

If `script` is not in scope as a module path there, use `crate::script::ROLLED_BACK_WRITES`.

Extend the doc comment above `run_script`:

```rust
    /// In [`ScriptMode::WriteRolledBack`] it is read-write and always
    /// rolled back; only PostgreSQL runs it, and every other session
    /// answers [`Error::Unsupported`] with nothing sent.
```

The crate's header comment (lines 4–12) and `Access`'s doc (lines 84–86) say which calls write. Add "and in [`ScriptMode::WriteRolledBack`], which is always rolled back" after each mention of `ScriptMode::Write`.

- [ ] **Step 5: The drivers' matches**

No driver but PostgreSQL ever receives the mode. Their matches still name it, and each returns the same refusal:

`crates/tabletist-db/src/sqlite.rs`, `begin`:

```rust
    let sql = match mode {
        ScriptMode::ReadOnly => "BEGIN DEFERRED",
        ScriptMode::Write => "PRAGMA query_only = OFF; BEGIN IMMEDIATE",
        // `Connection::run_script` refuses it before it comes here.
        ScriptMode::WriteRolledBack => {
            return Err(Error::Unsupported(crate::script::ROLLED_BACK_WRITES));
        }
    };
```

`sqlite.rs:406-409`:

```rust
            return Err(match mode {
                ScriptMode::ReadOnly => Error::LeftReadOnly,
                ScriptMode::Write | ScriptMode::WriteRolledBack => Error::LeftTransaction,
            });
```

The test match at `sqlite.rs:2706-2707` (`ScriptMode::ReadOnly => vec![text.to_owned()]`): read the test. It loops over `ReadOnly` and `Write` only. Add `ScriptMode::WriteRolledBack => unreachable!("the test runs ReadOnly and Write")`.

`crates/tabletist-db/src/duck.rs:2343`:

```rust
        match mode {
            ScriptMode::ReadOnly => {}
            ScriptMode::Write if self.access == Access::Writable => {}
            ScriptMode::Write => return Err(Error::ReadOnly),
            ScriptMode::WriteRolledBack => {
                return Err(Error::Unsupported(crate::script::ROLLED_BACK_WRITES));
            }
        }
```

`crates/tabletist-db/src/bigquery.rs:782` (`if mode == ScriptMode::Write { return Err(Error::ReadOnly); }`):

```rust
        match mode {
            ScriptMode::ReadOnly => {}
            ScriptMode::Write => return Err(Error::ReadOnly),
            ScriptMode::WriteRolledBack => {
                return Err(Error::Unsupported(crate::script::ROLLED_BACK_WRITES));
            }
        }
```

`crates/tabletist-db/src/sql/shape.rs:354`: a rolled-back run leaves no rows to delete.

```rust
    match run.mode {
        ScriptMode::ReadOnly => {}
        ScriptMode::WriteRolledBack => return Err(NotDeletable::RolledBack),
        ScriptMode::Write => {
            // … unchanged
        }
    }
```

MySQL's `mysql/script.rs:61` and PostgreSQL's `pg/script.rs:40` compare with `==`, and the compiler does not name them. MySQL never receives the mode. PostgreSQL's comparison is Task 2's.

- [ ] **Step 6: The app's matches**

`crates/tabletist-core/src/model.rs`, `SqlRun::nothing_written`:

```rust
        match self.mode {
            tabletist_db::ScriptMode::ReadOnly => true,
            tabletist_db::ScriptMode::Write | tabletist_db::ScriptMode::WriteRolledBack => {
                self.outcome.rollback_warning.is_none()
                    && matches!(
                        self.outcome.end,
                        ScriptEnd::RolledBack | ScriptEnd::Partly { committed: 0 }
                    )
            }
        }
```

`SqlTab::start_run` (6815) and the test helper at 7761. The switch keeps what it shows for a rolled-back run:

```rust
        let chosen = match mode {
            tabletist_db::ScriptMode::Write => RunMode::ReadWrite,
            tabletist_db::ScriptMode::ReadOnly | tabletist_db::ScriptMode::WriteRolledBack => {
                self.mode
            }
        };
```

```rust
        let chosen = match mode {
            tabletist_db::ScriptMode::Write => RunMode::ReadWrite,
            tabletist_db::ScriptMode::ReadOnly | tabletist_db::ScriptMode::WriteRolledBack => {
                RunMode::ReadOnly
            }
        };
```

`src/app.rs`, `send_or_ask` (8513). Only a run that commits is asked about every row:

```rust
        let wide = match mode {
            tabletist_db::ScriptMode::Write => self.wide_statements(tab, &statements),
            tabletist_db::ScriptMode::ReadOnly | tabletist_db::ScriptMode::WriteRolledBack => {
                Vec::new()
            }
        };
```

`send_run` (8683):

```rust
        let chosen = match mode {
            tabletist_db::ScriptMode::Write => RunMode::ReadWrite,
            tabletist_db::ScriptMode::ReadOnly | tabletist_db::ScriptMode::WriteRolledBack => {
                workspace
                    .sql_tab(id)
                    .map_or(RunMode::ReadOnly, |sql| workspace.run_mode(sql))
            }
        };
```

Then build the workspace: `~/.cargo/bin/cargo check --workspace --all-targets --locked`. Fix every other match the compiler names the same way: a rolled-back run is a write's transaction that never commits.

- [ ] **Step 7: Run the tests**

Run: `~/.cargo/bin/cargo test -p tabletist-db --test sqlite rolled_back_write`
Expected: PASS (2 tests).

- [ ] **Step 8: Commit**

```bash
git add crates/tabletist-db crates/tabletist-core/src/model.rs src/app.rs
git commit -m "Add a write run that is always rolled back, refused off PostgreSQL"
```

---

### Task 2: PostgreSQL runs the rolled-back write

**Files:**
- Modify: `crates/tabletist-db/src/pg/script.rs:32-45`
- Modify: `crates/tabletist-db/src/pg/script/write.rs:13-178`
- Test: `crates/tabletist-db/tests/postgres.rs`

- [ ] **Step 1: Write the failing server tests**

Append to `crates/tabletist-db/tests/postgres.rs`:

```rust
async fn rolled_back(
    connection: &Connection,
    text: &str,
) -> tabletist_db::Result<ScriptOutcome> {
    within(connection.run_script(
        &script(text),
        u32::MAX,
        ScriptMode::WriteRolledBack,
        &StopFlag::new(),
    ))
    .await
}

#[tokio::test]
async fn explain_analyze_of_a_write_is_refused_read_only_and_measured_rolled_back() {
    let Some(connection) = connect_as(Access::Writable).await else {
        return;
    };
    let admin = admin().await;
    scratch(&admin, "explain_rolled_back").await;
    admin
        .batch_execute("INSERT INTO explain_rolled_back SELECT generate_series(1, 20)")
        .await
        .unwrap();
    let text = "EXPLAIN (ANALYZE, BUFFERS) UPDATE explain_rolled_back SET n = n + 100";
    // In the read-only transaction PostgreSQL refuses it as a write.
    let refused = run(&connection, text, u32::MAX).await.unwrap();
    assert!(
        matches!(
            &refused.results[0].outcome,
            StatementOutcome::Error { error: Error::Query { code: Some(code), .. }, .. }
                if code == "25006"
        ),
        "{refused:?}"
    );
    // Rolled back, it runs and its plan reads as measured.
    let measured = rolled_back(&connection, text).await.unwrap();
    assert_eq!(measured.end, ScriptEnd::RolledBack);
    assert_eq!(measured.broken, None);
    let StatementOutcome::Rows { columns, rows, truncated, .. } = &measured.results[0].outcome
    else {
        panic!("{measured:?}");
    };
    let ResultPlan::Plan { plan, .. } =
        read_result(tabletist_db::Dialect::Postgres, columns, rows, *truncated)
    else {
        panic!("no plan in {rows:?}");
    };
    assert!(plan.analyzed());
    assert!(plan.execution_ms.is_some());
    // Nothing of it stayed.
    assert_eq!(
        counted(&admin, "SELECT count(*) FROM explain_rolled_back WHERE n > 100").await,
        0
    );
    // The session is put back: its next read-only run still refuses a write.
    assert!(is_fenced(&connection, "explain_rolled_back").await);
    admin
        .batch_execute("DROP TABLE explain_rolled_back")
        .await
        .unwrap();
}

#[tokio::test]
async fn plain_explain_of_a_write_runs_in_the_read_only_transaction() {
    let Some(connection) = connect().await else {
        return;
    };
    let plan = explained(&connection, "EXPLAIN UPDATE big SET bucket = 0").await;
    assert!(!plan.analyzed());
    assert!(!plan.nodes.is_empty());
}

#[tokio::test]
async fn a_rolled_back_write_run_is_refused_on_a_read_only_postgres_session() {
    let Some(connection) = connect().await else {
        return;
    };
    assert_eq!(
        rolled_back(&connection, "EXPLAIN (ANALYZE) UPDATE big SET bucket = 0").await,
        Err(Error::ReadOnly)
    );
}

#[tokio::test]
async fn a_rolled_back_run_that_fails_ends_rolled_back_with_its_error() {
    let Some(connection) = connect_as(Access::Writable).await else {
        return;
    };
    let outcome = rolled_back(&connection, "EXPLAIN (ANALYZE) UPDATE no_such_table SET n = 1")
        .await
        .unwrap();
    assert_eq!(outcome.end, ScriptEnd::RolledBack);
    assert!(matches!(
        outcome.results[0].outcome,
        StatementOutcome::Error { .. }
    ));
}
```

Add `ScriptEnd`, `ScriptMode`, `ScriptOutcome`, `StatementOutcome` and `StopFlag` to the file's imports where they are not there yet. The file already imports several of them further down, next to the script tests. Put the new tests beside those script tests, so they share the imports.

- [ ] **Step 2: Run them to see them fail**

Check the test servers: `ss -ltn | grep -E ':55432'`. With PostgreSQL up:

Run: `TABLETIST_TEST_PG_URL=postgres://tabletist:tabletist@127.0.0.1:55432/tabletist ~/.cargo/bin/cargo test -p tabletist-db --test postgres rolled_back`

Take the URL from `compose.yaml` if it differs. Expected: `explain_analyze_of_a_write_is_refused_read_only_and_measured_rolled_back` FAILS. With no mode on the PostgreSQL side yet, `WriteRolledBack` goes down the read-only path and gets 25006. Without a server, every test prints "skipped" and passes: say so, and go on.

- [ ] **Step 3: The read-only run hands the mode on**

`crates/tabletist-db/src/pg/script.rs`, `Conn::script`:

```rust
        let client = self.client.lock().await;
        match mode {
            ScriptMode::ReadOnly => {}
            ScriptMode::Write | ScriptMode::WriteRolledBack => {
                return write::run(&client, texts, limit as usize, mode, stop).await;
            }
        }
        let (outcome, _) = read_only(&client, texts, limit as usize, stop, None, None).await?;
        Ok(outcome)
```

Update the file's header comment: "`write` is the run that commits, or that is always rolled back".

- [ ] **Step 4: The write run commits only in `Write`**

`crates/tabletist-db/src/pg/script/write.rs`:
- `run` takes `mode: ScriptMode` after `limit`. Its doc: "See [`crate::Connection::run_script`], for [`ScriptMode::Write`] and [`ScriptMode::WriteRolledBack`]."
- Inside `run`, drop `let mode = ScriptMode::Write;`, and pass `mode` to `statements(…)`.
- `cannot_start(ScriptMode::Write, …)` becomes `cannot_start(mode, …)`.
- `close(client, tx, stop, outcome)` becomes `close(client, tx, stop, outcome, mode)`.

`close`:

```rust
/// Ends the run: commits when the mode commits (`Write`), every statement
/// succeeded, the transaction is still the script's own and no stop came,
/// and rolls back otherwise; then puts the session back. A
/// `WriteRolledBack` run always rolls back.
///
/// `Err` is a run whose end is not known, or a script that left its
/// transaction. Either closes the session (they count as a lost
/// connection).
async fn close(
    client: &tokio_postgres::Client,
    tx: Tx,
    stop: &StopFlag,
    mut outcome: ScriptOutcome,
    mode: ScriptMode,
) -> Result<ScriptOutcome> {
    let commits = match mode {
        ScriptMode::Write => true,
        ScriptMode::WriteRolledBack => false,
        // `Conn::script` runs a read-only run elsewhere.
        ScriptMode::ReadOnly => false,
    };
    // A run that will not commit runs nothing more of the script: the
    // backend is told to stop repeating its cancel before the check, which
    // one that is on its way can still land on.
    let committing = commits && tx == Tx::Open && outcome.succeeded() && !stop.is_stopped();
    if !committing {
        stop.finish();
    }
    let tx = match tx {
        Tx::Open => confirm(client).await,
        known => Ok(known),
    };
    stop.finish();
    let stopped = stop.is_stopped();
    let commit = committing && matches!(tx, Ok(Tx::Open)) && !stopped;
    if commit {
        // … the COMMIT match, unchanged
    } else if outcome.succeeded() {
        match tx {
            // Stopped after the last statement.
            _ if stopped => outcome.stopped = true,
            // Every statement ran, and still the transaction failed: said
            // rather than a run that ends rolled back without a word. A run
            // that never commits has nothing to say of it.
            Ok(Tx::Aborted) if commits => {
                outcome.end = ScriptEnd::CommitFailed {
                    error: Error::query("the transaction failed before it could be committed"),
                    committed: 0,
                };
            }
            _ => {}
        }
    }
    // … the rollback and put-back, unchanged, with
    // `cleanup_failed(ScriptMode::Write, &error)` changed to
    // `cleanup_failed(mode, &error)`.
}
```

Keep the existing comments that are not shown above. The session is put back after a rolled-back run too: a rollback does not release session advisory locks, close cursors held `WITH HOLD`, or `UNLISTEN`.

Any other caller of `write::run`, such as a test in `write.rs`, passes `ScriptMode::Write`.

- [ ] **Step 5: Run the tests**

Run: `~/.cargo/bin/cargo test -p tabletist-db --lib pg::` (the unit tests, no server needed), then the command from Step 2.
Expected: PASS, or "skipped" without a server.

- [ ] **Step 6: Commit**

```bash
git add crates/tabletist-db
git commit -m "Run a rolled-back write on PostgreSQL, putting the session back after"
```

---

### Task 3: The Explain statement

**Files:**
- Create: `crates/tabletist-db/src/plan/explain.rs`
- Modify: `crates/tabletist-db/src/plan.rs:6-9`

- [ ] **Step 1: Write the failing tests**

Create `crates/tabletist-db/src/plan/explain.rs` with its tests first:

```rust
//! The statement the Explain button sends: the one at the caret, wrapped
//! in PostgreSQL's `EXPLAIN`, and where an error PostgreSQL places in what
//! was sent falls in the statement the editor holds.

use crate::Dialect;
use crate::sql::{Statement, words};

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::sql::{statement_at, statements};

    fn at(text: &str, cursor: usize) -> Statement {
        let all = statements(Dialect::Postgres, text);
        statement_at(&all, cursor).cloned().unwrap()
    }

    #[test]
    fn each_mode_wraps_the_statement_in_its_own_words() {
        let statement = at("SELECT 1;\nSELECT title\n  FROM books;", 12);
        let analyze = explained(Dialect::Postgres, &statement, Explain::Analyze).unwrap();
        assert_eq!(
            analyze.text,
            "EXPLAIN (ANALYZE, BUFFERS) SELECT title\n  FROM books"
        );
        // Its place in the editor stays the statement's.
        assert_eq!(analyze.first_line, statement.first_line);
        assert_eq!(analyze.range, statement.range);
        let estimate = explained(Dialect::Postgres, &statement, Explain::Estimate).unwrap();
        assert_eq!(estimate.text, "EXPLAIN SELECT title\n  FROM books");
    }

    #[test]
    fn only_postgres_is_explained() {
        let statement = at("SELECT 1", 0);
        for dialect in [
            Dialect::MySql,
            Dialect::Sqlite,
            Dialect::BigQuery,
            Dialect::DuckDb,
        ] {
            assert_eq!(explained(dialect, &statement, Explain::Analyze), None);
        }
    }

    #[test]
    fn a_position_in_what_was_sent_is_one_in_the_statement() {
        let prefix = "EXPLAIN (ANALYZE, BUFFERS) ".chars().count();
        // The statement's first character.
        assert_eq!(
            Explain::Analyze.in_statement(Dialect::Postgres, prefix + 1),
            Some(1)
        );
        assert_eq!(
            Explain::Estimate.in_statement(Dialect::Postgres, "EXPLAIN ".len() + 7),
            Some(7)
        );
        // Inside the words put before it: none of the statement's.
        assert_eq!(Explain::Analyze.in_statement(Dialect::Postgres, 3), None);
        assert_eq!(Explain::Analyze.in_statement(Dialect::Postgres, prefix), None);
    }

    #[test]
    fn an_explain_is_known_by_its_first_word() {
        for text in [
            "EXPLAIN SELECT 1",
            "explain analyze select 1",
            "-- why\nEXPLAIN (FORMAT JSON) SELECT 1",
        ] {
            assert!(is_explain(Dialect::Postgres, text), "{text}");
        }
        for text in ["SELECT 'EXPLAIN'", "WITH x AS (SELECT 1) SELECT * FROM x", ""] {
            assert!(!is_explain(Dialect::Postgres, text), "{text}");
        }
    }
}
```

In `crates/tabletist-db/src/plan.rs`, after `mod json;`:

```rust
mod explain;
```

and after the `use` line:

```rust
pub use explain::{Explain, explained, is_explain};
```

- [ ] **Step 2: Run them to see them fail**

Run: `~/.cargo/bin/cargo test -p tabletist-db --lib plan::explain`
Expected: FAIL to compile: `explained`, `Explain` and `is_explain` are not defined.

- [ ] **Step 3: Write the module**

Above the tests in `explain.rs`:

```rust
/// What the Explain button asks the database for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Explain {
    /// `EXPLAIN (ANALYZE, BUFFERS)`: the statement runs, and the plan says
    /// what each step took. The boards' face, so the first pick.
    #[default]
    Analyze,
    /// `EXPLAIN`: the planner's estimates. Nothing runs.
    Estimate,
}

impl Explain {
    /// The words put before the statement on `dialect`, or `None` where
    /// the button explains nothing: every engine but PostgreSQL, whose
    /// plans the plan view reads. Text, never `FORMAT JSON`: Raw shows
    /// PostgreSQL's own words (the spec's Decision 7).
    pub fn prefix(self, dialect: Dialect) -> Option<&'static str> {
        match dialect {
            Dialect::Postgres => Some(match self {
                Self::Analyze => "EXPLAIN (ANALYZE, BUFFERS) ",
                Self::Estimate => "EXPLAIN ",
            }),
            Dialect::MySql | Dialect::Sqlite | Dialect::BigQuery | Dialect::DuckDb => None,
        }
    }

    /// A 1-based character position PostgreSQL gave in the text sent, as
    /// one in the statement the editor holds. `None` inside the words put
    /// before it, and on an engine the button does not explain.
    pub fn in_statement(self, dialect: Dialect, position: usize) -> Option<usize> {
        let before = self.prefix(dialect)?.chars().count();
        position.checked_sub(before).filter(|position| *position >= 1)
    }
}

/// `statement` wrapped as `how` asks, on `dialect`: the text sent, with
/// the statement's place in the editor (its range and lines) kept. `None`
/// where the button explains nothing.
pub fn explained(dialect: Dialect, statement: &Statement, how: Explain) -> Option<Statement> {
    let prefix = how.prefix(dialect)?;
    Some(Statement {
        text: format!("{prefix}{}", statement.text),
        ..statement.clone()
    })
}

/// Whether `text` is an `EXPLAIN` already, by its first word: a courtesy
/// that keeps the button from sending `EXPLAIN EXPLAIN …`, never a
/// protection. What writes is the server's to say.
pub fn is_explain(dialect: Dialect, text: &str) -> bool {
    words(dialect, text)
        .first()
        .is_some_and(|word| word == "EXPLAIN")
}
```

If `Statement` does not derive `PartialEq` (the test compares `Option<Statement>`), compare `.is_none()` in `only_postgres_is_explained` instead.

- [ ] **Step 4: Run the tests**

Run: `~/.cargo/bin/cargo test -p tabletist-db --lib plan::explain`
Expected: PASS (4 tests).

- [ ] **Step 5: Commit**

```bash
git add crates/tabletist-db/src/plan.rs crates/tabletist-db/src/plan/explain.rs
git commit -m "Wrap the statement at the caret in PostgreSQL's EXPLAIN"
```

---

### Task 4: Check step 1 and open its PR

- [ ] **Step 1: Format, lint, test**

Run, one after another:
- `~/.cargo/bin/cargo fmt --all -- --check`
- `~/.cargo/bin/cargo clippy --workspace --all-targets --locked -- -D warnings`
- `~/.cargo/bin/cargo test --workspace --locked --no-fail-fast`

Expected: all pass. The local Redis is Valkey, so `redis.rs`'s probe test fails here: that failure alone is not this run's. Fix anything else that fails, and never loosen a test.

- [ ] **Step 2: The server tests**

If `ss -ltn` shows 55432, run Task 2's tests with the URL, and say they ran. CI runs `tests/postgres.rs` already.

- [ ] **Step 3: Push and open the PR**

```bash
git push -u origin HEAD
gh pr create --title "Explain plan tree, run 2 step 1: a write run that is always rolled back" --body-file <(printf '%s\n' "Run 2 of #341, step 1 of 3." "" "- ScriptMode::WriteRolledBack: one read-write transaction, always rolled back, then the session put back. PostgreSQL only; every other session answers Unsupported with nothing sent, and a read-only session ReadOnly." "- plan::explain: the statement at the caret wrapped in EXPLAIN (ANALYZE, BUFFERS) or EXPLAIN, and an error position mapped back into it." "" "Nothing in the app calls them yet: step 2 adds the Explain button.")
```

Stop. Step 2 starts from `main` once this PR is merged.

---

# Step 2: the button, its menu and its keys

### Task 5: A run knows the statement it explains

**Files:**
- Modify: `crates/tabletist-core/src/model.rs`: `SqlRun` (6315), `SqlRun::new` (6341), `RunInFlight` (6466), `SqlTab` (6668), `SqlTab::new`, `finish_run`, `cut_statement`, `timed_out_run`, `Workspace::sql_writes` (7187)
- Test: `crates/tabletist-core/src/model.rs` (its `tests` module)

- [ ] **Step 1: Write the failing tests**

In `model.rs`'s `tests` module:

```rust
    /// A tab of PostgreSQL text whose run of the statement at line 2
    /// explained it as `how` and came back with `outcomes`.
    fn explained_run(
        how: tabletist_db::plan::Explain,
        outcomes: Vec<tabletist_db::StatementOutcome>,
        cancel: Option<crate::backend::CancelReason>,
    ) -> SqlTab {
        use tabletist_db::Dialect::Postgres;
        let text = "SELECT 1;\nSELECT nme FROM books;";
        let mut sql = SqlTab::new(TabId(1), 1, 1_000, Some(Duration::from_secs(30)));
        sql.text = text.into();
        sql.cursor = text.len();
        let all = tabletist_db::sql::statements(Postgres, text);
        let statement = tabletist_db::sql::statement_at(&all, sql.cursor)
            .cloned()
            .unwrap();
        let sent = tabletist_db::plan::explained(Postgres, &statement, how).unwrap();
        let request = crate::backend::RequestId(9);
        let _ = sql.start_explain(
            request,
            sent,
            Explained { how, statement },
            (tabletist_db::ScriptMode::ReadOnly, RunMode::ReadOnly),
            RunCaps { limit: u32::MAX, timeout: Some(Duration::from_secs(30)) },
            Some(RanOn(here())),
        );
        let outcome = crate::fixtures::script_outcome(outcomes);
        assert!(sql.finish_run(request, Ok(outcome), cancel, Postgres));
        sql
    }

    #[test]
    fn an_explains_error_marks_the_statement_in_the_editor() {
        use tabletist_db::plan::Explain;
        // PostgreSQL counts in what was sent: "nme" is 8 characters into
        // the statement, after the 27 of "EXPLAIN (ANALYZE, BUFFERS) ".
        let error = crate::fixtures::error_outcome("column \"nme\" does not exist", Some(27 + 8));
        let sql = explained_run(Explain::Analyze, vec![error], None);
        assert_eq!(sql.last_run().unwrap().error_mark, Some((2, Some(8))));
        // One inside the words put before it marks the statement's line.
        let early = crate::fixtures::error_outcome("syntax error", Some(3));
        let sql = explained_run(Explain::Estimate, vec![early], None);
        assert_eq!(sql.last_run().unwrap().error_mark, Some((2, None)));
    }

    #[test]
    fn an_explain_run_is_offered_neither_show_all_nor_run_without_timeout() {
        use tabletist_db::plan::Explain;
        let cut = crate::fixtures::cut_outcome(3);
        let sql = explained_run(Explain::Estimate, vec![cut], None);
        assert_eq!(sql.cut_statement(&here()), None);
        let timeout = Some(crate::backend::CancelReason::Timeout(Duration::from_secs(30)));
        let sql = explained_run(Explain::Analyze, vec![tabletist_db::StatementOutcome::Cancelled], timeout);
        assert!(sql.timed_out_run(&here()).is_none());
    }

    #[test]
    fn a_run_says_what_it_explained() {
        use tabletist_db::plan::Explain;
        let sql = explained_run(Explain::Analyze, vec![crate::fixtures::rows_outcome(1)], None);
        let run = sql.last_run().unwrap();
        assert_eq!(run.explain.as_ref().map(|explained| explained.how), Some(Explain::Analyze));
        assert_eq!(run.statements[0].text, "EXPLAIN (ANALYZE, BUFFERS) SELECT nme FROM books");
    }

    #[test]
    fn only_postgres_explains() {
        let mut workspace = crate::fixtures::workspace();
        for driver in [
            tabletist_db::Driver::Postgres,
            tabletist_db::Driver::MySql,
            tabletist_db::Driver::Sqlite,
            tabletist_db::Driver::BigQuery,
            tabletist_db::Driver::Redis,
            tabletist_db::Driver::Files,
        ] {
            workspace.driver = driver;
            assert_eq!(workspace.explains(), driver == tabletist_db::Driver::Postgres);
        }
    }
```

Use the test module's existing helpers. `here()` is the spec used by the `RanOn` tests near line 7755. `CancelReason::Timeout`'s payload is whatever the enum holds: copy it from a timeout test in the module. For `crate::fixtures::workspace()`, use the module's existing way of building a `Workspace`; `grep -n "fn workspace" crates/tabletist-core/src/fixtures.rs crates/tabletist-core/src/model.rs` finds it.

- [ ] **Step 2: Run them to see them fail**

Run: `~/.cargo/bin/cargo test -p tabletist-core --lib -- model::tests::explain model::tests::a_run_says model::tests::only_postgres`
Expected: FAIL to compile: no `Explained`, `start_explain`, `explain` or `explains`.

- [ ] **Step 3: The types and fields**

Above `RunInFlight` in `model.rs`:

```rust
/// What a run from the Explain button explains: the mode, and the
/// statement as the editor holds it. The run's own statement is the one
/// sent, wrapped in `EXPLAIN`.
#[derive(Debug, Clone, PartialEq)]
pub struct Explained {
    pub how: tabletist_db::plan::Explain,
    pub statement: tabletist_db::sql::Statement,
}

/// The Explain button's menu or its question, open over a SQL editor:
/// what its footer and the terminal's mode line say meanwhile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExplainOpen {
    /// The menu of the two modes.
    Menu,
}
```

`RunInFlight` gains:

```rust
    /// What a run from the Explain button explains; `None` for any other.
    pub explain: Option<Explained>,
```

`SqlRun` gains the same field with the doc "What the run explained, for a run from the Explain button." `SqlTab` gains:

```rust
    /// The Explain button's menu or question, while one is open over this
    /// editor. The app sets it with the dialog and clears it with it.
    pub explain_open: Option<ExplainOpen>,
```

Set `explain_open: None` in `SqlTab::new`, and `explain: None` in `start_run_with`'s `RunInFlight`. Find every other literal: `grep -n "RunInFlight {\|SqlRun {" -r crates src`. Add `explain: None` to each, including the test at `model.rs:7935`.

- [ ] **Step 4: `start_explain`, and the run takes it over**

After `start_run_with`:

```rust
    /// [`Self::start_run_with`] for a run from the Explain button: `sent`,
    /// the statement wrapped in `EXPLAIN`, explaining `explained`.
    #[must_use]
    pub fn start_explain(
        &mut self,
        request: RequestId,
        sent: tabletist_db::sql::Statement,
        explained: Explained,
        (mode, chosen): (tabletist_db::ScriptMode, RunMode),
        caps: RunCaps,
        on: Option<RanOn>,
    ) -> Option<RequestId> {
        let superseded = self.start_run_with(request, vec![sent], (mode, chosen), caps, on);
        if let Some(run) = &mut self.in_flight {
            run.explain = Some(explained);
        }
        superseded
    }
```

In `finish_run`, the tuple handed to `SqlRun::new` gains `run.explain`:

```rust
        let ran = in_flight
            .map(|run| (run.statements, run.mode, run.chosen, run.caps, run.on, run.explain))
            .unwrap_or_default();
```

`SqlRun::new`'s first parameter becomes the six-part tuple, with `explain: Option<Explained>` last. Its error mark reads in the editor's statement for an explain:

```rust
        let error_mark = statements
            .iter()
            .zip(&outcome.results)
            .find_map(|(statement, result)| {
                let tabletist_db::StatementOutcome::Error { position, .. } = &result.outcome else {
                    return None;
                };
                // An explain's position is counted in what was sent: the
                // editor's statement under the words put before it.
                let (statement, position) = match &explain {
                    Some(explained) => (
                        &explained.statement,
                        position.and_then(|at| explained.how.in_statement(dialect, at)),
                    ),
                    None => (statement, *position),
                };
                Some(match position {
                    Some(position) => {
                        let (line, column) = statement.line_col(position);
                        (line, Some(column))
                    }
                    None => (statement.first_line, None),
                })
            });
```

and the struct literal gains `explain`.

- [ ] **Step 5: No Show all, no Run without timeout**

At the top of `cut_statement`'s chain, and of `timed_out_run`'s:

```rust
            // A run from the Explain button is sent again by the button.
            .filter(|run| run.explain.is_none())
```

Add it after the `self.last_run()` call in each, and extend each doc comment: "Never for a run from the Explain button: sent again under the tab's switch, an Explain analyze of a write would commit."

- [ ] **Step 6: `Workspace::explains`**

After `sql_writes`:

```rust
    /// Whether the SQL editors of this workspace have the Explain button:
    /// PostgreSQL's plans are the ones the plan view reads. MySQL and
    /// SQLite plans are later issues.
    pub fn explains(&self) -> bool {
        match self.driver {
            tabletist_db::Driver::Postgres => true,
            tabletist_db::Driver::MySql
            | tabletist_db::Driver::Sqlite
            | tabletist_db::Driver::BigQuery
            | tabletist_db::Driver::Redis
            | tabletist_db::Driver::Files => false,
        }
    }
```

- [ ] **Step 7: Run the tests**

Run: `~/.cargo/bin/cargo test -p tabletist-core --lib model::`
Expected: PASS.

- [ ] **Step 8: Commit**

```bash
git add crates/tabletist-core/src/model.rs
git commit -m "Keep what a run from the Explain button explains"
```

---

### Task 6: The Explain commands and the menu's keys

**Files:**
- Modify: `crates/tabletist-core/src/keymap.rs`: `When` (240-300), `Command` (near 740 and 789), `info` (1295-1296, 1361), the SQL editor's bindings (2788-2799), the prompts' bindings (after 3034), and the tests at 5686-5733 and 6286-6292
- Modify: `src/ui/keyboard_tests.rs:115`, `:248`, `:404-405`

- [ ] **Step 1: Write the failing tests**

In `keymap.rs`'s tests, next to the Explain assertions at 5686 and 5733:

```rust
    #[test]
    fn explain_and_its_menu_have_their_keys() {
        assert!(Command::Explain.info().built);
        assert!(Command::ExplainAnalyze.info().built);
        assert_eq!(mac(Command::Explain), "⌘E");
        assert_eq!(mac(Command::ExplainAnalyze), "⌥⌘E");
        assert_eq!(omarchy(Command::Explain), "ctrl+e");
        assert_eq!(omarchy(Command::OpenExplainMenu), "ctrl+shift+e");
        assert_eq!(omarchy(Command::MoveInExplainMenu), "j/k");
        assert_eq!(omarchy(Command::PickExplain), "enter");
        assert_eq!(omarchy(Command::CloseExplainMenu), "esc");
        assert_eq!(mac(Command::PickExplain), "↩");
    }
```

`mac` and `omarchy` are the helpers the tests at 5686 and 5733 use. If `mac(Command::PickExplain)` writes Return differently, copy the spelling another Enter binding's test asserts.

At 6286, Explain is built now. Assert the same of a command that is still reserved and has a Mac chord, `ReopenClosedTab` (⇧⌘T):

```rust
        // Not built yet: Reopen closed tabs has a chord on the Mac and
        // shows none.
        assert!(!Command::ReopenClosedTab.info().built);
        assert!(
            keymap
                .of(Command::ReopenClosedTab)
                .any(|binding| !binding.mac.chords.is_empty())
        );
        assert_eq!(keymap.menu_key(Command::ReopenClosedTab, Layout::Mac), None);
```

In `src/ui/keyboard_tests.rs`, the rows lose "not built yet":
- 115: `"Explain analyze, Editor, Option Command E"`
- 248: `"Explain analyze, Editor, not set, changed"`
- 404–405: `"Explain analyze, Editor, Option Command E"` and `"Explain, Editor, Command E"`.

- [ ] **Step 2: Run them to see them fail**

Run: `~/.cargo/bin/cargo test -p tabletist-core --lib keymap::tests::explain_and_its_menu`
Expected: FAIL to compile: no `OpenExplainMenu`.

- [ ] **Step 3: The commands**

`When`, after `CopyAs`:

```rust
    /// The Explain button's menu is open: its keys move, pick and close.
    ExplainMenu,
```

`Command`, after `ExplainAnalyze = "explain_analyze",`:

```rust
    OpenExplainMenu = "open_explain_menu",
```

and after `CancelEveryRow = "cancel_every_row",`:

```rust
    MoveInExplainMenu = "move_in_explain_menu",
    PickExplain = "pick_explain",
    CloseExplainMenu = "close_explain_menu",
```

`info`. Explain and Explain analyze lose `.reserved()`:

```rust
            C::Explain => info(msgid("Explain"), "Explain", Sql),
            C::ExplainAnalyze => info(msgid("Explain analyze"), "Explain analyze", Sql),
            C::OpenExplainMenu => info(msgid("Open the Explain menu"), "Explain", Sql),
```

Next to `CancelEveryRow`'s:

```rust
            C::MoveInExplainMenu => info(msgid("Move in the Explain menu"), "", Prompts),
            C::PickExplain => info(msgid("Run the highlighted Explain mode"), "", Prompts),
            C::CloseExplainMenu => info(msgid("Close the Explain menu"), "", Prompts),
```

The second argument of `info` is the help's group of keys. Use the one Explain has (`"Explain"`), and `""` for the prompts, as their neighbours do.

- [ ] **Step 4: The bindings**

After `ExplainAnalyze`'s binding (2799):

```rust
        // The menu of the two modes. macOS opens it from its ▾ alone.
        bind(
            C::OpenExplainMenu,
            SQL_EDITOR,
            NONE,
            keys(&[k("ctrl+shift+e")]),
        ),
```

After the `EveryRow` bindings:

```rust
        // The Explain menu: the boards' `j/k move · enter pick · esc close`.
        bind(
            C::MoveInExplainMenu,
            PROMPT,
            keys(&[k("up"), k("down")]),
            keys(&[k("j"), k("k"), k("up"), k("down")]).shown("j/k"),
        )
        .when(When::ExplainMenu),
        bind(
            C::PickExplain,
            PROMPT,
            keys(&[k("enter")]),
            keys(&[k("enter")]),
        )
        .when(When::ExplainMenu),
        bind(
            C::CloseExplainMenu,
            PROMPT,
            keys(&[k("esc")]),
            keys(&[k("esc")]),
        )
        .when(When::ExplainMenu),
```

Build: `~/.cargo/bin/cargo check -p tabletist-core`. Add `When::ExplainMenu` to every match the compiler names, as `When::CopyAs` is handled in each.

- [ ] **Step 5: Run the tests**

Run: `~/.cargo/bin/cargo test -p tabletist-core --lib keymap` then `~/.cargo/bin/cargo test --lib ui::keyboard_tests`
Expected: PASS, the conflict tests included. If a conflict test names `ctrl+shift+e`, read what holds it. The spec says it is free, so a clash means the keymap changed since: stop and ask.

- [ ] **Step 6: Commit**

```bash
git add crates/tabletist-core/src/keymap.rs src/ui/keyboard_tests.rs
git commit -m "Build Explain's commands, with the Explain menu's keys"
```

---

### Task 7: The app runs Explain

**Files:**
- Modify: `crates/tabletist-core/src/model.rs`: `Action` (after `RunSql` at 1063), `Dialog` (after `CopyAs`), `ExplainMenu`
- Modify: `src/app.rs`: the `App` struct (near `said` at 218) and its init (522), `apply` (near `Action::RunSql` at 2704 and `Action::CloseDialog` at 3600), `send_run` (8664)
- Test: `src/app.rs` (its tests, next to `a_late_answer_for_a_replaced_run_is_dropped` at 16037)

- [ ] **Step 1: Write the failing tests**

In `src/app.rs`'s tests, next to the SQL run tests (they use `new_sql`, `type_sql`, `sql` and `last_sent`):

```rust
    /// A SQL editor on PostgreSQL with `text` typed, its cursor at `cursor`.
    fn postgres_sql(harness: &mut Harness, text: &str, cursor: usize) -> (ConnTabId, TabId) {
        let (tab, id) = new_sql(harness);
        harness.app.workspace_mut(tab).unwrap().driver = Driver::Postgres;
        type_sql(harness, tab, id, text, cursor);
        (tab, id)
    }

    fn explain(harness: &mut Harness, tab: ConnTabId, id: TabId, how: Option<Explain>) {
        harness.app.apply(Action::Explain { tab, sql_tab: id, how });
    }

    /// The newest run's statements' texts, its mode and its limit.
    fn sent_run(harness: &Harness) -> (Vec<String>, tabletist_db::ScriptMode, u32) {
        match last_sent(&harness.app) {
            Command::RunSql { statements, mode, limit, .. } => (
                statements.iter().map(|statement| statement.text.clone()).collect(),
                *mode,
                *limit,
            ),
            other => panic!("expected RunSql, got {other:?}"),
        }
    }

    #[test]
    fn explain_sends_the_statement_at_the_caret_in_the_mode_picked_last() {
        let mut harness = Harness::new();
        let (tab, id) = postgres_sql(&mut harness, "SELECT 1;\nSELECT 2;", 12);
        explain(&mut harness, tab, id, None);
        // Explain analyze at first, read-only, with no row limit.
        assert_eq!(
            sent_run(&harness),
            (
                vec!["EXPLAIN (ANALYZE, BUFFERS) SELECT 2".to_owned()],
                tabletist_db::ScriptMode::ReadOnly,
                u32::MAX
            )
        );
        harness.answer_sql(Ok(script_outcome(vec![rows_outcome(1)])), None);
        // A pick in the menu runs that mode, and ⌘E repeats it.
        harness.app.apply(Action::OpenExplainMenu { tab, sql_tab: id });
        harness.app.apply(Action::PickExplain(Explain::Estimate));
        assert_eq!(sent_run(&harness).0, ["EXPLAIN SELECT 2"]);
        assert!(harness.app.dialog.is_none(), "the pick closes the menu");
        harness.answer_sql(Ok(script_outcome(vec![rows_outcome(1)])), None);
        explain(&mut harness, tab, id, None);
        assert_eq!(sent_run(&harness).0, ["EXPLAIN SELECT 2"]);
        harness.answer_sql(Ok(script_outcome(vec![rows_outcome(1)])), None);
        // ⌥⌘E is Explain analyze whatever was picked, and keeps the pick.
        explain(&mut harness, tab, id, Some(Explain::Analyze));
        assert_eq!(sent_run(&harness).0, ["EXPLAIN (ANALYZE, BUFFERS) SELECT 2"]);
        assert_eq!(harness.app.explain, Explain::Estimate);
    }

    #[test]
    fn explain_runs_read_only_in_a_read_write_tab_with_the_tabs_timeout() {
        let mut harness = Harness::new();
        let tab = harness.connect_fake_as(false);
        harness.app.workspace_mut(tab).unwrap().driver = Driver::Postgres;
        harness.app.apply(Action::NewSqlTab(tab));
        let id = harness.app.workspace(tab).unwrap().active_tab.unwrap();
        type_sql(&mut harness, tab, id, "UPDATE users SET name = 'x'", 0);
        harness.app.apply(Action::SetSqlMode { tab, sql_tab: id, mode: RunMode::ReadWrite });
        explain(&mut harness, tab, id, None);
        let Command::RunSql { mode, timeout, .. } = last_sent(&harness.app) else {
            panic!("expected RunSql");
        };
        assert_eq!(*mode, tabletist_db::ScriptMode::ReadOnly);
        assert_eq!(*timeout, sql(&harness, tab, id).timeout);
    }

    #[test]
    fn explain_sends_nothing_off_postgres_or_for_an_explain() {
        let mut harness = Harness::new();
        // The fixture connection is SQLite.
        let (tab, id) = new_sql(&mut harness);
        type_sql(&mut harness, tab, id, "SELECT 1", 0);
        let sent = harness.app.backend.sent.len();
        explain(&mut harness, tab, id, None);
        assert_eq!(runs_since(&harness, sent), 0);
        let (tab, id) = postgres_sql(&mut harness, "explain analyze SELECT 1", 0);
        let sent = harness.app.backend.sent.len();
        explain(&mut harness, tab, id, None);
        assert_eq!(runs_since(&harness, sent), 0);
        assert_eq!(
            harness.app.said.as_deref(),
            Some("This statement is already an EXPLAIN: run it with Run")
        );
    }

    #[test]
    fn the_explain_menu_moves_and_closes() {
        let mut harness = Harness::new();
        let (tab, id) = postgres_sql(&mut harness, "SELECT 1", 0);
        harness.app.apply(Action::OpenExplainMenu { tab, sql_tab: id });
        let lit = |harness: &Harness| match &harness.app.dialog {
            Some(Dialog::ExplainMenu(menu)) => Some(menu.lit),
            _ => None,
        };
        // The keys start on the mode in use.
        assert_eq!(lit(&harness), Some(0));
        assert_eq!(sql(&harness, tab, id).explain_open, Some(ExplainOpen::Menu));
        harness.app.apply(Action::MoveInExplainMenu(1));
        harness.app.apply(Action::MoveInExplainMenu(1));
        assert_eq!(lit(&harness), Some(1), "two rows");
        harness.app.apply(Action::CloseDialog);
        assert_eq!(lit(&harness), None);
        assert_eq!(sql(&harness, tab, id).explain_open, None);
    }
```

Import `tabletist_db::plan::Explain`, `crate::model::ExplainOpen`, `RunMode` and `tabletist_db::Driver` in the tests module where they are not imported yet.

- [ ] **Step 2: Run them to see them fail**

Run: `~/.cargo/bin/cargo test --lib -- app::tests::explain app::tests::the_explain_menu`
Expected: FAIL to compile: no `Action::Explain`.

- [ ] **Step 3: The actions, the dialog and the pick**

`model.rs`, after `RunSql` in `Action`:

```rust
    /// Explain the statement at the editor's caret: as `how` says (⌥⌘E is
    /// always `Analyze`), or in the mode picked last (⌘E, the button's face).
    Explain {
        tab: ConnTabId,
        sql_tab: TabId,
        how: Option<tabletist_db::plan::Explain>,
    },
    /// Open the Explain button's menu: its ▾, `ctrl+shift+e`.
    OpenExplainMenu {
        tab: ConnTabId,
        sql_tab: TabId,
    },
    /// Move the menu's keys by this many rows.
    MoveInExplainMenu(isize),
    /// Pick a mode in the menu: it closes, the mode is the face's from now
    /// on, and it runs.
    PickExplain(tabletist_db::plan::Explain),
```

`Dialog`, after `CopyAs`:

```rust
    /// The Explain button's menu of its two modes.
    ExplainMenu(Box<ExplainMenu>),
```

Beside `CopyAsMenu`:

```rust
/// The Explain button's menu, open over a SQL editor.
#[derive(Debug)]
pub struct ExplainMenu {
    pub tab: ConnTabId,
    pub id: TabId,
    /// The row the keyboard is on, of [`ExplainMenu::ROWS`].
    pub lit: usize,
}

impl ExplainMenu {
    /// The menu's rows, in the boards' order.
    pub const ROWS: [tabletist_db::plan::Explain; 2] = [
        tabletist_db::plan::Explain::Analyze,
        tabletist_db::plan::Explain::Estimate,
    ];
}
```

`src/app.rs`, the `App` struct, after `said`:

```rust
    /// The Explain mode picked last in the Explain button's menu: what the
    /// face names and ⌘E runs, in every editor, until the app quits.
    pub explain: tabletist_db::plan::Explain,
```

Initialise it (522) with `explain: tabletist_db::plan::Explain::default(),`.

- [ ] **Step 4: `send_run_as`**

Rename `send_run`'s body into `send_run_as`, which takes one more parameter. `send_run` calls it with `None`:

```rust
    /// Sends `statements` to the editor's session as its run, in a
    /// transaction of `mode`, with `caps`.
    fn send_run(
        &mut self,
        tab: ConnTabId,
        id: TabId,
        statements: Vec<tabletist_db::sql::Statement>,
        mode: tabletist_db::ScriptMode,
        caps: crate::model::RunCaps,
    ) {
        self.send_run_as(tab, id, statements, mode, caps, None);
    }

    /// [`Self::send_run`], explaining `explained` where it is given: then
    /// `statements` is the one statement sent, wrapped in `EXPLAIN`.
    fn send_run_as(
        &mut self,
        tab: ConnTabId,
        id: TabId,
        statements: Vec<tabletist_db::sql::Statement>,
        mode: tabletist_db::ScriptMode,
        caps: crate::model::RunCaps,
        explained: Option<crate::model::Explained>,
    ) {
        // … send_run's body as it was, with the start of the run changed to:
        let superseded = match explained {
            Some(explained) => match statements.first().cloned() {
                Some(sent) => sql.start_explain(request, sent, explained, (mode, chosen), caps, on),
                None => return,
            },
            None => sql.start_run_with(request, statements.clone(), (mode, chosen), caps, on),
        };
        // … the cancel and `Command::RunSql`, unchanged
    }
```

- [ ] **Step 5: Explain**

After `run_sql`:

```rust
    /// Explains the statement at the editor's caret as `how` asks, or in
    /// the mode picked last. Only on PostgreSQL, whose plans the plan view
    /// reads, and only what Run would send now: a connected session, no
    /// read-write run in flight, no question open. Explain analyze runs
    /// it read-only whatever the tab's switch says. PostgreSQL refuses a
    /// write there (SQLSTATE 25006), and the app asks before running it
    /// again (step 3). Plain Explain never runs it. Neither takes a row
    /// limit; both keep the tab's timeout.
    fn explain_statement(
        &mut self,
        tab: ConnTabId,
        id: TabId,
        how: Option<tabletist_db::plan::Explain>,
    ) {
        let how = how.unwrap_or(self.explain);
        let Some(workspace) = self.workspace(tab) else {
            return;
        };
        if !workspace.takes_commands() || !workspace.explains() || self.dialog.is_some() {
            return;
        }
        let Some(dialect) = workspace.driver.dialect() else {
            return;
        };
        let Some(sql) = workspace.sql_tab(id) else {
            return;
        };
        if sql.is_writing() {
            return;
        }
        // The statement at the caret, as Run picks it: a selection and the
        // whole-tab setting are Run's, and Explain explains one statement.
        let statements = tabletist_db::sql::statements(dialect, &sql.text);
        let Some(statement) = tabletist_db::sql::statement_at(&statements, sql.cursor).cloned()
        else {
            return;
        };
        if tabletist_db::plan::is_explain(dialect, &statement.text) {
            let said = gettext(self.locale, "This statement is already an EXPLAIN: run it with Run");
            self.said = Some(said.into_owned());
            return;
        }
        let Some(sent) = tabletist_db::plan::explained(dialect, &statement, how) else {
            return;
        };
        let caps = crate::model::RunCaps {
            limit: u32::MAX,
            timeout: sql.timeout,
        };
        let explained = crate::model::Explained { how, statement };
        let mode = tabletist_db::ScriptMode::ReadOnly;
        self.send_run_as(tab, id, vec![sent], mode, caps, Some(explained));
    }
```

`gettext` is `crate::i18n::gettext`, already imported in `app.rs` if `copy_said` uses it. Otherwise import it.

- [ ] **Step 6: The menu**

```rust
    /// Opens the Explain button's menu over the editor, its keys on the
    /// mode in use. Not while another dialog is open, nor off PostgreSQL.
    fn open_explain_menu(&mut self, tab: ConnTabId, id: TabId) {
        if self.dialog.is_some() {
            return;
        }
        let lit = crate::model::ExplainMenu::ROWS
            .iter()
            .position(|how| *how == self.explain)
            .unwrap_or(0);
        let Some(workspace) = self.workspace_mut(tab).filter(|workspace| workspace.explains())
        else {
            return;
        };
        let Some(sql) = workspace.sql_tab_mut(id) else {
            return;
        };
        sql.explain_open = Some(crate::model::ExplainOpen::Menu);
        self.dialog = Some(Dialog::ExplainMenu(Box::new(crate::model::ExplainMenu {
            tab,
            id,
            lit,
        })));
    }

    /// Closes the Explain menu, if it is open, and says so to its editor.
    /// Returns the menu's tab and editor.
    fn close_explain_menu(&mut self) -> Option<(ConnTabId, TabId)> {
        let Some(Dialog::ExplainMenu(menu)) = self.dialog.take_if(|dialog| {
            matches!(dialog, Dialog::ExplainMenu(_))
        }) else {
            return None;
        };
        if let Some(sql) = self.sql_tab_mut(menu.tab, menu.id) {
            sql.explain_open = None;
        }
        Some((menu.tab, menu.id))
    }
```

If the toolchain lacks `Option::take_if`, write it as a `matches!` check, then `self.dialog.take()`.

In `apply`, beside `Action::RunSql`:

```rust
            Action::Explain { tab, sql_tab, how } => {
                if let Some(sql) = self.sql_tab_mut(tab, sql_tab) {
                    sql.completion = None;
                    sql.completion_wanted = None;
                }
                self.explain_statement(tab, sql_tab, how);
            }
            Action::OpenExplainMenu { tab, sql_tab } => self.open_explain_menu(tab, sql_tab),
            Action::MoveInExplainMenu(step) => {
                if let Some(Dialog::ExplainMenu(menu)) = &mut self.dialog {
                    let last = crate::model::ExplainMenu::ROWS.len() - 1;
                    menu.lit = menu.lit.saturating_add_signed(step).min(last);
                }
            }
            Action::PickExplain(how) => {
                if let Some((tab, id)) = self.close_explain_menu() {
                    self.explain = how;
                    self.explain_statement(tab, id, Some(how));
                }
            }
```

`Action::CloseDialog` (3600) closes the menu through its own function first, so its editor is told:

```rust
            Action::CloseDialog => {
                if self.close_explain_menu().is_some() {
                    return;
                }
                // Any dialog goes. … (unchanged)
```

If that arm is not in a function that may `return` early, put the rest in an `else` instead.

- [ ] **Step 7: Run the tests**

Run: `~/.cargo/bin/cargo test --lib -- app::tests::explain app::tests::the_explain_menu`
Expected: PASS (4 tests).

- [ ] **Step 8: Commit**

```bash
git add crates/tabletist-core/src/model.rs src/app.rs
git commit -m "Run Explain on the statement at the caret, in the mode picked last"
```

---

### Task 8: The keys reach Explain

**Files:**
- Modify: `src/ui/keys.rs:826-850`
- Test: `src/ui/explain_button_tests.rs` (create)
- Modify: `src/ui/mod.rs`: `#[cfg(test)] mod explain_button_tests;` beside `mod plan_view_tests;`

- [ ] **Step 1: Write the failing tests**

Create `src/ui/explain_button_tests.rs`:

```rust
//! The Explain button, its menu and its keys, in both looks.

use egui::{Key, Modifiers};
use tabletist_db::Driver;
use tabletist_db::plan::Explain;

use crate::backend::Command as Sent;
use crate::model::{Action, ConnTabId, Dialog};
use crate::testing::{Harness, last_sent, node};
use crate::theme::Look;

/// A SQL editor on PostgreSQL in `look` with `text` typed, the script
/// holding the keyboard.
pub(crate) fn editor(look: Look, text: &str) -> (Harness, ConnTabId) {
    let mut harness = Harness::new();
    harness.set_look(look);
    let tab = harness.connect_fake();
    harness.app.workspace_mut(tab).unwrap().driver = Driver::Postgres;
    harness.press(Key::T, Modifiers::COMMAND);
    harness.frame(vec![egui::Event::Paste(text.into())]);
    harness.settle();
    (harness, tab)
}

/// The text of the newest run's one statement.
pub(crate) fn sent_text(harness: &Harness) -> String {
    match last_sent(&harness.app) {
        Sent::RunSql { statements, .. } => statements[0].text.clone(),
        other => panic!("expected RunSql, got {other:?}"),
    }
}

#[test]
fn the_explain_keys_run_it_and_open_the_menu() {
    // macOS: ⌘E the mode picked last, ⌥⌘E Explain analyze.
    let (mut harness, _tab) = editor(Look::macos(), "SELECT 1");
    harness.app.explain = Explain::Estimate;
    harness.press(Key::E, Modifiers::COMMAND);
    assert_eq!(sent_text(&harness), "EXPLAIN SELECT 1");
    harness.answer_sql(Ok(crate::testing::script_outcome(vec![])), None);
    harness.press(Key::E, Modifiers::COMMAND | Modifiers::ALT);
    assert_eq!(sent_text(&harness), "EXPLAIN (ANALYZE, BUFFERS) SELECT 1");
    // Omarchy: ctrl+e, and ctrl+shift+e opens the menu.
    let (mut harness, _tab) = editor(Look::omarchy(), "SELECT 1");
    harness.press(Key::E, Modifiers::CTRL);
    assert_eq!(sent_text(&harness), "EXPLAIN (ANALYZE, BUFFERS) SELECT 1");
    harness.answer_sql(Ok(crate::testing::script_outcome(vec![])), None);
    harness.press(Key::E, Modifiers::CTRL | Modifiers::SHIFT);
    harness.settle();
    assert!(matches!(harness.app.dialog, Some(Dialog::ExplainMenu(_))));
}
```

If the harness's Omarchy editor starts in vim normal mode, and `ctrl+e` is a vim key there, the test fails on that. Read `sql_text`'s vim handling: the chord must reach `keys.rs` first, as Run's `ctrl+enter` does.

- [ ] **Step 2: Run it to see it fail**

Run: `~/.cargo/bin/cargo test --lib ui::explain_button_tests::the_explain_keys`
Expected: FAIL: no run is sent for ⌘E.

- [ ] **Step 3: Read the keys**

In `keys.rs`, inside `if let Some((tab, sql_tab)) = sql {`, after the run keys:

```rust
            // Explain: the mode picked last, and Explain analyze whatever
            // was picked. A held chord runs once, as Run's does. The app
            // sends nothing off PostgreSQL.
            if on(input, Command::Explain, Scope::SqlEditor).fresh {
                actions.push(Action::Explain { tab, sql_tab, how: None });
            }
            if on(input, Command::ExplainAnalyze, Scope::SqlEditor).fresh {
                let how = Some(tabletist_db::plan::Explain::Analyze);
                actions.push(Action::Explain { tab, sql_tab, how });
            }
            // The menu of the two modes, in the looks that have a chord
            // for it: macOS opens it from its ▾.
            if on(input, Command::OpenExplainMenu, Scope::SqlEditor).fresh {
                actions.push(Action::OpenExplainMenu { tab, sql_tab });
            }
```

- [ ] **Step 4: Run the test**

Run: `~/.cargo/bin/cargo test --lib ui::explain_button_tests::the_explain_keys`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add src/ui/keys.rs src/ui/explain_button_tests.rs src/ui/mod.rs
git commit -m "Read Explain's keys in the SQL editor"
```

---

### Task 9: Two-line rows and radio marks in menus

**Files:**
- Modify: `src/ui/menu.rs:102-404` (`Item`)
- Test: `src/ui/menu.rs` (its tests module, near 900)

- [ ] **Step 1: Write the failing tests**

In `menu.rs`'s tests, following how its tests draw a menu in a harness (read the test at 900 and reuse its setup):

```rust
    #[test]
    fn a_row_with_a_line_below_is_taller_and_says_both() {
        for look in [Look::macos(), Look::omarchy()] {
            let mut harness = rows_harness(look, |ui, look, palette| {
                Item::choice("Explain analyze", true)
                    .below("Runs it, measures time and rows, rolls it back.")
                    .show(ui, look, palette);
                Item::choice("Explain", false).show(ui, look, palette);
            });
            harness.settle();
            let tall = harness.painted_rect("Explain analyze").unwrap();
            if look.terminal {
                // The terminal says it on the row's own line, as a note.
                assert!(!harness.has("Runs it, measures time and rows, rolls it back."));
            } else {
                let below = harness
                    .painted_rect("Runs it, measures time and rows, rolls it back.")
                    .unwrap();
                assert!(below.top() > tall.bottom() - 1.0, "under the words");
            }
        }
    }

    #[test]
    fn a_radio_choice_in_the_terminal_is_marked_with_dots() {
        let mut harness = rows_harness(Look::omarchy(), |ui, look, palette| {
            Item::choice("explain analyze", true).radio().show(ui, look, palette);
            Item::choice("explain", false).radio().show(ui, look, palette);
        });
        harness.settle();
        assert!(harness.has("●"));
        assert!(harness.has("○"));
        assert!(!harness.has("✓"));
    }
```

`rows_harness(look, add)` stands for the existing way the module's tests draw rows in a harness. If there is none, add it to the tests module: a `Harness` whose frame runs `menu::frame(look, palette).show(ui, |ui| add(ui, look, palette))` in a central panel. `painted_rect` and `has` are the harness's (`src/testing.rs`).

- [ ] **Step 2: Run them to see them fail**

Run: `~/.cargo/bin/cargo test --lib ui::menu::tests::a_r`
Expected: FAIL to compile: no `below` or `radio`.

- [ ] **Step 3: The two fields**

`Item` gains `below: Option<&'a str>` and `radio: bool` (`None` and `false` in `action`), and two builders:

```rust
    /// Muted words on a line of their own under the row's (macOS and
    /// Windows): what a choice does, as the Explain menu says it. The
    /// terminal has no second line; say it there with [`Item::note`].
    pub fn below(mut self, words: &'a str) -> Self {
        self.below = Some(words);
        self
    }

    /// One of a set where one is always in use, marked in the terminal as
    /// a radio button: `●` on the one in use, `○` on the others. macOS
    /// keeps its check mark.
    pub fn radio(mut self) -> Self {
        self.radio = true;
        self
    }
```

- [ ] **Step 4: Draw them**

In `Item::show`:
- `below` counts only outside the terminal: `let below = self.below.filter(|_| !look.terminal);`.
- The wanted width also fits the line below. The row is 44 high with one, instead of `shape.height`:

```rust
        let under = below.map_or(0.0, |words| lead + measure(note, words) + shape.inset);
        let wanted = (lead + own + after + noted + hinted + badged + shape.inset).max(under);
        let height = if below.is_some() { 44.0 } else { shape.height };
        let (rect, response) = ui.allocate_at_least(vec2(wanted, height), sense);
```

- With a line below, the words and their marks centre on the upper line, and the line below sits under them:

```rust
        let center = match below {
            Some(_) => rect.top() + 6.0 + 9.0,
            None => rect.center().y,
        };
```

Use this `center` for the mark, the words, the note, the detail and the hint. After the words:

```rust
        if let Some(words) = below {
            Text::one(look, note, words, palette.dim)
                .layout(ui.ctx())
                .paint_left(painter, rect.left() + lead, rect.top() + 6.0 + 18.0 + 9.0);
        }
```

- Tell a screen reader the line below as the row's description, as `detail` is told.
- The terminal's glyph, for a radio row:

```rust
            let glyph = if self.radio {
                Some(if current {
                    ("●", palette.accent)
                } else {
                    ("○", palette.dim)
                })
            } else if current {
                // … unchanged
```

A radio row keeps the lit row's tint, which the row's fill already gives. The boards draw no `▌` beside the dots.

- [ ] **Step 5: Run the tests**

Run: `~/.cargo/bin/cargo test --lib ui::menu::`
Expected: PASS, the menu's older tests included.

- [ ] **Step 6: Commit**

```bash
git add src/ui/menu.rs
git commit -m "Give menu rows a line below and the terminal's radio marks"
```

---

### Task 10: The split button and its menu, both looks

**Files:**
- Create: `src/ui/explain_button.rs`
- Modify: `src/ui/mod.rs`: `mod explain_button;`; read the menu's keys before the views (beside `copy_as::keys` at 256); draw the menu (beside `copy_as::show` at 389)
- Modify: `src/ui/sql_editor.rs`: `show` and `toolbar` take the pick; `Bar` gains the button; `mac_toolbar` (827) and `terminal_toolbar` (959) place it
- Modify: `src/ui/workspace.rs:324-335`: pass `app.explain`
- Test: `src/ui/explain_button_tests.rs`

- [ ] **Step 1: Write the failing tests**

Append to `explain_button_tests.rs`:

```rust
fn shows(harness: &mut Harness, text: &str) -> bool {
    let tree = harness.settle();
    harness.painted.iter().any(|(painted, _)| painted == text)
        || node(&tree, text, egui::accesskit::Role::Button).is_some()
}

#[test]
fn the_face_names_the_mode_picked_last_and_runs_it() {
    for look in Look::ALL {
        let (mut harness, _tab) = editor(look, "SELECT 1");
        let face = |name: &str| if look.terminal { name.to_lowercase() } else { name.to_owned() };
        assert!(shows(&mut harness, &face("Explain analyze")), "{}", look.name);
        harness.app.explain = Explain::Estimate;
        assert!(shows(&mut harness, &face("Explain")), "{}", look.name);
        harness.click(&face("Explain"));
        harness.settle();
        assert_eq!(sent_text(&harness), "EXPLAIN SELECT 1", "{}", look.name);
    }
}

#[test]
fn there_is_no_button_off_postgres() {
    for look in Look::ALL {
        let mut harness = Harness::new();
        harness.set_look(look);
        let _tab = harness.connect_fake();
        harness.press(Key::T, Modifiers::COMMAND);
        harness.settle();
        assert!(!harness.has("Explain analyze") && !harness.has("explain analyze"));
    }
}

#[test]
fn the_menu_opens_from_its_chevron_and_picks_by_click_and_by_key() {
    for look in Look::ALL {
        let (mut harness, _tab) = editor(look, "SELECT 1");
        let said = |text: &str| if look.terminal { text.to_lowercase() } else { text.to_owned() };
        harness.click(&said("Explain mode"));
        harness.settle();
        assert!(matches!(harness.app.dialog, Some(Dialog::ExplainMenu(_))), "{}", look.name);
        if look.terminal {
            assert!(shows(&mut harness, "runs it · rolled back"));
            assert!(shows(&mut harness, "estimates only · nothing runs"));
            // j, then enter: the second row runs.
            harness.frame(vec![egui::Event::Text("j".into())]);
            harness.press(Key::Enter, Modifiers::NONE);
        } else {
            assert!(shows(&mut harness, "Runs it, measures time and rows, rolls it back."));
            assert!(shows(&mut harness, "Estimates only. Nothing runs."));
            assert!(shows(&mut harness, "⌘E runs the one with the check."));
            harness.click("Explain");
        }
        harness.settle();
        assert!(harness.app.dialog.is_none(), "{}", look.name);
        assert_eq!(harness.app.explain, Explain::Estimate, "{}", look.name);
        assert_eq!(sent_text(&harness), "EXPLAIN SELECT 1", "{}", look.name);
    }
}

#[test]
fn esc_closes_the_menu_and_runs_nothing() {
    for look in Look::ALL {
        let (mut harness, tab) = editor(look, "SELECT 1");
        let id = harness.app.workspace(tab).unwrap().active_tab.unwrap();
        harness.app.apply(Action::OpenExplainMenu { tab, sql_tab: id });
        harness.settle();
        let sent = harness.app.backend.sent.len();
        harness.press(Key::Escape, Modifiers::NONE);
        harness.settle();
        assert!(harness.app.dialog.is_none(), "{}", look.name);
        assert_eq!(harness.app.backend.sent.len(), sent, "{}", look.name);
    }
}
```

`harness.click(name)` clicks the widget a screen reader knows by that name, as other UI tests do. The ▾ is named "Explain mode", as the boards' `aria-label` names it.

- [ ] **Step 2: Run them to see them fail**

Run: `~/.cargo/bin/cargo test --lib ui::explain_button_tests`
Expected: the three new tests FAIL: no button is drawn.

- [ ] **Step 3: `explain_button.rs`: the button**

```rust
//! The SQL editor's Explain split button, and the menu of its two modes.
//!
//! macOS and Windows: one bordered button, 32 high, its face the mode
//! picked last with its key (`Explain analyze ⌘E`), a rule, and ▾. The
//! terminal: `explain analyze ctrl+e` and ▾ in a 1 pt border.
//!
//! The menu hangs under the ▾. It is a dialog with keys of its own, as
//! Copy as is: macOS's rows say what each mode does on a line under its
//! name, and the terminal's say it after, marked ● and ○, with a title and
//! the keys under them.

use egui::{Area, Id, Order, Rect, Response, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use tabletist_db::plan::Explain;

use crate::i18n::{Locale, Msgid, gettext, msgid};
use crate::keymap::{Command, Layout, Scope, When, Written};
use crate::model::{Action, ConnTabId, ExplainMenu, TabId};
use crate::style::Icon;
use crate::theme::{Look, Palette};
use crate::typography::{Text, TextRole};
use crate::ui::{Paint, focus, menu, widgets};

/// A mode as the face and the menu name it.
pub fn name(how: Explain) -> Msgid {
    match how {
        Explain::Analyze => msgid("Explain analyze"),
        Explain::Estimate => msgid("Explain"),
    }
}

/// What a mode does, as the menu says it: macOS's line under the name,
/// and the terminal's note after it.
fn does(how: Explain, terminal: bool) -> Msgid {
    match (how, terminal) {
        (Explain::Analyze, false) => msgid("Runs it, measures time and rows, rolls it back."),
        (Explain::Estimate, false) => msgid("Estimates only. Nothing runs."),
        // Translators: the terminal's Explain menu, after "explain analyze".
        (Explain::Analyze, true) => msgid("runs it · rolled back"),
        // Translators: the terminal's Explain menu, after "explain".
        (Explain::Estimate, true) => msgid("estimates only · nothing runs"),
    }
}

/// What a press of the split button asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pressed {
    /// The face: run the mode it names.
    Face,
    /// The ▾: open the menu.
    Menu,
}

/// The split button as a toolbar lays it out.
pub struct Split<'a> {
    /// The face's words, as the look writes them.
    pub face: &'a str,
    /// The face's key (⌘E, `ctrl+e`), where the toolbar has room for it.
    pub key: Option<&'a Written>,
    /// Why the face cannot be pressed (a read-write run is in flight).
    pub disabled: Option<&'a str>,
}

/// The ▾'s share of the button: 8, the 10 pt chevron and 8 (macOS), or
/// 7, ▾ and 7 (the terminal).
fn chevron_width(ui: &Ui, look: &Look) -> f32 {
    if look.terminal {
        7.0 + TextRole::OBody.width(ui.ctx(), look.faces, "▾") + 7.0
    } else {
        8.0 + 10.0 + 8.0
    }
}

/// The face's role.
fn role(look: &Look) -> TextRole {
    TextRole::pick(look, widgets::body(look), TextRole::OBody)
}

/// How wide the split button is.
pub fn width(ui: &Ui, split: &Split<'_>, look: &Look) -> f32 {
    let measure = |role: TextRole, text: &str| role.width(ui.ctx(), look.faces, text);
    let key_role = widgets::secondary(look);
    let key = split
        .key
        .map_or(0.0, |key| 6.0 + measure(key_role, key.as_str()));
    let (left, right) = if look.terminal { (10.0, 10.0) } else { (12.0, 10.0) };
    (1.0 + left + measure(role(look), split.face) + key + right + 1.0 + chevron_width(ui, look) + 1.0)
        .ceil()
}

/// Draws the split button in `rect`, and says which half was pressed.
/// The ▾'s place is kept for the menu to hang under.
pub fn show(
    ui: &mut Ui,
    rect: Rect,
    split: &Split<'_>,
    (tab, id): (ConnTabId, TabId),
    look: &Look,
    palette: &Palette,
    locale: Locale,
) -> Option<Pressed> {
    let chevron = Rect::from_min_max(pos2(rect.right() - chevron_width(ui, look) - 1.0, rect.top()), rect.max);
    let face = Rect::from_min_max(rect.min, pos2(chevron.left(), rect.bottom()));
    keep_anchor(ui.ctx(), chevron);
    let face_sense = if split.disabled.is_some() { Sense::hover() } else { Sense::click() };
    let face_response = ui.interact(face, Id::unique(("explain-face", tab.0, id.0)), face_sense);
    let chevron_response = ui.interact(chevron, Id::unique(("explain-menu", tab.0, id.0)), Sense::click());
    let enabled = split.disabled.is_none();
    face_response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, split.face));
    let mode = gettext(locale, "Explain mode");
    let mode_name = look.label(&mode);
    chevron_response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &mode_name));
    let painter = ui.painter();
    let corner = if look.terminal { 3 } else { 8 };
    let border = if look.terminal { palette.outline } else { palette.border };
    let hover = |response: &Response| response.hovered() && !look.terminal;
    painter.rect_filled(rect, corner, palette.window);
    for (half, response) in [(face, &face_response), (chevron, &chevron_response)] {
        if hover(response) {
            painter.rect_filled(half, corner, palette.panel);
        }
    }
    painter.rect_stroke(rect, corner, Stroke::new(widgets::hairline(ui), border), StrokeKind::Inside);
    widgets::vline(ui, chevron.left() + 0.5, egui::Rangef::new(rect.top() + 1.0, rect.bottom() - 1.0), border);
    let center = rect.center().y;
    let ink = match (enabled, look.terminal) {
        (false, _) => palette.dim,
        (true, true) if face_response.hovered() => palette.text,
        (true, true) => palette.secondary,
        (true, false) => palette.text,
    };
    let left = rect.left() + 1.0 + if look.terminal { 10.0 } else { 12.0 };
    let mut x = left + widgets::paint_text(ui, left, center, Text::one(look, role(look), split.face, ink));
    if let Some(key) = split.key {
        x += 6.0;
        let key_ink = if look.terminal { palette.text } else { palette.dim };
        widgets::paint_text(ui, x, center, Text::one(look, widgets::secondary(look), key.as_str(), key_ink));
    }
    if look.terminal {
        let glyph = Text::one(look, TextRole::OBody, "▾", palette.secondary);
        widgets::paint_text(ui, chevron.left() + 7.0, center, glyph);
    } else {
        Icon::ChevronDown
            .image(palette.dim, 10.0)
            .paint_at(ui, Rect::from_center_size(chevron.center(), vec2(10.0, 10.0)));
    }
    let radius = if look.terminal { 0 } else { corner };
    focus::hint(ui, &face_response, face, focus::Ring::Outer { radius });
    focus::hint(ui, &chevron_response, chevron, focus::Ring::Outer { radius });
    let explained = gettext(locale, "Explain the statement at the cursor");
    let face_response = match split.disabled {
        Some(reason) => face_response.on_hover_text(reason),
        None => face_response.on_hover_text(explained),
    };
    if face_response.clicked() {
        Some(Pressed::Face)
    } else if chevron_response.clicked() {
        Some(Pressed::Menu)
    } else {
        None
    }
}
```

Check each helper's signature against `widgets.rs`, `focus.rs` and `style.rs` as you write it. `paint_text` returns the width painted, as its uses in `sql_editor.rs` show. `hairline`, `vline`, `Icon::ChevronDown.image(…).paint_at(…)` and `focus::hint` are used the same way in `sql_editor.rs:1100-1170`. If `palette.secondary` is not a field, use the colour the terminal toolbar's `run all` hint uses.

- [ ] **Step 4: `explain_button.rs`: the menu**

```rust
fn anchor_id() -> Id {
    Id::unique("explain-menu-anchor")
}

/// Keeps where the ▾ is, for the menu to hang under.
fn keep_anchor(ctx: &egui::Context, chevron: Rect) {
    ctx.data_mut(|data| data.insert_temp(anchor_id(), chevron));
}

/// Reads the menu's keys before anything else in the frame reads them,
/// as Copy as does. Returns what they ask for.
pub fn keys(ctx: &egui::Context, paint: Paint, open: &ExplainMenu) -> Vec<Action> {
    let (keymap, layout) = (crate::ui::keys::published(ctx), Layout::of(&paint.look));
    let chords = |command| -> Vec<&'static str> {
        keymap.chords_now(layout, command, Scope::Prompt, true).collect()
    };
    let (pick_keys, close_keys) = (chords(Command::PickExplain), chords(Command::CloseExplainMenu));
    // The arrows of the move: its letters are read as typed text.
    let arrows: Vec<&'static str> = chords(Command::MoveInExplainMenu)
        .into_iter()
        .filter(|keys| matches!(*keys, "up" | "down"))
        .collect();
    let mut lit = open.lit;
    let last = ExplainMenu::ROWS.len() - 1;
    let (mut picked, mut closed) = (None, false);
    let mut moved = 0isize;
    ctx.input_mut(|input| {
        let held = input.modifiers;
        input.events.retain(|event| {
            if picked.is_some() || closed {
                return true;
            }
            let pressed = |keys: &[&'static str]| {
                keys.iter().find_map(|keys| crate::ui::keys::press_of(layout, held, event, keys))
            };
            let step = match event {
                egui::Event::Text(text) => {
                    let letter = crate::ui::keys::prompt_letter(&keymap, layout, When::ExplainMenu, text);
                    if letter != Some(Command::MoveInExplainMenu) {
                        return true;
                    }
                    if text == "k" { -1 } else { 1 }
                }
                egui::Event::Key { key: egui::Key::ArrowUp, .. } if pressed(&arrows).is_some() => -1,
                egui::Event::Key { key: egui::Key::ArrowDown, .. } if pressed(&arrows).is_some() => 1,
                _ => {
                    if let Some(fresh) = pressed(&pick_keys) {
                        // A press of its own: an Enter held from before picks nothing.
                        picked = fresh.then_some(lit);
                        return false;
                    }
                    if pressed(&close_keys).is_some() {
                        closed = true;
                        return false;
                    }
                    return true;
                }
            };
            lit = lit.saturating_add_signed(step).min(last);
            moved += step;
            false
        });
    });
    let mut actions = Vec::new();
    if moved != 0 {
        actions.push(Action::MoveInExplainMenu(moved));
    }
    if let Some(row) = picked {
        actions.push(Action::PickExplain(ExplainMenu::ROWS[row]));
    } else if closed {
        actions.push(Action::CloseDialog);
    }
    actions
}

/// Draws the menu under the ▾, and returns what a click asks for. `picked`
/// is the mode in use: its row is checked (●).
pub fn show(ctx: &egui::Context, paint: Paint, open: &ExplainMenu, picked: Explain) -> Vec<Action> {
    let Paint { locale, palette, look } = paint;
    let say = |text: Msgid| look.label(&text.say(locale));
    let anchor = ctx
        .data(|data| data.get_temp::<Rect>(anchor_id()))
        .unwrap_or_else(|| Rect::from_center_size(ctx.content_rect().center(), vec2(0.0, 0.0)));
    let names = ExplainMenu::ROWS.map(|how| say(name(how)));
    // The terminal's notes stand in one column: its font is monospace.
    let widest = names.iter().map(|name| name.chars().count()).max().unwrap_or(0);
    let mut actions = Vec::new();
    let width = if look.terminal { 470.0 } else { 300.0 };
    let area = Area::new(Id::unique("explain-menu"))
        .order(Order::Foreground)
        .kind(egui::UiKind::Menu)
        .fixed_pos(pos2((anchor.right() - width).max(0.0), anchor.bottom() + 4.0))
        .show(ctx, |ui| {
            menu::frame(&look, &palette).show(ui, |ui| {
                ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
                ui.set_min_width(width);
                if look.terminal {
                    title_line(ui, paint);
                }
                let analyze_key = crate::ui::keys::written(ctx, &look, Command::ExplainAnalyze);
                for (index, how) in ExplainMenu::ROWS.into_iter().enumerate() {
                    let shown = if look.terminal {
                        format!("{:<widest$}", names[index])
                    } else {
                        names[index].clone()
                    };
                    let does = say(does(how, look.terminal));
                    let mut item = menu::Item::choice(&shown, how == picked)
                        .name(&names[index])
                        .kept_out(index == open.lit);
                    item = if look.terminal { item.radio().note(&does) } else { item.below(&does) };
                    if how == Explain::Analyze && !look.terminal {
                        item = item.detail(analyze_key.as_str());
                    }
                    if item.show(ui, &look, &palette).clicked() {
                        actions.push(Action::PickExplain(how));
                    }
                }
                foot_line(ui, paint);
            });
            let place = ui.min_rect();
            widgets::announce(ui, place, &say(msgid("Explain mode")));
        });
    if area.response.clicked_elsewhere() && actions.is_empty() {
        actions.push(Action::CloseDialog);
    }
    actions
}

/// The terminal's title: "explain mode · ctrl+shift+e".
fn title_line(ui: &mut Ui, paint: Paint) {
    let Paint { locale, palette, look } = paint;
    let role = TextRole::OBody;
    let height = role.row_height(ui.ctx(), look.faces) + 2.0;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let y = rect.center().y;
    let title = look.label(&gettext(locale, "Explain mode"));
    let key = crate::ui::keys::written(ui.ctx(), &look, Command::OpenExplainMenu);
    let text = Text::new(&look)
        .add(role, &format!("{title} · "), palette.dim)
        .add(role, key.as_str(), palette.text);
    widgets::paint_text(ui, rect.left() + 10.0, y, text);
    widgets::hline(ui, rect.x_range(), rect.bottom() - 0.5, palette.outline);
}

/// Under the rows. macOS: "⌘E runs the one with the check." The terminal:
/// "j/k move · enter pick · esc close · ctrl+e runs the ● one".
fn foot_line(ui: &mut Ui, paint: Paint) {
    let Paint { locale, palette, look } = paint;
    let ctx = ui.ctx().clone();
    let explain = crate::ui::keys::written(&ctx, &look, Command::Explain);
    let role = widgets::secondary(&look);
    let text = if look.terminal {
        let key = |command| crate::ui::keys::written(&ctx, &look, command);
        let pairs = [
            (key(Command::MoveInExplainMenu), msgid("move")),
            (key(Command::PickExplain), msgid("pick")),
            (key(Command::CloseExplainMenu), msgid("close")),
        ];
        let mut text = Text::new(&look);
        for (key, word) in &pairs {
            text = text
                .add(role, key.as_str(), palette.text)
                .space(role, " ")
                .add(role, &look.label(&word.say(locale)), palette.dim)
                .add(role, " · ", palette.dim);
        }
        let runs = look.label(&gettext(locale, "{key} runs the ● one"));
        let (before, after) = runs.split_once("{key}").unwrap_or(("", &runs));
        text.add(role, before, palette.dim)
            .add(role, explain.as_str(), palette.text)
            .add(role, after, palette.dim)
    } else {
        let runs = gettext(locale, "{key} runs the one with the check.").replace("{key}", explain.as_str());
        Text::one(&look, role, &runs, palette.dim)
    };
    let height = role.row_height(ui.ctx(), look.faces) + 8.0;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    widgets::hline(ui, rect.x_range(), rect.top() + 0.5, palette.outline);
    widgets::paint_text(ui, rect.left() + 10.0, rect.center().y, text);
}
```

Check the names against what `copy_as.rs` uses for the same jobs: `Text::new(..).add(..).space(..)`, `row_height`, `widgets::announce` and `crate::ui::keys::press_of`'s visibility. The keys' words ("move", "pick", "close") may exist as msgids already: reuse them. With `look.label` on, the terminal writes its words in lower case.

- [ ] **Step 5: Hang it in the frame**

`src/ui/mod.rs`, beside the Copy as menu's keys (256):

```rust
    // And the Explain menu's.
    if let Some(Dialog::ExplainMenu(open)) = &app.dialog {
        let asked = explain_button::keys(ui.ctx(), Paint::of(app), open);
        app.actions.extend(asked);
    }
```

and beside `copy_as::show` (389):

```rust
    if let Some(Dialog::ExplainMenu(open)) = &app.dialog {
        let asked = explain_button::show(&ui.ctx().clone(), paint, open, app.explain);
        app.actions.extend(asked);
    }
```

- [ ] **Step 6: Put it in the toolbars**

`sql_editor::show` and `toolbar` take `explain: tabletist_db::plan::Explain` after `settings`. `workspace.rs:327` passes `app.explain`. `Bar` gains:

```rust
    /// The Explain button's face, where the editor has one (PostgreSQL),
    /// as the look writes it.
    explain: Option<&'a str>,
```

In `toolbar`:

```rust
    let explain_face = look.label(&explain_button::name(explain).say(locale));
    // … in the Bar literal:
        explain: workspace.explains().then_some(explain_face.as_str()),
```

`mac_toolbar`. The button stands after Run all, 8 apart, and its key goes with the other buttons' keys. Its width counts in `needs`:

```rust
    let explain_key = crate::ui::keys::written(ui.ctx(), look, Command::Explain);
    let explain_split = |keys: bool| {
        bar.explain.map(|face| explain_button::Split {
            face,
            key: keys.then_some(&explain_key),
            disabled: None,
        })
    };
    let explain_widths = [false, true].map(|keys| {
        explain_split(keys).map_or(0.0, |split| 8.0 + explain_button::width(ui, &split, look))
    });
```

In `needs`, add `explain_widths[usize::from(keys)]` to the sum. After `run_button(ui, all, all_place, true, bar, actions);`:

```rust
    let mut after = all_place.right();
    if let Some(split) = explain_split(keys) {
        let width = explain_widths[usize::from(keys)] - 8.0;
        let place = place(after + 8.0, width);
        explain_pressed(ui, place, &split, bar, actions);
        after = place.right();
    }
```

From there `Format`'s rule and place start at `after`, not `all_place.right()`.

`terminal_toolbar`. The button stands rightmost, after `run all`, 14 apart. Its width counts in `needs`. Its place is taken from the right before the run buttons':

```rust
    let mut x = right;
    let explain_place = explain_split(keys).map(|split| {
        let width = explain_button::width(ui, &split, look);
        let place = Rect::from_min_size(pos2(x - width, center - 13.0), vec2(width, 26.0));
        x -= width + 14.0;
        (place, split)
    });
    // … the run buttons' places, from `x`, as they were
    // … the menus, as they were
    for ((button, place), all) in buttons(keys).into_iter().zip(places).zip([false, true]) {
        run_button(ui, button, place, all, bar, actions);
    }
    if let Some((place, split)) = explain_place {
        explain_pressed(ui, place, &split, bar, actions);
    }
```

The terminal's `explain_split` and `explain_widths` are as macOS's. Its widths add `14.0` in place of `8.0`.

A shared helper beside `run_button`:

```rust
/// The Explain button in `rect`: its face explains, its ▾ opens the menu.
/// The face waits while a read-write run is in flight, as Run does.
fn explain_pressed(
    ui: &mut Ui,
    rect: Rect,
    split: &explain_button::Split<'_>,
    bar: &Bar<'_>,
    actions: &mut Vec<Action>,
) {
    let waits = WRITING.say(bar.locale);
    let split = explain_button::Split {
        disabled: bar.writing.then_some(&*waits),
        ..*split
    };
    let place = (bar.tab, bar.id);
    match explain_button::show(ui, rect, &split, place, bar.look, bar.palette, bar.locale) {
        Some(explain_button::Pressed::Face) => actions.push(Action::Explain {
            tab: bar.tab,
            sql_tab: bar.id,
            how: None,
        }),
        Some(explain_button::Pressed::Menu) => actions.push(Action::OpenExplainMenu {
            tab: bar.tab,
            sql_tab: bar.id,
        }),
        None => {}
    }
}
```

`Split` derives `Clone, Copy` for the `..*split`. Import `crate::ui::explain_button`.

- [ ] **Step 7: Run the tests**

Run: `~/.cargo/bin/cargo test --lib -- ui::explain_button_tests ui::sql_editor`
Expected: PASS. The SQL editor's toolbar tests that measure the bar run on the SQLite fixture, which has no button, so they keep passing. If one fails on PostgreSQL, the button's width is missing from `needs`.

- [ ] **Step 8: Commit**

```bash
git add src/ui/explain_button.rs src/ui/explain_button_tests.rs src/ui/mod.rs src/ui/sql_editor.rs src/ui/workspace.rs
git commit -m "Draw the Explain split button and its menu in both looks"
```

---

### Task 11: What a run from the button is called

**Files:**
- Modify: `src/ui/sql_results.rs`: `head` (341-387), and `blocked` (1702)
- Modify: `src/ui/sql_editor.rs`: `run_summary` (1186), `end_note` (1262), `status_summary` (1395)
- Modify: `src/ui/workspace.rs:3833-3853` (the `MENU` mode) and the hints there
- Test: `src/ui/explain_button_tests.rs`

- [ ] **Step 1: Write the failing tests**

Append to `explain_button_tests.rs`:

```rust
const ANALYZE: &str = include_str!("../../crates/tabletist-db/fixtures/plans/analyze.txt");
const ESTIMATE: &str = include_str!("../../crates/tabletist-db/fixtures/plans/estimate.txt");

fn plan_rows(text: &str) -> tabletist_db::StatementOutcome {
    tabletist_db::StatementOutcome::Rows {
        columns: vec![tabletist_db::ColumnMeta {
            name: "QUERY PLAN".to_owned(),
            type_name: "text".to_owned(),
            kind: tabletist_db::ValueKind::Text,
        }],
        rows: text.lines().map(|line| vec![tabletist_db::Value::Text(line.into())]).collect(),
        truncated: false,
        origins: Vec::new(),
    }
}

#[test]
fn a_run_from_the_button_is_named_by_its_mode() {
    for look in Look::ALL {
        let said = |text: &str| if look.terminal { text.to_lowercase() } else { text.to_owned() };
        let (mut harness, _tab) = editor(look, "SELECT 1");
        harness.press(Key::E, if look.terminal { Modifiers::CTRL } else { Modifiers::COMMAND });
        harness.answer_sql(Ok(crate::testing::script_outcome(vec![plan_rows(ANALYZE)])), None);
        // 14 ms: every fixture statement takes that long.
        assert!(
            shows(&mut harness, &said("Explain analyze · statement at line 1 · 14 ms · rolled back")),
            "{}: {:?}",
            look.name,
            harness.painted
        );
        if look.terminal {
            assert!(shows(&mut harness, "ln 1:9 · explain analyze · 14 ms · rolled back"));
        } else {
            assert!(shows(&mut harness, "Explain analyze · 14 ms · rolled back"));
            assert!(shows(&mut harness, "Read-only"));
        }
        harness.app.explain = Explain::Estimate;
        harness.press(Key::E, if look.terminal { Modifiers::CTRL } else { Modifiers::COMMAND });
        harness.answer_sql(Ok(crate::testing::script_outcome(vec![plan_rows(ESTIMATE)])), None);
        assert!(shows(&mut harness, &said("Explain · statement at line 1 · 14 ms")), "{}", look.name);
    }
}

#[test]
fn a_write_explained_before_the_ask_shows_postgres_words_and_no_card() {
    let (mut harness, _tab) = editor(Look::macos(), "UPDATE users SET name = 'x'");
    harness.press(Key::E, Modifiers::COMMAND);
    harness.answer_sql(Ok(crate::testing::script_outcome(vec![crate::testing::refused_write()])), None);
    harness.settle();
    assert!(!harness.has("Run in a read-write transaction"));
}

#[test]
fn the_terminal_mode_line_says_menu_while_the_menu_is_open() {
    let (mut harness, tab) = editor(Look::omarchy(), "SELECT 1");
    let id = harness.app.workspace(tab).unwrap().active_tab.unwrap();
    harness.app.apply(Action::OpenExplainMenu { tab, sql_tab: id });
    assert!(shows(&mut harness, "MENU"));
    assert!(shows(&mut harness, "j/k move"));
}
```

The status line's column (`ln 1:9`) is where the pasted text leaves the cursor; change it to what the harness gives if it differs. `refused_write` is in `crate::fixtures`. Use whichever path `crate::testing` re-exports it from.

Step 2 (step 3 of this plan) replaces `a_write_explained_before_the_ask_shows_postgres_words_and_no_card` with the ask's tests.

- [ ] **Step 2: Run them to see them fail**

Run: `~/.cargo/bin/cargo test --lib ui::explain_button_tests`
Expected: the first and third FAIL ("Plan · statement at line 1" is drawn; no `MENU`). The second may pass already or FAIL on the card.

- [ ] **Step 3: The results bar**

`sql_results.rs`, `head`. The info of a run from the button names its mode:

```rust
        info: result.map(|(statement, result)| {
            let explained = match state {
                State::Ran(run) => run.explain.as_ref().map(|explained| explained.how),
                _ => None,
            };
            env.said(|words| {
                let line = statement.first_line.to_string();
                let took = format::elapsed(words.locale, result.elapsed);
                match explained {
                    Some(Explain::Analyze) => format!(
                        "{} · {took} · {}",
                        words.fill(msgid("Explain analyze · statement at line {line}"), &[("{line}", &line)]),
                        words.say(msgid("rolled back"))
                    ),
                    Some(Explain::Estimate) => format!(
                        "{} · {took}",
                        words.fill(msgid("Explain · statement at line {line}"), &[("{line}", &line)])
                    ),
                    None => {
                        let at = if sql.shown_plan().is_some() {
                            msgid("Plan · statement at line {line}")
                        } else {
                            msgid("Statement at line {line}")
                        };
                        format!("{} · {took}", words.fill(at, &[("{line}", &line)]))
                    }
                }
            })
        }),
```

`blocked` (1702) offers no card for a run from the button:

```rust
    let run = sql.last_run().filter(|run| run.explain.is_none())?;
```

Add to its doc: "Never after a run from the Explain button: the card sends the run again to write, and would commit an Explain analyze of a write."

- [ ] **Step 4: The footer and the status summary**

`sql_editor.rs`, `run_summary`. At the top of the shown-result branch, before the plan's own words:

```rust
        // A run from the Explain button says its mode, and Explain analyze
        // that it was rolled back.
        if let Some(explained) = sql.last_run().and_then(|run| run.explain.as_ref()) {
            let took = format::elapsed(locale, result.elapsed);
            let said = match explained.how {
                Explain::Analyze => crate::i18n::fill(
                    &gettext(locale, "Explain analyze · {took} · rolled back"),
                    &[("{took}", &took)],
                ),
                Explain::Estimate => {
                    crate::i18n::fill(&gettext(locale, "Explain · {took}"), &[("{took}", &took)])
                }
            };
            return Some(if lower { said.to_lowercase() } else { said });
        }
```

`end_note`. A run from the button says only the switch, as the boards' footer does ("Read-only"):

```rust
    if run.explain.is_some() {
        return Some(chosen.say(locale).into_owned());
    }
```

(after `chosen` is worked out). `status_summary` adds `end_words` after the summary. Skip it for a run from the button, whose summary says it already:

```rust
    if let Some(run) = sql.last_run().filter(|run| ran(sql) && run.explain.is_none()) {
```

- [ ] **Step 5: The `MENU` mode line**

`workspace.rs`. Where the line picks its hints (3544, `let mut editor_hints … = if plan_mode.is_some()`), the open menu comes first:

```rust
            let explain_open = workspace.active_sql_tab().and_then(|sql| sql.explain_open);
            let menu_pairs: Vec<(Command, Msgid)> = match explain_open {
                Some(crate::model::ExplainOpen::Menu) => vec![
                    (Command::MoveInExplainMenu, msgid("move")),
                    (Command::PickExplain, msgid("pick")),
                    (Command::CloseExplainMenu, msgid("close")),
                ],
                None => Vec::new(),
            };
            let menu_hints: Vec<(crate::keymap::Written, std::borrow::Cow<'_, str>)> = menu_pairs
                .into_iter()
                .map(|(command, word)| (key(command), word.say(locale)))
                .collect();
```

`editor_hints` gains a first branch:

```rust
            let mut editor_hints: Vec<widgets::Hint<'_>> = if explain_open.is_some() {
                menu_hints
                    .iter()
                    .map(|(key, word)| -> widgets::Hint<'_> { (key, &**word, true) })
                    .collect()
            } else if plan_mode.is_some() {
```

At the mode's label (3833), before `else if plan_mode.is_some()`:

```rust
                } else if let Some(open) = explain_open {
                    // Translators: the terminal status line's mode while
                    // the Explain menu is open, in capitals as vim's are.
                    let label = match open {
                        crate::model::ExplainOpen::Menu => msgid("MENU").say(locale),
                    };
                    let text = Text::one(&look, TextRole::OModeLine, &label, palette.accent);
                    left += widgets::paint_label(ui, left, y, text) + gap;
```

If the vim mode's label comes first in that `if` chain, put this branch before it: the menu has the keys, not the script.

- [ ] **Step 6: Run the tests**

Run: `~/.cargo/bin/cargo test --lib -- ui::explain_button_tests ui::sql_results ui::sql_editor ui::workspace`
Expected: PASS.

- [ ] **Step 7: Commit**

```bash
git add src/ui/sql_results.rs src/ui/sql_editor.rs src/ui/workspace.rs src/ui/explain_button_tests.rs
git commit -m "Name a run from the Explain button by its mode"
```

---

### Task 12: The strings, and the docs

**Files:**
- Modify: `assets/i18n/tabletist.pot`, `assets/i18n/ru.po`, `assets/i18n/pt-BR.po`
- Modify: `docs/src/content/docs/sql-editor.md` ("## Plans", line 106), `docs/src/content/docs/keyboard-shortcuts.md` (66, the SQL editor tables)

- [ ] **Step 1: Regenerate the template**

Run: `assets/i18n/update.sh`
Expected: `tabletist.pot` gains the new msgids. `ru.po` and `pt-BR.po` gain them with an empty `msgstr`.

- [ ] **Step 2: See the tests fail**

Run: `~/.cargo/bin/cargo test -p tabletist-core --lib i18n::`
Expected: `every_russian_entry_is_translated` and `every_brazilian_portuguese_entry_is_translated` FAIL and name the new entries.

- [ ] **Step 3: Translate**

Fill each new `msgstr` in `ru.po` and `pt-BR.po`:
- Keep every placeholder: `{line}`, `{took}`, `{key}`.
- No em dash, no fuzzy flag.
- Keep `EXPLAIN`, `Run` (the button's own name, as each catalogue translates it) and `●` as they are.

The entries:
- **The button and the menu:** "Explain mode", "Explain the statement at the cursor", "Runs it, measures time and rows, rolls it back.", "Estimates only. Nothing runs.", "runs it · rolled back", "estimates only · nothing runs", "{key} runs the one with the check.", "{key} runs the ● one", "pick", "close".
- **The labels:** "Explain analyze · statement at line {line}", "Explain · statement at line {line}", "Explain analyze · {took} · rolled back", "Explain · {took}", "MENU".
- **What is said:** "This statement is already an EXPLAIN: run it with Run".
- **The commands:** "Open the Explain menu", "Move in the Explain menu", "Run the highlighted Explain mode", "Close the Explain menu".

Some may exist already ("Explain", "Explain analyze", "move", "rolled back"). Then the template keeps one entry and nothing is added.

- [ ] **Step 4: Run the checks**

Run: `~/.cargo/bin/cargo test -p tabletist-core --lib i18n:: && assets/i18n/update.sh --check`
Expected: PASS, and the check reports nothing to update.

- [ ] **Step 5: The SQL editor page**

In "## Plans" (`sql-editor.md:106`), before its first paragraph, in the page's `:look[…]{…}` and `:key[…]` forms:

```markdown
On a PostgreSQL connection, the toolbar's **Explain** button explains the statement at the cursor. Its face names the mode picked last: **Explain analyze** runs the statement, measures it and rolls it back; **Explain** shows the planner's estimates and runs nothing. Its ▾ opens a menu of the two.

:look[:key[⌘E] runs the mode picked last, and :key[⌥⌘E] runs Explain analyze.]{mac}:look[:key[Ctrl+E] runs the mode picked last, and :key[Ctrl+Alt+E] runs Explain analyze.]{win linux}:look[`ctrl+e` runs the mode picked last, and `ctrl+shift+e` opens the menu, where `j`/`k` move, `enter` picks and `esc` closes.]{omarchy}

Explain analyze runs the statement in a read-only transaction, whatever the tab's switch says. A statement that writes is refused there, and its error shows in Messages.
```

Take the Windows and Linux chords from `keymap.label(Layout::Windows, …)`, through the keymap test helpers, and copy the `{win linux}` form from a neighbouring section. Step 3 rewrites the last paragraph for the ask.

- [ ] **Step 6: The keyboard shortcuts page**

- Line 66 names Explain among the commands not built yet: take it out of that list.
- Add Explain, Explain analyze and Open the Explain menu to the "## SQL editor" table, and the Omarchy keys (`ctrl+e`, `ctrl+shift+e`, and the menu's `j/k`, `enter`, `esc`) to "### The SQL editor". Follow the tables' columns.

- [ ] **Step 7: Build the docs if the site builds here**

Run: `cd docs && npm run build`, only if `docs/node_modules` exists. Otherwise skip it and say so.

- [ ] **Step 8: Commit**

```bash
git add assets/i18n docs/src/content/docs/sql-editor.md docs/src/content/docs/keyboard-shortcuts.md
git commit -m "Translate and document the Explain button"
```

The pt-BR entries want a native speaker's review, as the earlier pt-BR runs did. Say so in the PR.

---

### Task 13: Check step 2 and open its PR

- [ ] **Step 1: Format, lint, test**

Run `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings` and `cargo test --workspace --locked --no-fail-fast`, as in Task 4. Expected: all pass, except Valkey's probe test.

- [ ] **Step 2: Windows and macOS**

Nothing here is `cfg(target_os)`. If anything platform-specific was touched, type-check it in a scratch crate: the workspace does not cross-compile here.

- [ ] **Step 3: A look by eye, both looks**

Render a throwaway headless scene: an editor on PostgreSQL with the menu open, and the plan of a run from the button. Compare it with `MacExplainMenu`, `OmarchyExplainMenu`, `MacPlanTree` and `OmarchyPlanTree`. Shots render on the GPU here without a display. Use the website screenshots' recipe for the scene, with `analyze.txt` as the answer.
- Fix what reads wrong: the face's key, the ▾'s rule, the menu's two-line rows, the dots, the notes' column, the toolbar giving way as the window narrows.
- Delete the scene and the pictures. Commit neither, push no screenshot, and add no test of the design.

If the test PostgreSQL is up, explain a query of the Bookshop demo database by hand from the button, in both modes. Note what shows.

- [ ] **Step 4: Push and open the PR**

```bash
git push -u origin HEAD
gh pr create --title "Explain plan tree, run 2 step 2: the Explain button" --body-file <(printf '%s\n' "Run 2 of #341, step 2 of 3." "" "- The Explain split button on PostgreSQL, both looks: its face runs the mode picked last, its menu the other; ⌘E / ⌥⌘E / ctrl+e / ctrl+shift+e." "- A run from the button is named by its mode in Results, the footer and the status line, and shows in the plan tree." "- Until step 3, Explain analyze of a write shows PostgreSQL's refusal in Messages; no card offers to run it again." "" "The plan's 'Decided before code' table waits on a yes. The pt-BR strings want a native review.")
```

Stop. Step 3 starts from `main` once this PR is merged.

---

# Step 3: the ask before a write

## Step 3 as built (#474)

Tasks 14–20 were built as written, but for these:

- **No `SqlTab::explain_open`.** Step 2 dropped it, so `ExplainOpen::Asking { line }` is read off `Dialog::ExplainWrite` as `Menu` is read off `Dialog::ExplainMenu`: `Dialog::explain_open(tab, id)` in the model answers both. The status line's `StatusAsked` reads it (and the question's `writes`, for the read-only hint), and the SQL editor gets it beside the pick, `sql_editor::show(…, (explain, open), …)`. It passes the line on to `sql_results::show` (`asking`) and the footer, and `status_summary` takes an `asking` flag. Nothing is left to clear: Task 16's `explain_open = None` lines are gone with the field.
- **`explain_refused` asks itself.** One function on `App` checks, forgets the attempt (`abandon_run`, so the last result stays for Cancel) and opens the question. There is no `ask_explain`. Its number is taken only once it asks.
- **`answer_explain` checks `explains()` too,** with the database, so an answer on a tab moved off PostgreSQL sends nothing.
- **macOS Enter.** `ExplainRunAndRollBack` is bound to Enter in both layouts, so the keyboard help shows ↩. Enter still answers as the button that has the keyboard, and as Explain without running where Run and roll back is not offered.
- **The terminal box's keys** are drawn from the left, `enter run and roll back · e explain without running · esc cancel`, as `OmarchyExplainWrite` draws them, not with `terminal_dialog::keys`, which puts them at the right.
- **The footer while asking** says "Explain analyze · asking", and the switch's name ("Read-only") from `workspace.run_mode(sql)`. It wins over an Ask suggestion's line, and no selection size or totals of the last result show meanwhile.
- **From review (#480):** the terminal box's Enter answers as the hint whose button has the keyboard, as the sheet's does, so Tab to Cancel and Enter cancels. The statement scrolls past a third of the window's height in both looks, so what a rollback does not undo and the answers stay on screen.
- **Step 2's `a_write_explained_before_the_ask_shows_postgres_words_and_no_card`** became `a_refusal_while_another_dialog_is_open_shows_postgres_words_and_no_card` in `explain_ask_tests.rs`: with another dialog open no question comes, and Messages show PostgreSQL's words with no card.

### Task 14: The ask in the model

**Files:**
- Modify: `crates/tabletist-core/src/model.rs`: `ExplainOpen`, `Dialog`, `Action`, `SqlTab`
- Test: `crates/tabletist-core/src/model.rs` (tests)

- [ ] **Step 1: Write the failing tests**

```rust
    #[test]
    fn an_explain_analyze_refused_as_a_write_is_one_to_ask_about() {
        use tabletist_db::plan::Explain;
        use tabletist_db::Driver::Postgres;
        let refused = || Ok(crate::fixtures::script_outcome(vec![crate::fixtures::refused_write()]));
        let request = crate::backend::RequestId(9);
        // In flight, the answer not taken yet.
        let pending = |how| {
            let mut sql = SqlTab::new(TabId(1), 1, 1_000, None);
            sql.text = "UPDATE books SET title = 'x'".into();
            let all = tabletist_db::sql::statements(tabletist_db::Dialect::Postgres, &sql.text);
            let statement = all[0].clone();
            let sent = tabletist_db::plan::explained(tabletist_db::Dialect::Postgres, &statement, how)
                .unwrap();
            let _ = sql.start_explain(
                request,
                sent,
                Explained { how, statement },
                (tabletist_db::ScriptMode::ReadOnly, RunMode::ReadOnly),
                RunCaps::default(),
                None,
            );
            sql
        };
        let sql = pending(Explain::Analyze);
        let asked = sql.explain_refused(request, &refused(), Postgres).unwrap();
        assert_eq!(asked.statement.text, "UPDATE books SET title = 'x'");
        // Not another request's answer, not plain Explain, not another error.
        assert!(sql.explain_refused(crate::backend::RequestId(8), &refused(), Postgres).is_none());
        assert!(pending(Explain::Estimate).explain_refused(request, &refused(), Postgres).is_none());
        let other = Ok(crate::fixtures::script_outcome(vec![crate::fixtures::error_outcome("syntax", None)]));
        assert!(sql.explain_refused(request, &other, Postgres).is_none());
        // Nor a run of the typed kind.
        let mut typed = SqlTab::new(TabId(2), 2, 1_000, None);
        let statements = tabletist_db::sql::statements(tabletist_db::Dialect::Postgres, "UPDATE t SET n = 1");
        let _ = typed.start_run(request, statements, tabletist_db::ScriptMode::ReadOnly);
        assert!(typed.explain_refused(request, &refused(), Postgres).is_none());
    }
```

- [ ] **Step 2: Run it to see it fail**

Run: `~/.cargo/bin/cargo test -p tabletist-core --lib model::tests::an_explain_analyze_refused`
Expected: FAIL to compile: no `explain_refused`.

- [ ] **Step 3: The types**

`ExplainOpen` gains:

```rust
    /// The question before Explain analyze runs a statement that writes:
    /// the statement's line, which Results name meanwhile.
    Asking { line: usize },
```

Beside `EveryRowPrompt`:

```rust
/// Asks before Explain analyze runs again, in a write transaction that is
/// rolled back, a statement PostgreSQL refused as a write in the
/// read-only one. Nothing is sent before the answer.
#[derive(Debug)]
pub struct ExplainAsk {
    pub tab: ConnTabId,
    pub id: TabId,
    /// This question's own number, from `App::next_id`.
    pub asked: u64,
    /// Where the run goes: no answer sends anything once the tab is on
    /// another database.
    pub on: RanOn,
    /// The statement, as the editor holds it.
    pub statement: tabletist_db::sql::Statement,
    /// The refused run's caps: no row limit, the tab's timeout.
    pub caps: RunCaps,
    /// Whether Run and roll back is offered, or why not: a read-only
    /// session, or a production connection whose writes are asked about
    /// first.
    pub writes: Result<(), NoWrites>,
}

/// An answer to [`ExplainAsk`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExplainAnswer {
    /// Run it in a write transaction, and roll it back.
    RunAndRollBack,
    /// Plain Explain: the estimates, and nothing runs.
    WithoutRunning,
    Cancel,
}
```

`Dialog`, after `ExplainMenu`:

```rust
    /// The question before Explain analyze runs a statement that writes.
    ExplainWrite(Box<ExplainAsk>),
```

`Action`, after `PickExplain`:

```rust
    /// The answer to the question before Explain analyze runs a write.
    /// With `refocus` the editor gets the keyboard back.
    AnswerExplain { answer: ExplainAnswer, refocus: bool },
```

- [ ] **Step 4: `explain_refused`**

On `SqlTab`, after `is_writing`:

```rust
    /// The statement to ask about, when the answer to `request` is the
    /// run in flight's, that run is an Explain analyze sent read-only, and
    /// the server refused it as a write (SQLSTATE 25006, by
    /// `format::refuses_writes`). The server says what writes, never the
    /// statement's name.
    pub fn explain_refused(
        &self,
        request: RequestId,
        result: &Result<tabletist_db::ScriptOutcome, Error>,
        driver: tabletist_db::Driver,
    ) -> Option<&Explained> {
        if self.run.pending != Some(request) {
            return None;
        }
        let run = self.in_flight.as_ref()?;
        if run.mode != tabletist_db::ScriptMode::ReadOnly {
            return None;
        }
        let explained = run
            .explain
            .as_ref()
            .filter(|explained| explained.how == tabletist_db::plan::Explain::Analyze)?;
        let refused = result.as_ref().ok()?.results.iter().any(|result| {
            matches!(
                &result.outcome,
                tabletist_db::StatementOutcome::Error { error, .. }
                    if crate::format::refuses_writes(error, driver)
            )
        });
        refused.then_some(explained)
    }
```

- [ ] **Step 5: Run the test**

Run: `~/.cargo/bin/cargo test -p tabletist-core --lib model::`
Expected: PASS. Every `match` on `ExplainOpen` (Task 11's mode line) now needs an `Asking` arm. Add `Some(ExplainOpen::Asking { .. }) => Vec::new()` there for now; Task 17 fills it.

- [ ] **Step 6: Commit**

```bash
git add crates/tabletist-core/src/model.rs src/ui/workspace.rs
git commit -m "Know an Explain analyze the server refused as a write"
```

---

### Task 15: The ask's keys

**Files:**
- Modify: `crates/tabletist-core/src/keymap.rs`: `When`, `Command`, `info`, the prompts' bindings, the tests

- [ ] **Step 1: Write the failing test**

```rust
    #[test]
    fn the_explain_ask_has_its_keys() {
        assert_eq!(omarchy(Command::ExplainRunAndRollBack), "enter");
        assert_eq!(omarchy(Command::ExplainWithoutRunning), "e");
        assert_eq!(omarchy(Command::CancelExplain), "esc");
        assert_eq!(mac(Command::CancelExplain), "⎋");
    }
```

If `mac` writes Esc differently, copy the spelling `CancelEveryRow`'s test asserts.

- [ ] **Step 2: Run it to see it fail**

Run: `~/.cargo/bin/cargo test -p tabletist-core --lib keymap::tests::the_explain_ask`
Expected: FAIL to compile.

- [ ] **Step 3: The commands and bindings**

`When`, after `ExplainMenu`:

```rust
    /// The question before Explain analyze runs a statement that writes.
    ExplainAsk,
```

`Command`, after `CloseExplainMenu`:

```rust
    ExplainRunAndRollBack = "explain_run_and_roll_back",
    ExplainWithoutRunning = "explain_without_running",
    CancelExplain = "cancel_explain",
```

`info`:

```rust
            C::ExplainRunAndRollBack => info(msgid("Run and roll back, to explain a write"), "", Prompts),
            C::ExplainWithoutRunning => info(msgid("Explain without running"), "", Prompts),
            C::CancelExplain => info(msgid("Cancel Explain analyze of a write"), "", Prompts),
```

The bindings, after the Explain menu's. macOS answers with the dialog's buttons, as the every-row question does:

```rust
        // The question before Explain analyze runs a write: the boards'
        // `enter run and roll back · e explain without running · esc cancel`.
        bind(
            C::ExplainRunAndRollBack,
            PROMPT,
            control("dialog button"),
            keys(&[k("enter")]),
        )
        .when(When::ExplainAsk),
        bind(
            C::ExplainWithoutRunning,
            PROMPT,
            control("dialog button"),
            keys(&[k("e"), k("E")]).shown("e"),
        )
        .when(When::ExplainAsk),
        bind(
            C::CancelExplain,
            PROMPT,
            keys(&[k("esc")]),
            keys(&[k("esc")]),
        )
        .when(When::ExplainAsk),
```

Add `When::ExplainAsk` to every match the compiler names, as for `ExplainMenu`.

- [ ] **Step 4: Run the tests**

Run: `~/.cargo/bin/cargo test -p tabletist-core --lib keymap`
Expected: PASS, the conflict tests included.

- [ ] **Step 5: Commit**

```bash
git add crates/tabletist-core/src/keymap.rs
git commit -m "Add the keys of the question before Explain analyze of a write"
```

---

### Task 16: The app asks, and acts on the answer

**Files:**
- Modify: `src/app.rs`: `Event::SqlRan` (5878), `apply`, and new `explain_refused`, `ask_explain`, `answer_explain`
- Test: `src/app.rs` (tests)

- [ ] **Step 1: Write the failing tests**

Beside Task 7's tests:

```rust
    /// An Explain analyze of a write on PostgreSQL, sent and refused: the
    /// question is open. `read_only` is the saved connection's box.
    fn refused_explain(read_only: bool) -> (Harness, ConnTabId, TabId) {
        let mut harness = Harness::new();
        let tab = harness.connect_fake_as(read_only);
        harness.app.workspace_mut(tab).unwrap().driver = Driver::Postgres;
        harness.app.apply(Action::NewSqlTab(tab));
        let id = harness.app.workspace(tab).unwrap().active_tab.unwrap();
        type_sql(&mut harness, tab, id, "UPDATE users SET name = 'x'", 0);
        explain(&mut harness, tab, id, Some(Explain::Analyze));
        harness.answer_sql(Ok(script_outcome(vec![refused_write()])), None);
        (harness, tab, id)
    }

    fn answer(harness: &mut Harness, answer: ExplainAnswer) {
        harness.app.apply(Action::AnswerExplain { answer, refocus: false });
    }

    #[test]
    fn a_refused_explain_analyze_asks_and_keeps_nothing_of_the_attempt() {
        let (harness, tab, id) = refused_explain(false);
        let Some(Dialog::ExplainWrite(ask)) = &harness.app.dialog else {
            panic!("no question: {:?}", harness.app.dialog);
        };
        assert_eq!(ask.statement.text, "UPDATE users SET name = 'x'");
        assert_eq!(ask.writes, Ok(()));
        let editor = sql(&harness, tab, id);
        assert!(!editor.is_running());
        assert!(editor.last_run().is_none(), "the refused attempt is no run");
        assert_eq!(editor.explain_open, Some(ExplainOpen::Asking { line: 1 }));
    }

    #[test]
    fn run_and_roll_back_sends_it_rolled_back_and_the_others_do_what_they_say() {
        let (mut harness, tab, id) = refused_explain(false);
        answer(&mut harness, ExplainAnswer::RunAndRollBack);
        assert_eq!(
            sent_run(&harness),
            (
                vec!["EXPLAIN (ANALYZE, BUFFERS) UPDATE users SET name = 'x'".to_owned()],
                tabletist_db::ScriptMode::WriteRolledBack,
                u32::MAX
            )
        );
        assert_eq!(sql(&harness, tab, id).explain_open, None);
        assert!(harness.app.dialog.is_none());
        let (mut harness, _tab, _id) = refused_explain(false);
        answer(&mut harness, ExplainAnswer::WithoutRunning);
        assert_eq!(
            sent_run(&harness),
            (
                vec!["EXPLAIN UPDATE users SET name = 'x'".to_owned()],
                tabletist_db::ScriptMode::ReadOnly,
                u32::MAX
            )
        );
        let (mut harness, _tab, _id) = refused_explain(false);
        let sent = harness.app.backend.sent.len();
        answer(&mut harness, ExplainAnswer::Cancel);
        assert_eq!(runs_since(&harness, sent), 0);
        assert!(harness.app.dialog.is_none());
    }

    #[test]
    fn a_read_only_session_is_asked_without_run_and_roll_back() {
        let (mut harness, _tab, _id) = refused_explain(true);
        let Some(Dialog::ExplainWrite(ask)) = &harness.app.dialog else {
            panic!("no question");
        };
        assert_eq!(ask.writes, Err(NoWrites::ReadOnlyConnection));
        // A Run and roll back that comes anyway sends nothing.
        let sent = harness.app.backend.sent.len();
        answer(&mut harness, ExplainAnswer::RunAndRollBack);
        assert_eq!(runs_since(&harness, sent), 0);
    }

    #[test]
    fn an_answer_for_a_tab_now_on_another_database_sends_nothing() {
        let (mut harness, tab, _id) = refused_explain(false);
        harness.app.workspace_mut(tab).unwrap().spec.database = Some("elsewhere".into());
        let sent = harness.app.backend.sent.len();
        answer(&mut harness, ExplainAnswer::RunAndRollBack);
        assert_eq!(runs_since(&harness, sent), 0);
    }

    #[test]
    fn a_refusal_while_another_dialog_is_open_ends_as_a_run() {
        let mut harness = Harness::new();
        let (tab, id) = postgres_sql(&mut harness, "UPDATE users SET name = 'x'", 0);
        explain(&mut harness, tab, id, Some(Explain::Analyze));
        harness.app.dialog = Some(Dialog::About);
        harness.answer_sql(Ok(script_outcome(vec![refused_write()])), None);
        assert!(matches!(harness.app.dialog, Some(Dialog::About)));
        assert!(sql(&harness, tab, id).last_run().is_some());
    }
```

If `ConnectSpec`'s database field is named differently, set whatever the `RanOn` comparison reads.

- [ ] **Step 2: Run them to see them fail**

Run: `~/.cargo/bin/cargo test --lib -- app::tests::a_refused app::tests::run_and_roll app::tests::a_read_only_session_is_asked app::tests::an_answer_for app::tests::a_refusal_while`
Expected: FAIL to compile, then FAIL on the missing question.

- [ ] **Step 3: The refusal opens the question**

At the top of `Event::SqlRan`'s arm:

```rust
                // An Explain analyze the server refused as a write asks
                // before it runs again: the attempt itself ran nothing, and
                // is kept neither as a run nor in History.
                if self.explain_refused(session, request, &result) {
                    return;
                }
```

The two functions, after `explain_statement`:

```rust
    /// Opens the question for the answer to `request`, when it is an
    /// Explain analyze the server refused as a write, and no other dialog
    /// is open (one the person opened is not taken away: the run then ends
    /// as any refused run). Returns whether it did.
    fn explain_refused(
        &mut self,
        session: SessionId,
        request: RequestId,
        result: &Result<tabletist_db::ScriptOutcome, tabletist_db::Error>,
    ) -> bool {
        if self.dialog.is_some() {
            return false;
        }
        let Some(tab) = self.tab_for_session(session) else {
            return false;
        };
        let Some(workspace) = self.workspace_mut(tab) else {
            return false;
        };
        let driver = workspace.driver;
        let Some(sql) = workspace
            .sql_tabs_mut()
            .find(|sql| sql.run.pending == Some(request))
        else {
            return false;
        };
        let Some(explained) = sql.explain_refused(request, result, driver).cloned() else {
            return false;
        };
        let (id, caps) = (sql.id, sql.in_flight.as_ref().map(|run| run.caps).unwrap_or_default());
        sql.abandon_run();
        self.ask_explain(tab, id, explained.statement, caps);
        true
    }

    /// Asks about `statement` over the editor `id` of `tab`.
    fn ask_explain(
        &mut self,
        tab: ConnTabId,
        id: TabId,
        statement: tabletist_db::sql::Statement,
        caps: crate::model::RunCaps,
    ) {
        let asked = self.next_id();
        let Some(workspace) = self.workspace_mut(tab) else {
            return;
        };
        let (writes, on) = (workspace.sql_writes(), crate::model::RanOn(workspace.spec.clone()));
        let Some(sql) = workspace.sql_tab_mut(id) else {
            return;
        };
        sql.explain_open = Some(crate::model::ExplainOpen::Asking {
            line: statement.first_line,
        });
        self.dialog = Some(Dialog::ExplainWrite(Box::new(crate::model::ExplainAsk {
            tab,
            id,
            asked,
            on,
            statement,
            caps,
            writes,
        })));
    }
```

- [ ] **Step 4: The answer**

```rust
    /// The answer to the question before Explain analyze of a write. A
    /// tab closed meanwhile, or now on another database, sends nothing.
    /// Run and roll back is checked again here: a session that came back
    /// read-only sends nothing.
    fn answer_explain(&mut self, answer: crate::model::ExplainAnswer, refocus: bool) {
        use crate::model::ExplainAnswer;
        use tabletist_db::ScriptMode;
        use tabletist_db::plan::Explain;
        let Some(Dialog::ExplainWrite(ask)) = self.dialog.take() else {
            return;
        };
        let crate::model::ExplainAsk { tab, id, on, statement, caps, .. } = *ask;
        let Some(sql) = self.sql_tab_mut(tab, id) else {
            return;
        };
        sql.explain_open = None;
        sql.focus_editor |= refocus;
        let (how, mode) = match answer {
            ExplainAnswer::Cancel => return,
            ExplainAnswer::WithoutRunning => (Explain::Estimate, ScriptMode::ReadOnly),
            ExplainAnswer::RunAndRollBack => (Explain::Analyze, ScriptMode::WriteRolledBack),
        };
        let Some(workspace) = self.workspace(tab).filter(|workspace| workspace.spec == on.0) else {
            return;
        };
        if mode == ScriptMode::WriteRolledBack && workspace.sql_writes().is_err() {
            return;
        }
        let Some(dialect) = workspace.driver.dialect() else {
            return;
        };
        let Some(sent) = tabletist_db::plan::explained(dialect, &statement, how) else {
            return;
        };
        let explained = crate::model::Explained { how, statement };
        self.send_run_as(tab, id, vec![sent], mode, caps, Some(explained));
    }
```

In `apply`:

```rust
            Action::AnswerExplain { answer, refocus } => self.answer_explain(answer, refocus),
```

`Action::CloseDialog` must not leave the editor's `explain_open` set, if anything closes the question that way. Treat it as Cancel:

```rust
                if matches!(self.dialog, Some(Dialog::ExplainWrite(_))) {
                    self.answer_explain(crate::model::ExplainAnswer::Cancel, false);
                    return;
                }
```

Put it beside Task 7's `close_explain_menu` check.

- [ ] **Step 5: Run the tests**

Run: the command from Step 2.
Expected: PASS (5 tests). Then run Task 11's `a_write_explained_before_the_ask_shows_postgres_words_and_no_card`. It now finds the question in place of Messages: delete it, since Task 17's tests replace it.

- [ ] **Step 6: Commit**

```bash
git add src/app.rs src/ui/explain_button_tests.rs
git commit -m "Ask before Explain analyze runs a write again, rolled back"
```

---

### Task 17: The ask drawn, both looks

**Files:**
- Create: `src/ui/explain_ask.rs`
- Create: `src/ui/explain_ask_tests.rs`
- Modify: `src/ui/mod.rs`: draw the question beside `every_row_prompt::show` (362); `mod explain_ask;` and `#[cfg(test)] mod explain_ask_tests;`
- Modify: `src/ui/sql_results.rs`: `head` and the body while asking
- Modify: `src/ui/sql_editor.rs`: `run_summary` while asking
- Modify: `src/ui/workspace.rs`: the `ASK` mode line

- [ ] **Step 1: Write the failing tests**

Create `src/ui/explain_ask_tests.rs`:

```rust
//! The question before Explain analyze runs a statement that writes.

use egui::{Key, Modifiers};
use tabletist_db::ScriptMode;

use crate::backend::Command as Sent;
use crate::model::Dialog;
use crate::testing::{Harness, last_sent};
use crate::theme::Look;
use crate::ui::explain_button_tests::editor;

/// An editor in `look` whose Explain analyze of an UPDATE was refused as
/// a write: the question is up. `read_only` opens the session read-only.
fn asked(look: Look, read_only: bool) -> Harness {
    let (mut harness, tab) = editor(look, "UPDATE users SET name = 'x'");
    if read_only {
        harness.app.workspace_mut(tab).unwrap().access = tabletist_db::Access::ReadOnly;
    } else {
        harness.app.workspace_mut(tab).unwrap().access = tabletist_db::Access::Writable;
    }
    harness.press(Key::E, if look.terminal { Modifiers::CTRL } else { Modifiers::COMMAND });
    harness.answer_sql(
        Ok(crate::testing::script_outcome(vec![crate::fixtures::refused_write()])),
        None,
    );
    harness.settle();
    harness
}

fn sent_mode(harness: &Harness) -> ScriptMode {
    match last_sent(&harness.app) {
        Sent::RunSql { mode, .. } => *mode,
        other => panic!("expected RunSql, got {other:?}"),
    }
}

#[test]
fn the_question_says_what_a_rollback_does_not_undo() {
    for look in Look::ALL {
        let mut harness = asked(look, false);
        let said = |text: &str| if look.terminal { text.to_lowercase() } else { text.to_owned() };
        assert!(harness.has(&said("Run this statement to measure it?")), "{}", look.name);
        assert!(harness.has("UPDATE users SET name = 'x'"), "{}", look.name);
        if look.terminal {
            assert!(harness.has(
                "a rollback does not undo: sequences it advances · what its triggers do outside the database · row locks while it runs"
            ));
            assert!(harness.has("ASK"));
        } else {
            for line in [
                "Sequences it advances stay advanced.",
                "What its triggers do outside the database stays done.",
                "The rows it changes stay locked while it runs.",
            ] {
                assert!(harness.has(line), "{line}");
            }
            assert!(harness.has("Explain analyze · asking"));
        }
        assert!(harness.has(&said("Explain analyze · statement at line 1 · waiting for your answer")));
        assert!(harness.has(&said("Nothing has run yet.")));
    }
}

#[test]
fn each_answer_does_what_it_says_by_click_and_by_key() {
    // macOS: the buttons.
    let mut harness = asked(Look::macos(), false);
    harness.click("Run and roll back");
    harness.settle();
    assert_eq!(sent_mode(&harness), ScriptMode::WriteRolledBack);
    let mut harness = asked(Look::macos(), false);
    harness.click("Explain without running");
    harness.settle();
    assert_eq!(sent_mode(&harness), ScriptMode::ReadOnly);
    // Enter is the primary button's, Run and roll back.
    let mut harness = asked(Look::macos(), false);
    harness.press(Key::Enter, Modifiers::NONE);
    harness.settle();
    assert_eq!(sent_mode(&harness), ScriptMode::WriteRolledBack);
    // Omarchy: enter, e and esc.
    let mut harness = asked(Look::omarchy(), false);
    harness.press(Key::Enter, Modifiers::NONE);
    harness.settle();
    assert_eq!(sent_mode(&harness), ScriptMode::WriteRolledBack);
    let mut harness = asked(Look::omarchy(), false);
    harness.frame(vec![egui::Event::Text("e".into())]);
    harness.settle();
    assert_eq!(sent_mode(&harness), ScriptMode::ReadOnly);
    for look in Look::ALL {
        let mut harness = asked(look, false);
        let sent = harness.app.backend.sent.len();
        harness.press(Key::Escape, Modifiers::NONE);
        harness.settle();
        assert!(harness.app.dialog.is_none(), "{}", look.name);
        assert_eq!(harness.app.backend.sent.len(), sent, "{}", look.name);
    }
}

#[test]
fn a_read_only_connection_is_offered_only_the_estimates() {
    for look in Look::ALL {
        let mut harness = asked(look, true);
        let said = |text: &str| if look.terminal { text.to_lowercase() } else { text.to_owned() };
        assert!(harness.has(&said("This connection is read-only")), "{}", look.name);
        assert!(!harness.has(&said("Run and roll back")), "{}", look.name);
        // Enter is Explain without running here.
        harness.press(Key::Enter, Modifiers::NONE);
        harness.settle();
        assert!(!matches!(harness.app.dialog, Some(Dialog::ExplainWrite(_))));
        assert_eq!(sent_mode(&harness), ScriptMode::ReadOnly, "{}", look.name);
    }
}
```

Make `explain_button_tests::editor` `pub(crate)` (Task 8 wrote it so). Use the real paste-and-settle way if `editor` needs the harness's own `press` for Omarchy's ctrl+e. If setting `access` directly does not reach `sql_writes`, connect with `harness.connect_fake_as(read_only)` inside a copy of `editor`.

- [ ] **Step 2: Run them to see them fail**

Run: `~/.cargo/bin/cargo test --lib ui::explain_ask_tests`
Expected: FAIL: nothing is drawn.

- [ ] **Step 3: `explain_ask.rs`**

```rust
//! The question before Explain analyze runs again, in a write transaction
//! that is rolled back, a statement PostgreSQL refused as a write.
//!
//! macOS and Windows: a dialog with the question, why it is asked, the
//! statement, what a rollback does not undo, and Cancel, Explain without
//! running and Run and roll back (the default). The terminal: a box with
//! a yellow border, the same words on fewer lines, and its keys under
//! them. On a read-only session, or a production connection whose writes
//! are asked about first, Run and roll back is not offered.

use egui::{Id, Margin, Stroke};

use crate::i18n::{Msgid, gettext, msgid};
use crate::keymap::{Command, Layout, Scope, When};
use crate::model::{Action, ExplainAnswer, ExplainAsk, NoWrites};
use crate::typography::{Text, TextRole};
use crate::ui::Paint;
use crate::ui::keys::{prompt_letter, take_enter};
use crate::ui::widgets::{self, ButtonSpec};
use crate::ui::write_prompts::{Skin, button_row, fitted, keyboard_on};

/// The words that change with what the session allows: the title, and
/// why it is asked.
fn words(writes: Result<(), NoWrites>) -> (Msgid, Msgid) {
    match writes {
        Ok(()) => (
            msgid("Run this statement to measure it?"),
            msgid("PostgreSQL refused it in a read-only transaction, so it writes. Explain analyze can run it in a write transaction and roll it back."),
        ),
        Err(NoWrites::ReadOnlyConnection | NoWrites::Files) => (
            msgid("This connection is read-only"),
            msgid("PostgreSQL refused this statement in a read-only transaction, so it writes. Explain analyze can't run it here."),
        ),
        Err(NoWrites::Unconfirmed) => (
            msgid("This connection is read-only"),
            crate::ui::sql_editor::UNCONFIRMED,
        ),
    }
}

/// Asks `ask` over the window, and returns the answer once there is one.
/// `editor_open` is whether its SQL tab is still open.
pub fn show(ctx: &egui::Context, paint: Paint, ask: &ExplainAsk, editor_open: bool) -> Vec<Action> {
    let Paint { locale, palette, look } = paint;
    let skin = Skin { look: &look, palette: &palette, locale };
    // Whether the editor had the keyboard as the question came, kept under
    // the question's own number (as the every-row question keeps it).
    let kept = Id::unique(("explain-ask-refocus", ask.asked));
    let refocus = ctx.data(|data| data.get_temp::<bool>(kept)).unwrap_or_else(|| {
        let editor = crate::ui::sql_text::editor_id(ask.tab, ask.id);
        ctx.memory(|memory| memory.has_focus(editor))
    });
    ctx.data_mut(|data| data.insert_temp(kept, refocus));
    let runs = ask.writes.is_ok();
    let mut answer = None;
    if !editor_open {
        answer = Some(ExplainAnswer::Cancel);
    } else {
        let enter = ctx.input_mut(take_enter);
        let top = if look.terminal {
            terminal(ctx, ask, skin, enter, &mut answer)
        } else {
            sheet(ctx, ask, skin, enter, &mut answer)
        };
        if top && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            answer = answer.or(Some(ExplainAnswer::Cancel));
        }
    }
    // A Run and roll back that is not offered is never answered.
    let answer = answer.filter(|answer| runs || *answer != ExplainAnswer::RunAndRollBack);
    let mut actions = Vec::new();
    if let Some(answer) = answer {
        ctx.data_mut(|data| data.remove::<bool>(kept));
        actions.push(Action::AnswerExplain { answer, refocus });
    }
    actions
}

/// The default answer, Enter's: Run and roll back where it is offered.
fn default_answer(runs: bool) -> ExplainAnswer {
    if runs { ExplainAnswer::RunAndRollBack } else { ExplainAnswer::WithoutRunning }
}

/// macOS and Windows. Enter answers as the button that has the keyboard,
/// and as the default from anywhere else. Returns whether the dialog is
/// the one on top.
fn sheet(
    ctx: &egui::Context,
    ask: &ExplainAsk,
    skin: Skin<'_>,
    enter: bool,
    answer: &mut Option<ExplainAnswer>,
) -> bool {
    let Skin { look, palette, locale } = skin;
    let runs = ask.writes.is_ok();
    let (title, why) = words(ask.writes);
    let (title, why) = (skin.say(title), skin.say(why));
    let modal = widgets::modal(Id::unique("explain-ask"), look, palette).show(ctx, |ui| {
        ui.set_width(fitted(ui.ctx(), 500.0));
        widgets::label(ui, widgets::dialog_title(look), &title, palette.text, look);
        ui.add_space(8.0);
        let width = ui.available_width();
        Text::one(look, widgets::body(look), &why, palette.secondary)
            .wrap(width)
            .layout(ui.ctx())
            .label(ui);
        ui.add_space(12.0);
        // The statement, as the editor holds it.
        egui::Frame::new()
            .fill(palette.panel)
            .corner_radius(6)
            .inner_margin(Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                Text::one(look, TextRole::Mono, &ask.statement.text, palette.text)
                    .wrap(ui.available_width())
                    .layout(ui.ctx())
                    .label(ui);
            });
        if runs {
            ui.add_space(12.0);
            let small = widgets::secondary(look);
            Text::one(look, small, &skin.say(msgid("A rollback does not undo everything:")), palette.secondary)
                .layout(ui.ctx())
                .label(ui);
            for line in [
                msgid("Sequences it advances stay advanced."),
                msgid("What its triggers do outside the database stays done."),
                msgid("The rows it changes stay locked while it runs."),
            ] {
                Text::one(look, small, &format!("•  {}", skin.say(line)), palette.secondary)
                    .wrap(width)
                    .layout(ui.ctx())
                    .label(ui);
            }
        }
        ui.add_space(16.0);
        let (cancel, estimate, run) = (
            gettext(locale, "Cancel"),
            gettext(locale, "Explain without running"),
            gettext(locale, "Run and roll back"),
        );
        let mut buttons = vec![ButtonSpec::new(&cancel), ButtonSpec::new(&estimate)];
        let mut answers = vec![ExplainAnswer::Cancel, ExplainAnswer::WithoutRunning];
        if runs {
            buttons.push(ButtonSpec::new(&run).primary());
            answers.push(ExplainAnswer::RunAndRollBack);
        } else {
            buttons[1] = ButtonSpec::new(&estimate).primary();
        }
        if enter {
            *answer = Some(match keyboard_on(ui, &buttons) {
                Some(index) => answers[index],
                None => default_answer(runs),
            });
        }
        if let Some(pressed) = button_row(ui, buttons, skin).1 {
            *answer = Some(answers[pressed]);
        }
    });
    modal.is_top_modal
}

/// The terminal: the boards' box, its title in the warning's yellow, and
/// its keys under the words. `enter` runs and rolls back (explains
/// without running, where that is not offered), `e` explains without
/// running, `esc` cancels. Each hint is its button too.
fn terminal(
    ctx: &egui::Context,
    ask: &ExplainAsk,
    skin: Skin<'_>,
    enter: bool,
    answer: &mut Option<ExplainAnswer>,
) -> bool {
    let Skin { look, palette, locale } = skin;
    let runs = ask.writes.is_ok();
    let (keymap, layout) = (crate::ui::keys::published(ctx), Layout::of(look));
    // The letter, as typed text. Not while a field has the keyboard: the
    // editor keeps it for the frame the question opens in.
    let typing = ctx.text_edit_focused();
    let typed = ctx.input_mut(|input| {
        let mut typed = None;
        input.events.retain(|event| match event {
            egui::Event::Text(text)
                if prompt_letter(&keymap, layout, When::ExplainAsk, text)
                    == Some(Command::ExplainWithoutRunning) =>
            {
                typed = Some(ExplainAnswer::WithoutRunning);
                false
            }
            _ => true,
        });
        typed.filter(|_| !typing)
    });
    match typed {
        Some(chosen) => *answer = Some(chosen),
        None if enter => *answer = Some(default_answer(runs)),
        None => {}
    }
    let (title, why) = words(ask.writes);
    let (title, why) = (skin.say(title), skin.say(why));
    let frame = egui::Frame::new()
        .fill(palette.window)
        .stroke(Stroke::new(1.0, palette.warning))
        .inner_margin(Margin::ZERO);
    let modal = widgets::modal(Id::unique("explain-ask"), look, palette)
        .frame(frame)
        .show(ctx, |ui| {
            ui.set_width(fitted(ui.ctx(), 720.0));
            ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
            let role = TextRole::OBody;
            let line = role.row_height(ui.ctx(), look.faces);
            // The title, on its line under a rule.
            let (head, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), line + 12.0), egui::Sense::hover());
            widgets::paint_text(ui, head.left() + 14.0, head.center().y, Text::one(look, TextRole::OGroup, &title, palette.warning));
            widgets::hline(ui, head.x_range(), head.bottom() - 0.5, palette.outline);
            egui::Frame::new().inner_margin(Margin::symmetric(14, 10)).show(ui, |ui| {
                let width = ui.available_width();
                Text::one(look, role, &why, palette.text).wrap(width).layout(ui.ctx()).label(ui);
                ui.add_space(8.0);
                // The statement, set off by a rule at its left.
                let laid = Text::one(look, role, &ask.statement.text, palette.text).layout(ui.ctx());
                let (place, _) = ui.allocate_exact_size(egui::vec2(width, laid.height() + 12.0), egui::Sense::hover());
                widgets::vline(ui, place.left() + 1.0, place.y_range(), palette.outline);
                laid.paint_left(ui.painter(), place.left() + 12.0, place.center().y);
                ui.add_space(8.0);
                if runs {
                    let undone = skin.say(msgid(
                        "a rollback does not undo: sequences it advances · what its triggers do outside the database · row locks while it runs",
                    ));
                    Text::one(look, role, &undone, palette.dim).wrap(width).layout(ui.ctx()).label(ui);
                }
            });
            // The keys, as the boards write them, each its button.
            let foot = crate::ui::terminal_dialog::foot(ui, 0, palette);
            let key = |command| crate::ui::keys::written(ui.ctx(), look, command);
            let (run_key, estimate_key, cancel_key) = (
                key(Command::ExplainRunAndRollBack),
                key(Command::ExplainWithoutRunning),
                key(Command::CancelExplain),
            );
            let (run, estimate, cancel) = (
                skin.say(msgid("run and roll back")),
                skin.say(msgid("explain without running")),
                skin.say(msgid("cancel")),
            );
            let names = (
                gettext(locale, "Run and roll back"),
                gettext(locale, "Explain without running"),
                gettext(locale, "Cancel"),
            );
            let hint = |key, label, button, lead| crate::ui::terminal_dialog::Key {
                key,
                label,
                button: Some(button),
                lead,
                disabled: None,
            };
            let mut keys = Vec::new();
            let mut answers = Vec::new();
            if runs {
                keys.push(hint(&run_key, &run, &names.0, true));
                answers.push(ExplainAnswer::RunAndRollBack);
            } else {
                // Enter explains without running where nothing else runs.
                keys.push(hint(&run_key, &estimate, &names.1, true));
                answers.push(ExplainAnswer::WithoutRunning);
            }
            keys.push(hint(&estimate_key, &estimate, &names.1, false));
            answers.push(ExplainAnswer::WithoutRunning);
            keys.push(hint(&cancel_key, &cancel, &names.2, false));
            answers.push(ExplainAnswer::Cancel);
            if let Some(pressed) = crate::ui::terminal_dialog::keys(ui, foot, 0.0, &keys, look, palette) {
                *answer = Some(answers[pressed]);
            }
        });
    modal.is_top_modal
}
```

Check each name against the code it comes from:
- `Skin`'s fields and `skin.say` (`write_prompts.rs:72`, `pub(super)`: `explain_ask.rs` is in `src/ui`, as `every_row_prompt.rs` is).
- `TextRole::Mono`: use the role the SQL editor's text is drawn in if that name differs.
- `palette.warning`: the yellow the boards draw. Use the palette's name for the colour of a far-off estimate in `plan_view.rs`.
- `sql_editor::UNCONFIRMED` is `pub(super)`. Make it `pub(crate)`.
- `Text::height`, `wrap`, `label` and `paint_left`, as `every_row_prompt.rs` and `copy_as.rs` use them.

- [ ] **Step 4: Hang it in the frame**

`src/ui/mod.rs`, after the every-row question (362):

```rust
    if let Some(Dialog::ExplainWrite(ask)) = &app.dialog {
        let editor_open = app
            .workspace(ask.tab)
            .and_then(|workspace| workspace.sql_tab(ask.id))
            .is_some();
        let asked = explain_ask::show(&ui.ctx().clone(), paint, ask, editor_open);
        app.actions.extend(asked);
    }
```

- [ ] **Step 5: Results, the footer and the mode line while asking**

`sql_results.rs`, `head`. While the editor is asked about, its info says so in place of the last run's:

```rust
        info: match sql.explain_open {
            Some(ExplainOpen::Asking { line }) => Some(env.said(|words| {
                words.fill(
                    msgid("Explain analyze · statement at line {line} · waiting for your answer"),
                    &[("{line}", &line.to_string())],
                )
            })),
            // Otherwise, Task 11's words: move that closure's body, unchanged,
            // into a `let explained_info = |statement, result| { … };` above.
            _ => result.map(|(statement, result)| explained_info(statement, result)),
        },
```

and `count` is `None` meanwhile. The body: before `match (state, sql.pane)`:

```rust
    // The question before Explain analyze of a write is open: nothing ran.
    if matches!(sql.explain_open, Some(ExplainOpen::Asking { .. })) {
        let said = env.said(|words| words.say(msgid("Nothing has run yet.")));
        note(&body, rest, &said, palette.secondary, &env);
        return actions;
    }
```

Return what the function returns at its end. If it ends in a different shape, wrap the `match` in an `else`.

`sql_editor.rs`, `run_summary`. First thing, while asking:

```rust
    if matches!(sql.explain_open, Some(crate::model::ExplainOpen::Asking { .. })) {
        let said = gettext(locale, "Explain analyze · asking");
        return Some(if lower { said.to_lowercase() } else { said.into_owned() });
    }
```

`run_summary` returns early on `!ran(sql)`. Put this check before that, since a new tab asked about has not run anything. `end_note` adds nothing while asking: return `None` from it in the same case, except the switch's name, which the board keeps ("Read-only"). Return `Some(chosen)` there, worked out from `workspace.run_mode(sql)` if `end_note` can reach it. Otherwise from `sql.mode`.

`workspace.rs`, the mode line's `Asking` arm (Task 14 left it empty):

```rust
                Some(crate::model::ExplainOpen::Asking { .. }) => vec![
                    (Command::ExplainRunAndRollBack, msgid("run and roll back")),
                    (Command::ExplainWithoutRunning, msgid("explain without running")),
                    (Command::CancelExplain, msgid("cancel")),
                ],
```

and the label:

```rust
                        crate::model::ExplainOpen::Asking { .. } => msgid("ASK").say(locale),
```

On a session that cannot write, the board's first hint would offer what is not there. Leave the `ExplainRunAndRollBack` pair out where the question's `writes` is an error. The mode line cannot see the dialog, so read `workspace.sql_writes()`, which is what the question was asked with.

- [ ] **Step 6: Run the tests**

Run: `~/.cargo/bin/cargo test --lib -- ui::explain_ask_tests ui::explain_button_tests`
Expected: PASS.

- [ ] **Step 7: Commit**

```bash
git add src/ui/explain_ask.rs src/ui/explain_ask_tests.rs src/ui/mod.rs src/ui/sql_results.rs src/ui/sql_editor.rs src/ui/workspace.rs
git commit -m "Draw the question before Explain analyze of a write, in both looks"
```

---

### Task 18: The strings, and the docs

**Files:**
- Modify: `assets/i18n/*`, `docs/src/content/docs/sql-editor.md`, `docs/src/content/docs/keyboard-shortcuts.md`

- [ ] **Step 1: Regenerate, see the tests fail, translate**

As in Task 12, Steps 1–4. The entries:
- **The question:** "Run this statement to measure it?", "PostgreSQL refused it in a read-only transaction, so it writes. Explain analyze can run it in a write transaction and roll it back.", "This connection is read-only", "PostgreSQL refused this statement in a read-only transaction, so it writes. Explain analyze can't run it here.", "A rollback does not undo everything:", "Sequences it advances stay advanced.", "What its triggers do outside the database stays done.", "The rows it changes stay locked while it runs.", "a rollback does not undo: sequences it advances · what its triggers do outside the database · row locks while it runs".
- **The answers:** "Explain without running", "Run and roll back", "run and roll back", "explain without running", "cancel".
- **While asking:** "Explain analyze · statement at line {line} · waiting for your answer", "Nothing has run yet.", "Explain analyze · asking", "ASK".
- **The commands:** "Run and roll back, to explain a write", "Cancel Explain analyze of a write".

- [ ] **Step 2: The SQL editor page**

Replace Task 12's last paragraph of "## Plans" with:

```markdown
Explain analyze runs the statement in a read-only transaction, whatever the tab's switch says. When PostgreSQL refuses it because it writes, Tabletist asks before running it again in a write transaction that is always rolled back. **Run and roll back** measures it. **Explain without running** shows the estimates instead, and **Cancel** runs nothing. A rollback does not undo everything: sequences it advances stay advanced, what its triggers do outside the database stays done, and the rows it changes stay locked while it runs. On a read-only connection, only the estimates are offered.
```

Add the Omarchy keys of the question, `enter`, `e` and `esc`, in the page's `{omarchy}` form.

- [ ] **Step 3: The keyboard shortcuts page**

Add the question's keys to the Omarchy prompts' table, where the every-row question's `y` / `N` are listed.

- [ ] **Step 4: Build the docs if the site builds here, and commit**

```bash
git add assets/i18n docs/src/content/docs/sql-editor.md docs/src/content/docs/keyboard-shortcuts.md
git commit -m "Translate and document the question before Explain analyze of a write"
```

---

### Task 19: The server's side, end to end

**Files:**
- Test: `crates/tabletist-db/tests/postgres.rs`

Step 1's tests prove the mode. This one proves the answers the app sends do what the question says, against a real server.

- [ ] **Step 1: Write the test**

```rust
#[tokio::test]
async fn the_explain_answers_send_what_they_say() {
    let Some(connection) = connect_as(Access::Writable).await else {
        return;
    };
    let admin = admin().await;
    scratch(&admin, "explain_answers").await;
    admin
        .batch_execute("INSERT INTO explain_answers VALUES (1), (2)")
        .await
        .unwrap();
    let statement = script("DELETE FROM explain_answers").remove(0);
    let sent = |how| {
        vec![tabletist_db::plan::explained(tabletist_db::Dialect::Postgres, &statement, how).unwrap()]
    };
    let send = |how, mode| {
        let statements = sent(how);
        let connection = &connection;
        async move {
            within(connection.run_script(&statements, u32::MAX, mode, &StopFlag::new()))
                .await
                .unwrap()
        }
    };
    use tabletist_db::plan::Explain;
    // Explain without running: a plan of estimates, in the read-only run.
    let estimate = send(Explain::Estimate, ScriptMode::ReadOnly).await;
    assert!(matches!(estimate.results[0].outcome, StatementOutcome::Rows { .. }));
    // Run and roll back: measured, and nothing deleted.
    let measured = send(Explain::Analyze, ScriptMode::WriteRolledBack).await;
    assert!(matches!(measured.results[0].outcome, StatementOutcome::Rows { .. }));
    assert_eq!(counted(&admin, "SELECT count(*) FROM explain_answers").await, 2);
    admin
        .batch_execute("DROP TABLE explain_answers")
        .await
        .unwrap();
}
```

- [ ] **Step 2: Run it**

Run: Task 2's command, with `explain_answers` as the filter.
Expected: PASS, or "skipped" without a server.

- [ ] **Step 3: Commit**

```bash
git add crates/tabletist-db/tests/postgres.rs
git commit -m "Test the Explain answers against PostgreSQL"
```

---

### Task 20: Check step 3 and open its PR

- [ ] **Step 1: Format, lint, test**

As in Task 4, Step 1.

- [ ] **Step 2: The server tests**

As in Task 4, Step 2: Tasks 2 and 19's tests, with the URL, if 55432 is up.

- [ ] **Step 3: A look by eye, both looks**

As in Task 13, Step 3, with the question up over an `UPDATE`, against `MacExplainWrite` and `OmarchyExplainWrite`. Also look at the read-only question, which no board draws.
- Fix what reads wrong: the yellow border, the statement's block, the bullets, the footer's keys, the mode line's `ASK`.
- Delete the scene and the pictures, and commit neither.

If the test PostgreSQL is up, explain an `UPDATE` of the Bookshop demo database from the button by hand. Answer Run and roll back, then check from `psql` that nothing changed.

- [ ] **Step 4: Push and open the PR**

```bash
git push -u origin HEAD
gh pr create --title "Explain plan tree, run 2 step 3: ask before Explain analyze of a write" --body-file <(printf '%s\n' "Run 2 of #341, step 3 of 3." "" "- PostgreSQL's refusal of Explain analyze in the read-only transaction (SQLSTATE 25006) opens a question, both looks: Run and roll back (a write transaction always rolled back), Explain without running, Cancel. It says what a rollback does not undo." "- A read-only session or an unconfirmed production connection is offered only the estimates." "- Results say 'waiting for your answer' meanwhile; the refused attempt is kept neither as a run nor in History." "" "The read-only question has no board: its words are in the plan's 'Decided before code' table. The pt-BR strings want a native review.")
```

- [ ] **Step 5: Report**

Say what passed, and what was skipped (the server tests without a server, the docs build). Say what differs from the boards on purpose, as "Decided before code" lists.
