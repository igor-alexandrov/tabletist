# SQLite's plan as a tree (#478), step 1: a typed EXPLAIN QUERY PLAN — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use rubypowers:subagent-driven-development (recommended) or rubypowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** On a SQLite connection, a typed `EXPLAIN QUERY PLAN …` shows in Results as the plan tree PostgreSQL's plans use: each step under its parent, in SQLite's words, with no numbers; Raw shows it as SQLite's shell draws it.

**Architecture:** `tabletist_db::plan` gains an `Engine` on `Plan` and a pure reader, `plan/sqlite.rs`, that turns the four-column rows (`id`, `parent`, `notused`, `detail`) into the same pre-order `Plan` and draws its text. `read_result` hands SQLite's rows to it. The core `PlanView` opens no details on a plan of steps alone, and `src/ui/plan_view.rs` draws such a plan with one column, a "Steps" strip and SQLite's footer words.

**Tech Stack:** Rust, egui (headless `Harness` tests), rusqlite (bundled SQLite) for the integration test, GNU gettext for the catalogs.

**Issue:** igor-alexandrov/tabletist#478. **Base:** main at `39a19bb0`.

---

## Decided before code

Drawn on the design canvas, page "SQL editor", group "SQLite plan, shape only (#478)": `MacPlanSqlite`, `MacPlanSqliteRaw`, `OmarchyPlanSqlite`, `OmarchyPlanSqliteRaw`. Igor accepted all seven rows on 2026-12-19 ("Accept all seven"). None departs from the boards.

| # | The design | Built in |
|---|---|---|
| 1 | Steps hang under their parent; the top steps are several roots, no made-up root | step 1, Task 1 |
| 2 | `SCAN` and `SEARCH` bold, the rest in SQLite's own words; any other step bold whole | step 1, Task 1 (the split) and Task 3 (drawn as operation + target) |
| 3 | One column, Operation; summary "Steps N" and what SCAN and SEARCH mean; no bar, no marks, nothing folded at first | step 1, Tasks 1 and 3 |
| 4 | No details: ↩ does nothing, and no hint offers it | step 1, Tasks 2 and 3 |
| 5 | Raw is SQLite's shell drawing (`QUERY PLAN`, `|--`, `` `-- ``); Copy plan copies it | step 1, Tasks 1 and 3 |
| 6 | The Explain button with one mode: no ▾, always "Explain"; ⌥⌘E says SQLite has no Explain analyze; Omarchy `ctrl+shift+e` does nothing | step 2 (its own plan) |
| 7 | A typed `EXPLAIN QUERY PLAN` gets the tree; SQLite's plain `EXPLAIN` (its program) stays a grid | step 1, Task 1 |

What is not on the boards and was settled here, without a choice Igor has not seen:

- A branch folded by hand says "2 steps inside" (PostgreSQL's says "cheap operations"): a step has no cost to be cheap by.
- SQLite's third column (`notused`) holds numbers in recent versions, but SQLite does not document them: never read.
- A step whose parent is not among the rows, or that only a loop of parents reaches, stands at the top, so no step is lost.

## Steps

1. **This plan:** the reader and the view for a typed `EXPLAIN QUERY PLAN`. Ships alone (one PR).
2. **Next plan:** the Explain button on SQLite (row 6): `Explain::prefix` gives `EXPLAIN QUERY PLAN ` on SQLite, the face is "Explain" whatever mode PostgreSQL's menu picked, no ▾ and no menu, ⌥⌘E puts "SQLite has no Explain analyze" in the status line, and Results' bar names the run "Explain · statement at line N · time". Written once step 1 is merged, from main.

## Files

| File | What changes |
|---|---|
| `crates/tabletist-db/src/plan.rs` | `Engine`, `Plan::engine`, `Plan::shape_only`; `read_result` hands SQLite's rows to the new reader |
| `crates/tabletist-db/src/plan/sqlite.rs` (new) | the reader, the split of a step's words, the shell drawing; unit tests |
| `crates/tabletist-db/tests/sqlite.rs` | a real `EXPLAIN QUERY PLAN` on the Bookshop reads as the tree; plain `EXPLAIN` does not |
| `crates/tabletist-core/src/plan_view.rs` | `PlanKey::Details` does nothing on a plan of steps alone |
| `src/ui/plan_view.rs` | one column, the "Steps" strip and its sentences, no bar, footer words and hints, "N steps inside", Raw's footer |
| `src/ui/workspace.rs` | the Omarchy status line leaves out "enter details" for such a plan |
| `src/ui/plan_view_tests.rs` | headless tests in every look |
| `assets/i18n/*.po`, `tabletist.pot` | nine new messages, Russian and Brazilian Portuguese |
| `docs/src/content/docs/sql-editor.md` | the Plans section says what SQLite shows |

Commands run from the worktree root. Cargo is `~/.cargo/bin/cargo` (the mise shim fails here), with `CARGO_TARGET_DIR` at the worktree's own `target/`.

---

### Task 1: Read SQLite's rows into the plan

**Files:**
- Create: `crates/tabletist-db/src/plan/sqlite.rs`
- Modify: `crates/tabletist-db/src/plan.rs`
- Test: `crates/tabletist-db/src/plan/sqlite.rs` (its `tests` module), `crates/tabletist-db/tests/sqlite.rs`

- [ ] **Step 1: Write the failing tests**

The integration test, at the end of `crates/tabletist-db/tests/sqlite.rs`:

```diff
--- a/crates/tabletist-db/tests/sqlite.rs
+++ b/crates/tabletist-db/tests/sqlite.rs
@@ -4247,3 +4247,81 @@ async fn a_rolled_back_write_run_is_refused_on_a_read_only_session() {
         .await;
     assert!(matches!(refused, Err(Error::ReadOnly)), "{refused:?}");
 }
+
+#[tokio::test]
+async fn a_query_plan_reads_as_a_tree_of_steps() {
+    let dir = tempfile::tempdir().unwrap();
+    let path = dir.path().join("bookshop.db");
+    tabletist_db::fixtures::write_sqlite_bookshop(&path).unwrap();
+    let connection = Connection::connect_with(
+        &ConnectSpec::sqlite(&path),
+        &Secrets::default(),
+        &HostKeys::default(),
+        Access::ReadOnly,
+    )
+    .await
+    .unwrap();
+    let text = "EXPLAIN QUERY PLAN
+SELECT p.name AS publisher, count(*) AS covers
+  FROM book_covers c
+  JOIN books b ON b.id = c.book_id
+  JOIN publishers p ON p.id = b.publisher_id
+ WHERE c.kind = 'ebook'
+   AND b.id IN (SELECT oi.book_id FROM order_items oi
+                  JOIN orders o ON o.id = oi.order_id)
+ GROUP BY p.name
+ ORDER BY covers DESC";
+    let outcome = run(&connection, text).await.unwrap();
+    let StatementOutcome::Rows {
+        columns,
+        rows,
+        truncated,
+        ..
+    } = &outcome.results[0].outcome
+    else {
+        panic!("{outcome:?}");
+    };
+    let tabletist_db::plan::ResultPlan::Plan { plan, text } =
+        tabletist_db::plan::read_result(Dialect::Sqlite, columns, rows, *truncated)
+    else {
+        panic!("no plan in {columns:?} {rows:?}");
+    };
+    assert!(plan.shape_only());
+    let shape: Vec<(&str, usize)> = plan
+        .nodes
+        .iter()
+        .map(|node| (&*node.operation, node.depth))
+        .collect();
+    assert_eq!(
+        shape,
+        [
+            ("SEARCH", 0),
+            ("LIST SUBQUERY 1", 0),
+            ("SCAN", 1),
+            ("SEARCH", 1),
+            ("SEARCH", 0),
+            ("REUSE LIST SUBQUERY 1", 0),
+            ("SEARCH", 0),
+            ("USE TEMP B-TREE FOR GROUP BY", 0),
+            ("USE TEMP B-TREE FOR ORDER BY", 0),
+        ],
+        "{text}"
+    );
+    assert_eq!(plan.nodes[2].target, "oi");
+    assert!(text.starts_with("QUERY PLAN\n|--SEARCH c USING "), "{text}");
+    // SQLite's plain EXPLAIN is its program, not a plan: the grid shows it.
+    let outcome = run(&connection, "EXPLAIN SELECT 1").await.unwrap();
+    let StatementOutcome::Rows {
+        columns,
+        rows,
+        truncated,
+        ..
+    } = &outcome.results[0].outcome
+    else {
+        panic!("{outcome:?}");
+    };
+    assert_eq!(
+        tabletist_db::plan::read_result(Dialect::Sqlite, columns, rows, *truncated),
+        tabletist_db::plan::ResultPlan::None
+    );
+}
```

The unit tests are the `tests` module of the new file, below in Step 3; write that file's `#[cfg(test)] mod tests` first, with `mod sqlite;` added to `plan.rs`.

- [ ] **Step 2: Run them to see them fail**

Run: `~/.cargo/bin/cargo test --locked -p tabletist-db --lib plan::sqlite`
Expected: a compile error, `cannot find function \`read_result\`` / `cannot find type \`Engine\`` in `plan/sqlite.rs`.

- [ ] **Step 3: Write the reader**

`crates/tabletist-db/src/plan/sqlite.rs`, whole:

```rust
//! SQLite's `EXPLAIN QUERY PLAN`: a row per step, with its id, its
//! parent's id (0 at the top) and SQLite's words for it. Read into a
//! [`Plan`] with no numbers, and drawn as text the way SQLite's own shell
//! draws it.

use super::{Engine, Node, Plan, ResultPlan};
use crate::{ColumnMeta, Value};

/// The columns SQLite answers `EXPLAIN QUERY PLAN` with. The third holds
/// numbers in recent versions that SQLite does not document: not read.
const COLUMNS: [&str; 4] = ["id", "parent", "notused", "detail"];

/// Reads a statement's rows as SQLite's plan: its four columns by name, an
/// id and a parent that are whole numbers, and words for each step.
pub(super) fn read_result(
    columns: &[ColumnMeta],
    rows: &[Vec<Value>],
    truncated: bool,
) -> ResultPlan {
    let named = columns.len() == COLUMNS.len()
        && columns
            .iter()
            .zip(COLUMNS)
            .all(|(column, name)| column.name == name);
    if !named || rows.is_empty() {
        return ResultPlan::None;
    }
    if truncated {
        return ResultPlan::Cut;
    }
    let mut steps = Vec::with_capacity(rows.len());
    for row in rows {
        match row.as_slice() {
            [Value::Int(id), Value::Int(parent), _, Value::Text(detail)] => {
                steps.push(Step {
                    id: *id,
                    parent: *parent,
                    detail,
                });
            }
            _ => return ResultPlan::None,
        }
    }
    let plan = read(&steps);
    let text = drawn(&plan);
    ResultPlan::Plan { plan, text }
}

/// One row of the plan.
struct Step<'a> {
    id: i64,
    parent: i64,
    detail: &'a str,
}

/// The steps as a tree: each under the step whose id is its parent, in the
/// order SQLite wrote them. A step whose parent is not among them (0) is
/// at the top; so is one only a loop of parents reaches, so none is lost.
fn read(steps: &[Step<'_>]) -> Plan {
    let mut plan = Plan {
        engine: Engine::Sqlite,
        ..Plan::default()
    };
    let mut placed = vec![false; steps.len()];
    let top = |step: &Step<'_>| !steps.iter().any(|other| other.id == step.parent);
    for at in 0..steps.len() {
        if !placed[at] && top(&steps[at]) {
            place(steps, &mut placed, at, None, &mut plan.nodes);
        }
    }
    while let Some(at) = placed.iter().position(|placed| !placed) {
        place(steps, &mut placed, at, None, &mut plan.nodes);
    }
    plan.measure()
}

/// Puts step `at` under the node `parent`, and its own steps under it.
fn place(
    steps: &[Step<'_>],
    placed: &mut [bool],
    at: usize,
    parent: Option<usize>,
    nodes: &mut Vec<Node>,
) {
    placed[at] = true;
    let index = nodes.len();
    let (operation, target) = split(steps[at].detail);
    let depth = parent.map_or(0, |parent| nodes[parent].depth + 1);
    nodes.push(Node {
        operation,
        target,
        parent,
        depth,
        ..Node::default()
    });
    if let Some(parent) = parent {
        nodes[parent].children.push(index);
    }
    let id = steps[at].id;
    for child in 0..steps.len() {
        if !placed[child] && steps[child].parent == id {
            place(steps, placed, child, Some(index), nodes);
        }
    }
}

/// A step's words as the tree shows them: `SCAN` and `SEARCH` apart from
/// what they read ("c USING COVERING INDEX …"), any other step whole.
fn split(detail: &str) -> (String, String) {
    for verb in ["SCAN", "SEARCH"] {
        if let Some(rest) = detail
            .strip_prefix(verb)
            .and_then(|rest| rest.strip_prefix(' '))
        {
            return (verb.to_owned(), rest.to_owned());
        }
    }
    (detail.to_owned(), String::new())
}

/// The plan as SQLite's shell draws it, for Raw and Copy plan:
///
/// ```text
/// QUERY PLAN
/// |--LIST SUBQUERY 1
/// |  `--SCAN oi
/// `--SEARCH b USING INTEGER PRIMARY KEY (rowid=?)
/// ```
fn drawn(plan: &Plan) -> String {
    let mut text = String::from("QUERY PLAN");
    for (at, node) in plan.nodes.iter().enumerate() {
        text.push('\n');
        let mut above = Vec::new();
        let mut up = node.parent;
        while let Some(parent) = up {
            above.push(parent);
            up = plan.nodes[parent].parent;
        }
        for &parent in above.iter().rev() {
            text.push_str(if last(plan, parent) { "   " } else { "|  " });
        }
        text.push_str(if last(plan, at) { "`--" } else { "|--" });
        text.push_str(&node.operation);
        if !node.target.is_empty() {
            text.push(' ');
            text.push_str(&node.target);
        }
    }
    text
}

/// Whether node `at` is the last of its siblings, the top steps counting
/// as siblings.
fn last(plan: &Plan, at: usize) -> bool {
    match plan.nodes[at].parent {
        Some(parent) => plan.nodes[parent].children.last() == Some(&at),
        None => !plan.nodes[at + 1..]
            .iter()
            .any(|node| node.parent.is_none()),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::ValueKind;

    /// The Bookshop's covers by publisher, as SQLite's shell drew its
    /// plan.
    const DRAWN: &str = "QUERY PLAN
|--SEARCH c USING COVERING INDEX book_covers_book_id_kind (book_id=? AND kind=?)
|--LIST SUBQUERY 1
|  |--SCAN oi
|  `--SEARCH o USING INTEGER PRIMARY KEY (rowid=?)
|--SEARCH b USING INTEGER PRIMARY KEY (rowid=?)
|--REUSE LIST SUBQUERY 1
|--SEARCH p USING INTEGER PRIMARY KEY (rowid=?)
|--USE TEMP B-TREE FOR GROUP BY
`--USE TEMP B-TREE FOR ORDER BY";

    /// Its rows, as `EXPLAIN QUERY PLAN` answers them.
    const STEPS: [(i64, i64, i64, &str); 9] = [
        (
            7,
            0,
            45,
            "SEARCH c USING COVERING INDEX book_covers_book_id_kind (book_id=? AND kind=?)",
        ),
        (12, 0, 0, "LIST SUBQUERY 1"),
        (15, 12, 216, "SCAN oi"),
        (17, 12, 45, "SEARCH o USING INTEGER PRIMARY KEY (rowid=?)"),
        (36, 0, 45, "SEARCH b USING INTEGER PRIMARY KEY (rowid=?)"),
        (40, 0, 0, "REUSE LIST SUBQUERY 1"),
        (46, 0, 45, "SEARCH p USING INTEGER PRIMARY KEY (rowid=?)"),
        (49, 0, 0, "USE TEMP B-TREE FOR GROUP BY"),
        (84, 0, 0, "USE TEMP B-TREE FOR ORDER BY"),
    ];

    fn columns() -> Vec<ColumnMeta> {
        COLUMNS
            .iter()
            .map(|name| ColumnMeta {
                name: (*name).to_owned(),
                type_name: String::new(),
                kind: ValueKind::Other,
            })
            .collect()
    }

    fn rows(steps: &[(i64, i64, i64, &str)]) -> Vec<Vec<Value>> {
        steps
            .iter()
            .map(|&(id, parent, notused, detail)| {
                vec![
                    Value::Int(id),
                    Value::Int(parent),
                    Value::Int(notused),
                    Value::Text(detail.into()),
                ]
            })
            .collect()
    }

    fn plan_of(steps: &[(i64, i64, i64, &str)]) -> (Plan, String) {
        match read_result(&columns(), &rows(steps), false) {
            ResultPlan::Plan { plan, text } => (plan, text),
            other => panic!("no plan: {other:?}"),
        }
    }

    fn names(plan: &Plan) -> Vec<(&str, &str, usize, Option<usize>)> {
        plan.nodes
            .iter()
            .map(|node| (&*node.operation, &*node.target, node.depth, node.parent))
            .collect()
    }

    #[test]
    fn each_step_hangs_under_its_parent() {
        let (plan, _) = plan_of(&STEPS);
        assert_eq!(plan.engine, Engine::Sqlite);
        assert_eq!(
            names(&plan),
            [
                (
                    "SEARCH",
                    "c USING COVERING INDEX book_covers_book_id_kind (book_id=? AND kind=?)",
                    0,
                    None
                ),
                ("LIST SUBQUERY 1", "", 0, None),
                ("SCAN", "oi", 1, Some(1)),
                (
                    "SEARCH",
                    "o USING INTEGER PRIMARY KEY (rowid=?)",
                    1,
                    Some(1)
                ),
                ("SEARCH", "b USING INTEGER PRIMARY KEY (rowid=?)", 0, None),
                ("REUSE LIST SUBQUERY 1", "", 0, None),
                ("SEARCH", "p USING INTEGER PRIMARY KEY (rowid=?)", 0, None),
                ("USE TEMP B-TREE FOR GROUP BY", "", 0, None),
                ("USE TEMP B-TREE FOR ORDER BY", "", 0, None),
            ]
        );
        assert_eq!(plan.nodes[1].children, [2, 3]);
    }

    #[test]
    fn a_step_has_no_numbers_and_nothing_is_marked_or_folded() {
        let (plan, _) = plan_of(&STEPS);
        assert!(plan.shape_only());
        assert!(!plan.analyzed());
        assert!(!plan.timed);
        assert_eq!(plan.total, 0.0);
        assert_eq!(plan.hottest, None);
        for node in 0..plan.nodes.len() {
            assert_eq!(plan.nodes[node].estimate, None);
            assert!(!plan.far_off(node));
            assert!(!plan.starts_folded(node));
        }
    }

    #[test]
    fn the_text_is_drawn_as_sqlite_s_shell_draws_it() {
        let (_, text) = plan_of(&STEPS);
        assert_eq!(text, DRAWN);
    }

    #[test]
    fn a_parent_drawn_last_keeps_no_rule_down_its_children() {
        let (_, text) = plan_of(&[
            (2, 0, 0, "CO-ROUTINE recent"),
            (6, 2, 216, "SCAN orders"),
            (22, 2, 0, "USE TEMP B-TREE FOR ORDER BY"),
            (34, 0, 0, "MERGE (UNION ALL)"),
            (36, 34, 0, "LEFT"),
            (38, 36, 216, "SCAN authors"),
        ]);
        assert_eq!(
            text,
            "QUERY PLAN
|--CO-ROUTINE recent
|  |--SCAN orders
|  `--USE TEMP B-TREE FOR ORDER BY
`--MERGE (UNION ALL)
   `--LEFT
      `--SCAN authors"
        );
    }

    #[test]
    fn a_step_whose_parent_is_missing_or_a_loop_is_kept_at_the_top() {
        let (plan, _) = plan_of(&[
            (3, 99, 0, "SCAN a"),
            (5, 6, 0, "SCAN b"),
            (6, 5, 0, "SCAN c"),
        ]);
        assert_eq!(
            names(&plan),
            [
                ("SCAN", "a", 0, None),
                ("SCAN", "b", 0, None),
                ("SCAN", "c", 1, Some(1)),
            ]
        );
    }

    #[test]
    fn only_steps_in_sqlite_s_four_columns_are_a_plan() {
        let rows = rows(&STEPS);
        assert_eq!(read_result(&columns(), &rows, true), ResultPlan::Cut);
        assert_eq!(read_result(&columns(), &[], false), ResultPlan::None);
        let mut renamed = columns();
        renamed[3].name = "details".to_owned();
        assert_eq!(read_result(&renamed, &rows, false), ResultPlan::None);
        assert_eq!(read_result(&columns()[..3], &rows, false), ResultPlan::None);
        // A row of another shape: a text id, or no words.
        let mut odd = rows.clone();
        odd[1][0] = Value::Text("12".into());
        assert_eq!(read_result(&columns(), &odd, false), ResultPlan::None);
        let mut odd = rows;
        odd[0][3] = Value::Null;
        assert_eq!(read_result(&columns(), &odd, false), ResultPlan::None);
    }
}
```

And in `crates/tabletist-db/src/plan.rs`:

```diff
--- a/crates/tabletist-db/src/plan.rs
+++ b/crates/tabletist-db/src/plan.rs
@@ -1,10 +1,12 @@
 //! A query plan as PostgreSQL writes it, read from `EXPLAIN`'s text or
 //! JSON into one tree, with the numbers the plan view shows: each node's
 //! own time or cost, the node that takes most of it, and estimates that
-//! are far off.
+//! are far off. SQLite's `EXPLAIN QUERY PLAN` is read into the same tree,
+//! its steps alone.
 
 mod explain;
 mod json;
+mod sqlite;
 mod text;
 
 use crate::{ColumnMeta, Dialect, Value};
@@ -17,9 +19,20 @@ pub const FAR_OFF: f64 = 10.0;
 /// A branch under this share of the plan's weight starts folded.
 const FOLD_BELOW: f64 = 0.02;
 
+/// Whose plan it is: whose words its steps are in, and what it says.
+#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
+pub enum Engine {
+    /// Each node with its estimates, and with its times when analyzed.
+    #[default]
+    Postgres,
+    /// Each step's words alone: no costs, rows or times.
+    Sqlite,
+}
+
 /// One plan.
 #[derive(Debug, Clone, Default, PartialEq)]
 pub struct Plan {
+    pub engine: Engine,
     /// Every node in pre-order: the root first, each node before its
     /// children, each child after its elder siblings' whole branches.
     pub nodes: Vec<Node>,
@@ -438,6 +451,12 @@ impl Plan {
         })
     }
 
+    /// Whether the plan is its steps alone, with no number to show:
+    /// SQLite's.
+    pub fn shape_only(&self) -> bool {
+        self.engine == Engine::Sqlite
+    }
+
     /// Whether the plan ran (`EXPLAIN ANALYZE`): its rows are found, not
     /// guessed.
     pub fn analyzed(&self) -> bool {
@@ -628,7 +647,8 @@ pub enum ResultPlan {
     /// Not a plan: the grid shows them.
     #[default]
     None,
-    /// A plan, and its text as PostgreSQL wrote it (the JSON as it came).
+    /// A plan, and its text as PostgreSQL wrote it (the JSON as it came),
+    /// or as SQLite's shell draws SQLite's.
     Plan { plan: Plan, text: String },
     /// A text plan the row limit cut: the grid shows it, and says so.
     Cut,
@@ -636,8 +656,9 @@ pub enum ResultPlan {
 
 /// Reads a statement's rows, from a database of `dialect`, as a plan.
 /// PostgreSQL answers `EXPLAIN` in one column named `QUERY PLAN`: a row
-/// per line of text, or one cell of JSON. Other engines' plans are not
-/// read, even under a column of that name.
+/// per line of text, or one cell of JSON. SQLite answers `EXPLAIN QUERY
+/// PLAN` in four columns, a row per step. Other engines' plans are not
+/// read, even under columns of those names.
 pub fn read_result(
     dialect: Dialect,
     columns: &[ColumnMeta],
@@ -646,7 +667,8 @@ pub fn read_result(
 ) -> ResultPlan {
     match dialect {
         Dialect::Postgres => {}
-        Dialect::MySql | Dialect::Sqlite | Dialect::BigQuery | Dialect::DuckDb => {
+        Dialect::Sqlite => return sqlite::read_result(columns, rows, truncated),
+        Dialect::MySql | Dialect::BigQuery | Dialect::DuckDb => {
             return ResultPlan::None;
         }
     }
```

- [ ] **Step 4: Run the tests to see them pass**

Run: `~/.cargo/bin/cargo test --locked -p tabletist-db --lib plan:: && ~/.cargo/bin/cargo test --locked -p tabletist-db --test sqlite a_query_plan`
Expected: `test result: ok. 66 passed` (the plan tests, the 6 new among them), then `test result: ok. 1 passed`.

- [ ] **Step 5: Commit**

```bash
git add crates/tabletist-db/src/plan.rs crates/tabletist-db/src/plan/sqlite.rs crates/tabletist-db/tests/sqlite.rs
git commit -m "Read SQLite's EXPLAIN QUERY PLAN into the plan tree"
```

### Task 2: No details on a plan of steps alone

**Files:**
- Modify: `crates/tabletist-core/src/plan_view.rs`

- [ ] **Step 1: Write the failing test**

```diff
--- a/crates/tabletist-core/src/plan_view.rs
+++ b/crates/tabletist-core/src/plan_view.rs
@@ -206,6 +208,20 @@ mod tests {
         assert_eq!(view.details, None);
     }
 
+    #[test]
+    fn a_plan_of_steps_alone_opens_no_details() {
+        let plan = Plan {
+            engine: tabletist_db::plan::Engine::Sqlite,
+            ..plan()
+        };
+        let mut view = PlanView {
+            cursor: 3,
+            ..PlanView::default()
+        };
+        view.apply(&plan, PlanKey::Details);
+        assert_eq!(view.details, None);
+    }
+
     #[test]
     fn clicks_move_the_cursor_and_fold() {
         let plan = plan();
```

- [ ] **Step 2: Run it to see it fail**

Run: `~/.cargo/bin/cargo test --locked -p tabletist-core --lib plan_view::tests::a_plan_of_steps_alone_opens_no_details`
Expected: FAIL, `assertion left == right failed: left: Some(3) right: None`.

- [ ] **Step 3: Write the code**

```diff
--- a/crates/tabletist-core/src/plan_view.rs
+++ b/crates/tabletist-core/src/plan_view.rs
@@ -101,6 +101,8 @@ impl PlanView {
             }
             PlanKey::Fold if branch => self.flip(self.cursor),
             PlanKey::Fold => {}
+            // A plan of steps alone has nothing more to show of one.
+            PlanKey::Details if plan.shape_only() => {}
             PlanKey::Details => {
                 self.details = (self.details != Some(self.cursor)).then_some(self.cursor);
             }
```

- [ ] **Step 4: Run the tests to see them pass**

Run: `~/.cargo/bin/cargo test --locked -p tabletist-core --lib plan_view::`
Expected: `test result: ok.`, no failures.

- [ ] **Step 5: Commit**

```bash
git add crates/tabletist-core/src/plan_view.rs
git commit -m "Open no details on a plan of steps alone"
```

### Task 3: Draw SQLite's plan with no numbers

**Files:**
- Modify: `src/ui/plan_view.rs`, `src/ui/workspace.rs`, `assets/i18n/pt-BR.po`, `assets/i18n/ru.po`, `assets/i18n/tabletist.pot`, `docs/src/content/docs/sql-editor.md`
- Test: `src/ui/plan_view_tests.rs`

- [ ] **Step 1: Write the failing tests**

At the end of `src/ui/plan_view_tests.rs`. The test window is short, so they check only the lines in view.

```diff
--- a/src/ui/plan_view_tests.rs
+++ b/src/ui/plan_view_tests.rs
@@ -1171,3 +1171,196 @@ fn only_the_lines_in_view_are_built() {
     // A scan has no lines of its own: its details are their padding.
     assert!(next.top() - scan.top() > line + 6.0, "{scan:?} {next:?}");
 }
+
+/// SQLite's answer to `EXPLAIN QUERY PLAN` for the Bookshop's covers by
+/// publisher: a row per step, its id, its parent's and its words.
+fn sqlite_steps() -> StatementOutcome {
+    let steps: [(i64, i64, &str); 9] = [
+        (
+            7,
+            0,
+            "SEARCH c USING COVERING INDEX book_covers_book_id_kind (book_id=? AND kind=?)",
+        ),
+        (12, 0, "LIST SUBQUERY 1"),
+        (15, 12, "SCAN oi"),
+        (17, 12, "SEARCH o USING INTEGER PRIMARY KEY (rowid=?)"),
+        (36, 0, "SEARCH b USING INTEGER PRIMARY KEY (rowid=?)"),
+        (40, 0, "REUSE LIST SUBQUERY 1"),
+        (46, 0, "SEARCH p USING INTEGER PRIMARY KEY (rowid=?)"),
+        (49, 0, "USE TEMP B-TREE FOR GROUP BY"),
+        (84, 0, "USE TEMP B-TREE FOR ORDER BY"),
+    ];
+    let column = |name: &str| ColumnMeta {
+        name: name.to_owned(),
+        type_name: String::new(),
+        kind: ValueKind::Other,
+    };
+    StatementOutcome::Rows {
+        columns: ["id", "parent", "notused", "detail"].map(column).to_vec(),
+        rows: steps
+            .iter()
+            .map(|&(id, parent, detail)| {
+                vec![
+                    Value::Int(id),
+                    Value::Int(parent),
+                    Value::Int(0),
+                    Value::Text(detail.into()),
+                ]
+            })
+            .collect(),
+        truncated: false,
+        origins: Vec::new(),
+    }
+}
+
+/// How SQLite's shell draws [`sqlite_steps`].
+const SQLITE_DRAWN: &str = "QUERY PLAN
+|--SEARCH c USING COVERING INDEX book_covers_book_id_kind (book_id=? AND kind=?)
+|--LIST SUBQUERY 1
+|  |--SCAN oi
+|  `--SEARCH o USING INTEGER PRIMARY KEY (rowid=?)
+|--SEARCH b USING INTEGER PRIMARY KEY (rowid=?)
+|--REUSE LIST SUBQUERY 1
+|--SEARCH p USING INTEGER PRIMARY KEY (rowid=?)
+|--USE TEMP B-TREE FOR GROUP BY
+`--USE TEMP B-TREE FOR ORDER BY";
+
+/// A SQL editor on SQLite in `look` that ran a typed `EXPLAIN QUERY PLAN`
+/// and got [`sqlite_steps`], with Results holding the keys.
+fn ran_on_sqlite(look: Look) -> (Harness, ConnTabId) {
+    let mut harness = Harness::new();
+    harness.set_look(look);
+    let tab = harness.connect_fake();
+    harness.app.workspace_mut(tab).unwrap().driver = Driver::Sqlite;
+    harness.press(Key::T, Modifiers::COMMAND);
+    harness.frame(vec![egui::Event::Paste(
+        "EXPLAIN QUERY PLAN SELECT 1".into(),
+    )]);
+    harness.settle();
+    harness.press(Key::Enter, Modifiers::COMMAND);
+    harness.answer_sql(Ok(script_outcome(vec![sqlite_steps()])), None);
+    harness.settle();
+    harness.leave_editor();
+    harness.app.apply(Action::GridKeys(tab));
+    harness.settle();
+    (harness, tab)
+}
+
+/// Whether any run of painted text holds `text`.
+fn painted_with(harness: &mut Harness, text: &str) -> bool {
+    harness.settle();
+    harness
+        .painted
+        .iter()
+        .any(|(painted, _)| painted.contains(text))
+}
+
+#[test]
+fn a_sqlite_plan_draws_its_steps_and_no_numbers() {
+    for look in Look::ALL {
+        let (mut harness, _tab) = ran_on_sqlite(look);
+        let said = |text: &str| {
+            if look.terminal {
+                text.to_lowercase()
+            } else {
+                text.to_owned()
+            }
+        };
+        let note = if look.terminal {
+            "no costs, rows or times, nothing ran · scan reads a whole table, search reads part of it through an index"
+        } else {
+            "SQLite's plan has no costs, rows or times: nothing ran."
+        };
+        for text in [
+            "SEARCH".to_owned(),
+            "c USING COVERING INDEX book_covers_book_id_kind (book_id=? AND kind=?)".to_owned(),
+            "LIST SUBQUERY 1".to_owned(),
+            "oi".to_owned(),
+            said("Steps"),
+            "9".to_owned(),
+            note.to_owned(),
+            said("Plan · statement at line 1 · 14 ms"),
+        ] {
+            assert!(
+                shows(&mut harness, &text),
+                "{text} in {}: {:?}",
+                look.name,
+                labels(&harness.settle())
+            );
+        }
+        for text in [
+            "Cost (self)",
+            "Self cost",
+            "Rows (est.)",
+            "Width",
+            "Where the cost goes",
+        ] {
+            assert!(!shows(&mut harness, &said(text)), "{text} in {}", look.name);
+        }
+        // No step has details: no hint offers them, in the footer or in
+        // the terminal's mode line.
+        assert!(!painted_with(&mut harness, "details"), "{}", look.name);
+        assert!(!harness.has("Row 1"), "{}", look.name);
+    }
+}
+
+#[test]
+fn a_sqlite_plan_walks_and_folds_but_opens_no_details() {
+    for look in Look::ALL {
+        let (mut harness, tab) = ran_on_sqlite(look);
+        if look.terminal {
+            type_keys(&mut harness, "j");
+        } else {
+            harness.press(Key::ArrowDown, Modifiers::NONE);
+        }
+        assert_eq!(sql(&harness, tab).plan_view.cursor, 1, "{}", look.name);
+        harness.press(Key::Enter, Modifiers::NONE);
+        assert_eq!(sql(&harness, tab).plan_view.details, None, "{}", look.name);
+        if look.terminal {
+            type_keys(&mut harness, "h");
+        } else {
+            harness.press(Key::ArrowLeft, Modifiers::NONE);
+        }
+        assert!(!shows(&mut harness, "oi"), "{} folds", look.name);
+        assert!(shows(&mut harness, "2 steps inside"), "{}", look.name);
+    }
+}
+
+#[test]
+fn raw_shows_sqlite_s_drawing_and_copy_takes_all_of_it() {
+    for look in Look::ALL {
+        let (mut harness, tab) = ran_on_sqlite(look);
+        let id = sql(&harness, tab).id;
+        harness.app.apply(Action::PlanKey {
+            tab,
+            id,
+            key: PlanKey::Raw,
+        });
+        assert!(
+            painted_with(
+                &mut harness,
+                "|  `--SEARCH o USING INTEGER PRIMARY KEY (rowid=?)"
+            ),
+            "{}",
+            look.name
+        );
+        if !look.terminal {
+            assert!(shows(
+                &mut harness,
+                "The plan as SQLite's shell draws it. Select to copy part of it."
+            ));
+        }
+        harness.copied = None;
+        if look.terminal {
+            type_keys(&mut harness, "yy");
+        } else {
+            harness.copy(false);
+        }
+        assert_eq!(
+            harness.copied.as_deref(),
+            Some(SQLITE_DRAWN),
+            "{}",
+            look.name
+        );
+    }
+}
```

- [ ] **Step 2: Run them to see them fail**

Run: `~/.cargo/bin/cargo test --locked --lib plan_view_tests::`
Expected: FAIL in all three `sqlite` tests: no "Steps" strip and the Cost (self) column drawn, "2 cheap operations inside" for the folded branch, and Raw's footer naming PostgreSQL.

- [ ] **Step 3: Draw it**

`src/ui/plan_view.rs`:

```diff
--- a/src/ui/plan_view.rs
+++ b/src/ui/plan_view.rs
@@ -1,7 +1,9 @@
 //! A plan in Results: PostgreSQL's `EXPLAIN` as a tree of its operations,
 //! each with its own time (or cost), the node that takes most of it and
 //! the estimates far off marked, branches folding; or its text as
-//! PostgreSQL wrote it.
+//! PostgreSQL wrote it. SQLite's `EXPLAIN QUERY PLAN` as the same tree of
+//! its steps alone, with no numbers; or its text as SQLite's shell draws
+//! it.
 
 use crate::plan_view::{PlanKey, PlanView};
 use egui::{Color32, CornerRadius, Rect, Sense, Ui, WidgetInfo, pos2, vec2};
@@ -103,6 +105,17 @@ struct Columns {
 }
 
 impl Columns {
+    /// A plan of steps alone: the names to `right`, and no numbers.
+    fn names_only(right: f32) -> Self {
+        Self {
+            names: right,
+            value: right,
+            bar: None,
+            rows: right,
+            estimate: right,
+        }
+    }
+
     /// The columns of a line from `left` to `right`.
     fn of(look: &Look, left: f32, right: f32) -> Self {
         let (value_width, bar_width, rows_width, estimate_width) = widths(look);
@@ -247,7 +260,15 @@ fn summary(ui: &mut Ui, rect: Rect, plan: &Plan, analyzed: bool, paint: Paint<'_
         after: None,
     };
     let mut stats: Vec<Stat> = Vec::new();
-    if analyzed {
+    let shape_only = plan.shape_only();
+    if shape_only {
+        stats.push(stat(
+            // Translators: a figure over a query plan's tree: how many
+            // steps the plan has.
+            msgid("Steps"),
+            numbers::number(locale, plan.nodes.len() as u64),
+        ));
+    } else if analyzed {
         if let Some(execution) = plan
             .execution_ms
             .or_else(|| root.actual.and_then(|actual| actual.total_ms))
@@ -370,8 +391,30 @@ fn summary(ui: &mut Ui, rect: Rect, plan: &Plan, analyzed: bool, paint: Paint<'_
     };
     if !analyzed {
         // That nothing ran, and how to run it: cut to leave the bar its
-        // least where the first sentence still fits whole.
-        let (first, second) = if look.terminal {
+        // least where the first sentence still fits whole. A plan of steps
+        // alone has no bar: what it lacks, and what its two reads mean.
+        let (first, second) = if shape_only && look.terminal {
+            (
+                paint.said(gettext(locale, "No costs, rows or times, nothing ran")),
+                paint.said(gettext(
+                    locale,
+                    "scan reads a whole table, search reads part of it through an index",
+                )),
+            )
+        } else if shape_only {
+            (
+                gettext(
+                    locale,
+                    "SQLite's plan has no costs, rows or times: nothing ran.",
+                )
+                .into_owned(),
+                gettext(
+                    locale,
+                    "SCAN reads a whole table; SEARCH reads part of it through an index.",
+                )
+                .into_owned(),
+            )
+        } else if look.terminal {
             (
                 paint.said(gettext(locale, "Estimates only, nothing ran")),
                 paint.said(gettext(locale, "EXPLAIN ANALYZE measures")),
@@ -387,7 +430,7 @@ fn summary(ui: &mut Ui, rect: Rect, plan: &Plan, analyzed: bool, paint: Paint<'_
             )
         };
         let room = strip.room();
-        let room = if width(&first) <= room - strip.gap - bar_least {
+        let room = if !shape_only && width(&first) <= room - strip.gap - bar_least {
             room - strip.gap - bar_least
         } else {
             room
@@ -420,7 +463,7 @@ fn summary(ui: &mut Ui, rect: Rect, plan: &Plan, analyzed: bool, paint: Paint<'_
     // The bar and its label go together where the bar would be shorter
     // than its least.
     let room = strip.room();
-    if room < bar_least {
+    if shape_only || room < bar_least {
         return;
     }
     let x = strip.take(ui, room);
@@ -562,6 +605,24 @@ pub(super) fn tree_note(look: &Look, locale: Locale, timed: bool) -> Note {
     }
 }
 
+/// The footer words of a tree of steps alone: what it shows.
+pub(super) fn steps_note(look: &Look, locale: Locale) -> Note {
+    let first = if look.terminal {
+        gettext(locale, "The steps SQLite chose, in its own words").to_lowercase()
+    } else {
+        gettext(
+            locale,
+            "The steps SQLite chose, in its own words, each under the step it belongs to.",
+        )
+        .into_owned()
+    };
+    Note {
+        first,
+        second: None,
+        joint: "",
+    }
+}
+
 /// A node's colour on the bars: the hottest red, a far-off estimate
 /// yellow, the rest a light grey (in the terminal, its faint colour).
 fn bar_color(plan: &Plan, node: usize, paint: Paint<'_>) -> Color32 {
@@ -636,7 +697,12 @@ fn tree(
         ui.painter()
             .rect_filled(header, CornerRadius::ZERO, palette.panel);
     }
-    let columns = Columns::of(look, header.left(), header.right() - side);
+    let shape_only = plan.shape_only();
+    let columns = if shape_only {
+        Columns::names_only(header.right() - side)
+    } else {
+        Columns::of(look, header.left(), header.right() - side)
+    };
     let center = header.center().y;
     let value_name = match (look.terminal, plan.timed) {
         (true, true) => msgid("Self time"),
@@ -665,13 +731,19 @@ fn tree(
         header.left() + side,
         center,
     );
-    widgets::paint_text_right(ui, columns.value, center, head(value_name));
-    widgets::paint_text_right(ui, columns.rows, center, head(rows_name));
-    widgets::paint_text_right(ui, columns.estimate, center, head(estimate_name));
+    if !shape_only {
+        widgets::paint_text_right(ui, columns.value, center, head(value_name));
+        widgets::paint_text_right(ui, columns.rows, center, head(rows_name));
+        widgets::paint_text_right(ui, columns.estimate, center, head(estimate_name));
+    }
     widgets::hline(ui, header.x_range(), header.bottom() - 0.5, palette.outline);
     // The footer: what the numbers are, and the keys.
     let footer = Rect::from_min_max(pos2(rect.left(), rect.bottom() - footer_height), rect.max);
-    let note = tree_note(look, locale, plan.timed);
+    let note = if shape_only {
+        steps_note(look, locale)
+    } else {
+        tree_note(look, locale, plan.timed)
+    };
     let keys = |command| {
         crate::ui::keys::written(ui.ctx(), look, command)
             .as_str()
@@ -680,7 +752,7 @@ fn tree(
     // Both keys of a pair: ↑ ↓, ← →; the terminal's keymap writes its
     // pairs as one (j/k).
     let pair = |command| crate::ui::keys::written_all(ui.ctx(), look, command).replace(", ", " ");
-    let hints: Vec<(String, Msgid)> = if look.terminal {
+    let mut hints: Vec<(String, Msgid)> = if look.terminal {
         let ends = format!("{}/{}", keys(Command::PlanTop), keys(Command::PlanBottom));
         vec![
             (pair(Command::MoveInPlan), msgid("move")),
@@ -699,6 +771,10 @@ fn tree(
             (keys(Command::ShowPlanRaw), msgid("raw")),
         ]
     };
+    // A step has no details to open.
+    if shape_only {
+        hints.retain(|(_, word)| *word != msgid("details"));
+    }
     // Where the footer is short of room, the hints least wanted go first.
     let drops = if look.terminal {
         [msgid("first, last"), msgid("fold")]
@@ -963,7 +1039,9 @@ fn draw_line(
     let sub = if folded && branch {
         let count = plan.descendants(node);
         // Each pair written in its own ngettext call, so both are extracted.
-        let inside = if plan.timed {
+        let inside = if plan.shape_only() {
+            ngettext(locale, "{count} step inside", "{count} steps inside", count)
+        } else if plan.timed {
             ngettext(
                 locale,
                 "{count} fast operation inside",
@@ -1055,7 +1133,10 @@ fn draw_line(
         widgets::announce(ui, at.intersect(names), &mark);
         x += width + mark_gap;
     }
-    // The numbers.
+    // The numbers: none for a step alone.
+    if plan.shape_only() {
+        return twisty;
+    }
     let hot = plan.hottest == Some(node);
     let value = if plan.timed {
         item.self_ms.map(|value| ms(locale, value))
@@ -1297,12 +1378,19 @@ fn raw(ui: &mut Ui, rect: Rect, shown: &Shown<'_>, paint: Paint<'_>) -> bool {
         })
         .inner;
     if let Some(footer) = footer {
-        let note = Note {
-            first: gettext(
+        let first = if shown.plan.shape_only() {
+            gettext(
+                locale,
+                "The plan as SQLite's shell draws it. Select to copy part of it.",
+            )
+        } else {
+            gettext(
                 locale,
                 "The plan as PostgreSQL wrote it. Select to copy part of it.",
             )
-            .into_owned(),
+        };
+        let note = Note {
+            first: first.into_owned(),
             second: None,
             joint: "",
         };
```

`src/ui/workspace.rs` (the Omarchy status line):

```diff
--- a/src/ui/workspace.rs
+++ b/src/ui/workspace.rs
@@ -3425,6 +3425,11 @@ fn status_line(
     let plan_shown = workspace
         .active_sql_tab()
         .and_then(crate::ui::keys::shows_plan);
+    // A plan of steps alone (SQLite's) has no details to open.
+    let plan_details = workspace
+        .active_sql_tab()
+        .and_then(|sql| sql.shown_plan())
+        .is_some_and(|(plan, _)| !plan.shape_only());
     let (results_key, editor_key) = (key(Command::FocusResults), key(Command::PaneUp));
     egui::Panel::bottom(egui::Id::unique(("status-line", tab.0)))
         .exact_size(STATUS_LINE)
@@ -3535,7 +3540,7 @@ fn status_line(
                 // shown in Results: copies all of its text.
                 msgid("copy plan"),
             );
-            let plan_pairs: Vec<(Command, Msgid)> = match plan_mode {
+            let mut plan_pairs: Vec<(Command, Msgid)> = match plan_mode {
                 Some(true) => vec![
                     (
                         Command::OpenPlanDetails,
@@ -3562,6 +3567,9 @@ fn status_line(
                 ],
                 None => Vec::new(),
             };
+            if !plan_details {
+                plan_pairs.retain(|(command, _)| *command != Command::OpenPlanDetails);
+            }
             let plan_hints: Vec<(crate::keymap::Written, std::borrow::Cow<'_, str>)> = plan_pairs
                 .into_iter()
                 .map(|(command, word)| (key(command), word.say(locale)))
```

- [ ] **Step 4: Run the tests to see them pass**

Run: `~/.cargo/bin/cargo test --locked --lib plan_view`
Expected: `test result: ok. 44 passed; 0 failed` (the 41 plan view tests and the 3 new).

- [ ] **Step 5: The words: catalogs and docs**

Run: `assets/i18n/update.sh`, then fill the nine new messages in both catalogs as below (Russian has three plural forms), and run `assets/i18n/update.sh --check`.
Expected: `2924 translated messages.` for each catalog, and `--check` exits 0.

```diff
--- a/assets/i18n/ru.po
+++ b/assets/i18n/ru.po
@@ -7,7 +7,7 @@ msgid ""
 msgstr ""
 "Project-Id-Version: Tabletist\n"
 "Report-Msgid-Bugs-To: https://github.com/igor-alexandrov/tabletist/issues\n"
-"POT-Creation-Date: 2026-12-15 08:48-0500\n"
+"POT-Creation-Date: 2026-12-19 10:22-0500\n"
 "PO-Revision-Date: 2026-11-17 22:38-0500\n"
 "Last-Translator: Automatically generated\n"
 "Language-Team: none\n"
@@ -9146,6 +9146,10 @@ msgstr "Быстрые ветви сначала свёрнуты"
 msgid "Fast branches start folded."
 msgstr "Быстрые ветви сначала свёрнуты."
 
+#: src/ui/plan_view.rs
+msgid "No costs, rows or times, nothing ran"
+msgstr "Ни стоимости, ни строк, ни времени, ничего не выполнялось"
+
 #: src/ui/plan_view.rs
 msgid "Operation"
 msgstr "Операция"
@@ -9176,6 +9180,14 @@ msgstr "Строки (оц.)"
 msgid "Rows returned"
 msgstr "Возвращено строк"
 
+#: src/ui/plan_view.rs
+msgid "SCAN reads a whole table; SEARCH reads part of it through an index."
+msgstr "SCAN читает всю таблицу; SEARCH читает её часть через индекс."
+
+#: src/ui/plan_view.rs
+msgid "SQLite's plan has no costs, rows or times: nothing ran."
+msgstr "В плане SQLite нет стоимости, строк и времени: ничего не выполнялось."
+
 #: src/ui/plan_view.rs
 msgid "Self cost"
 msgstr "Своя стоимость"
@@ -9184,12 +9196,33 @@ msgstr "Своя стоимость"
 msgid "Self time"
 msgstr "Своё время"
 
+#. Translators: a figure over a query plan's tree: how many
+#. steps the plan has.
+#: src/ui/plan_view.rs
+msgid "Steps"
+msgstr "Шаги"
+
 #: src/ui/plan_view.rs
 msgid "The plan as PostgreSQL wrote it. Select to copy part of it."
 msgstr ""
 "План в том виде, в каком его вывел PostgreSQL. Выделите часть, чтобы "
 "скопировать её."
 
+#: src/ui/plan_view.rs
+msgid "The plan as SQLite's shell draws it. Select to copy part of it."
+msgstr ""
+"План так, как его рисует оболочка SQLite. Выделите, чтобы скопировать часть."
+
+#: src/ui/plan_view.rs
+msgid "The steps SQLite chose, in its own words"
+msgstr "Шаги, выбранные SQLite, её словами"
+
+#: src/ui/plan_view.rs
+msgid ""
+"The steps SQLite chose, in its own words, each under the step it belongs to."
+msgstr ""
+"Шаги, выбранные SQLite, её словами, каждый под шагом, к которому относится."
+
 #: src/ui/plan_view.rs
 msgctxt "duration"
 msgid "Time"
@@ -9255,6 +9288,10 @@ msgstr "свернуть, открыть"
 msgid "raw"
 msgstr "текст"
 
+#: src/ui/plan_view.rs
+msgid "scan reads a whole table, search reads part of it through an index"
+msgstr "scan читает всю таблицу, search читает её часть через индекс"
+
 #: src/ui/plan_view.rs
 #, rust-format
 msgid "{count} cheap operation inside"
@@ -9271,6 +9308,14 @@ msgstr[0] "{count} быстрая операция внутри"
 msgstr[1] "{count} быстрые операции внутри"
 msgstr[2] "{count} быстрых операций внутри"
 
+#: src/ui/plan_view.rs
+#, rust-format
+msgid "{count} step inside"
+msgid_plural "{count} steps inside"
+msgstr[0] "{count} шаг внутри"
+msgstr[1] "{count} шага внутри"
+msgstr[2] "{count} шагов внутри"
+
 #. Translators: a share, as in "92%".
 #: src/ui/plan_view.rs
 #, rust-format
```

```diff
--- a/assets/i18n/pt-BR.po
+++ b/assets/i18n/pt-BR.po
@@ -7,7 +7,7 @@ msgid ""
 msgstr ""
 "Project-Id-Version: Tabletist\n"
 "Report-Msgid-Bugs-To: https://github.com/igor-alexandrov/tabletist/issues\n"
-"POT-Creation-Date: 2026-12-15 08:48-0500\n"
+"POT-Creation-Date: 2026-12-19 10:22-0500\n"
 "PO-Revision-Date: 2026-11-19 16:11-0500\n"
 "Last-Translator: Automatically generated\n"
 "Language-Team: none\n"
@@ -9040,6 +9040,10 @@ msgstr "Ramos rápidos começam recolhidos"
 msgid "Fast branches start folded."
 msgstr "Ramos rápidos começam recolhidos."
 
+#: src/ui/plan_view.rs
+msgid "No costs, rows or times, nothing ran"
+msgstr "Sem custos, linhas ou tempos, nada foi executado"
+
 #: src/ui/plan_view.rs
 msgid "Operation"
 msgstr "Operação"
@@ -9070,6 +9074,15 @@ msgstr "Linhas (est.)"
 msgid "Rows returned"
 msgstr "Linhas retornadas"
 
+#: src/ui/plan_view.rs
+msgid "SCAN reads a whole table; SEARCH reads part of it through an index."
+msgstr "SCAN lê a tabela inteira; SEARCH lê parte dela por um índice."
+
+#: src/ui/plan_view.rs
+msgid "SQLite's plan has no costs, rows or times: nothing ran."
+msgstr ""
+"O plano do SQLite não tem custos, linhas nem tempos: nada foi executado."
+
 #: src/ui/plan_view.rs
 msgid "Self cost"
 msgstr "Custo próprio"
@@ -9078,11 +9091,33 @@ msgstr "Custo próprio"
 msgid "Self time"
 msgstr "Tempo próprio"
 
+#. Translators: a figure over a query plan's tree: how many
+#. steps the plan has.
+#: src/ui/plan_view.rs
+msgid "Steps"
+msgstr "Passos"
+
 #: src/ui/plan_view.rs
 msgid "The plan as PostgreSQL wrote it. Select to copy part of it."
 msgstr ""
 "O plano como o PostgreSQL o escreveu. Selecione para copiar parte dele."
 
+#: src/ui/plan_view.rs
+msgid "The plan as SQLite's shell draws it. Select to copy part of it."
+msgstr ""
+"O plano como o shell do SQLite o desenha. Selecione para copiar parte dele."
+
+#: src/ui/plan_view.rs
+msgid "The steps SQLite chose, in its own words"
+msgstr "Os passos que o SQLite escolheu, com as palavras dele"
+
+#: src/ui/plan_view.rs
+msgid ""
+"The steps SQLite chose, in its own words, each under the step it belongs to."
+msgstr ""
+"Os passos que o SQLite escolheu, com as palavras dele, cada um sob o passo a "
+"que pertence."
+
 #: src/ui/plan_view.rs
 msgctxt "duration"
 msgid "Time"
@@ -9148,6 +9183,10 @@ msgstr "recolher, abrir"
 msgid "raw"
 msgstr "texto"
 
+#: src/ui/plan_view.rs
+msgid "scan reads a whole table, search reads part of it through an index"
+msgstr "scan lê a tabela inteira, search lê parte dela por um índice"
+
 #: src/ui/plan_view.rs
 #, rust-format
 msgid "{count} cheap operation inside"
@@ -9162,6 +9201,13 @@ msgid_plural "{count} fast operations inside"
 msgstr[0] "{count} operação rápida dentro"
 msgstr[1] "{count} operações rápidas dentro"
 
+#: src/ui/plan_view.rs
+#, rust-format
+msgid "{count} step inside"
+msgid_plural "{count} steps inside"
+msgstr[0] "{count} passo dentro"
+msgstr[1] "{count} passos dentro"
+
 #. Translators: a share, as in "92%".
 #: src/ui/plan_view.rs
 #, rust-format
```

The template's diff is what `update.sh` writes; it is not typed.

`docs/src/content/docs/sql-editor.md`:

```diff
--- a/docs/src/content/docs/sql-editor.md
+++ b/docs/src/content/docs/sql-editor.md
@@ -115,7 +115,11 @@ The operation that takes the most is marked in red with its share ("92% of time"
 
 :look[Use Up and Down to move, Left and Right to fold and open, and Return (Enter on Windows and Linux) to see an operation's details. **Tree** (Ctrl+Cmd+1, Alt+1 on Windows and Linux) and **Raw** (Ctrl+Cmd+2, Alt+2) switch between the tree and the plan as PostgreSQL wrote it, and **Copy plan** (Cmd/Ctrl+C) copies all of it, or only the selected text in Raw. In the Omarchy look, with the keyboard on the results (Ctrl+J; Ctrl+K goes back to the script), the status line says PLAN: `j`/`k` move, `h`/`l` fold and open, `za` folds, `gg` and `G` go to the first and last line, `enter` shows an operation's details, `t` shows the tree, `r` the plan as PostgreSQL wrote it, and `yy` copies the plan.]{all}:look[Use :key[Up] and :key[Down] to move, :key[Left] and :key[Right] to fold and open, and :key[Return] to see an operation's details. **Tree** (:key[Ctrl+Cmd+1]) and **Raw** (:key[Ctrl+Cmd+2]) switch between the tree and the plan as PostgreSQL wrote it, and **Copy plan** (:key[Mod+C]) copies all of it, or only the selected text in Raw.]{mac}:look[Use :key[Up] and :key[Down] to move, :key[Left] and :key[Right] to fold and open, and :key[Enter] to see an operation's details. **Tree** (:key[Alt+1]) and **Raw** (:key[Alt+2]) switch between the tree and the plan as PostgreSQL wrote it, and **Copy plan** (:key[Ctrl+C]) copies all of it, or only the selected text in Raw.]{win linux}:look[With the keyboard on the results (:key[Ctrl+J]; :key[Ctrl+K] goes back to the script), the status line says PLAN. `j`/`k` move, `h`/`l` fold and open, `za` folds, `gg` and `G` go to the first and last line, and `enter` shows an operation's details. `t` shows the tree, `r` the plan as PostgreSQL wrote it, and `yy` copies the plan.]{omarchy}
 
-Text plans and `FORMAT JSON` plans both show as a tree. A text plan longer than the row limit shows as rows, with a note; where **Show all** is offered (a run that only read), it reads the plan as a tree. Only PostgreSQL results are read as plans.
+Text plans and `FORMAT JSON` plans both show as a tree. A text plan longer than the row limit shows as rows, with a note; where **Show all** is offered (a run that only read), it reads the plan as a tree.
+
+Run an `EXPLAIN QUERY PLAN` on SQLite and Results shows its steps as a tree, each under the step it belongs to, in SQLite's own words: `SCAN` reads a whole table and `SEARCH` reads part of it through an index. SQLite's plan has no costs, rows or times, so nothing is marked, nothing starts folded, and a step has no details to open. **Raw** shows the plan as SQLite's shell draws it, and **Copy plan** copies that text. SQLite's plain `EXPLAIN`, its program, shows as rows.
+
+Only PostgreSQL and SQLite results are read as plans.
 
 ## Format
```

- [ ] **Step 6: The whole check**

Run:
```bash
~/.cargo/bin/cargo fmt --all --check
~/.cargo/bin/cargo clippy --locked --workspace --all-targets -- -D warnings
RUSTDOCFLAGS='-D warnings' ~/.cargo/bin/cargo doc --locked --workspace --no-deps
~/.cargo/bin/cargo test --locked --workspace --all-targets --no-fail-fast
```
Expected: all clean. On this machine `tests/redis.rs` `a_connection_probes_the_server_and_names_itself` fails because the local server is Valkey, which names itself as such; it fails on main too, and CI runs Redis.

- [ ] **Step 7: Look at it**

A throwaway `both(...)` scene in `src/shots.rs` (never committed) that connects a fake SQLite session, runs `EXPLAIN QUERY PLAN` answered with the nine Bookshop steps, and renders Tree and Raw: compare by eye with `MacPlanSqlite`, `MacPlanSqliteRaw`, `OmarchyPlanSqlite`, `OmarchyPlanSqliteRaw`. Take the scene out before committing.

- [ ] **Step 8: Commit**

```bash
git add src/ui/plan_view.rs src/ui/workspace.rs src/ui/plan_view_tests.rs assets/i18n docs/src/content/docs/sql-editor.md
git commit -m "Draw SQLite's plan as a tree of its steps, with no numbers"
```

## Hand test on the SQLite Bookshop (for the PR)

Make the Bookshop file once (any SQLite shell): `sqlite3 bookshop.sqlite < crates/tabletist-db/fixtures/bookshop/sqlite.sql`, and add it as a SQLite connection. Then, in each look (macOS, Omarchy):

1. In a SQL editor run:
   ```sql
   EXPLAIN QUERY PLAN
   SELECT p.name AS publisher, count(*) AS covers
     FROM book_covers c
     JOIN books b ON b.id = c.book_id
     JOIN publishers p ON p.id = b.publisher_id
    WHERE c.kind = 'ebook'
      AND b.id IN (SELECT oi.book_id FROM order_items oi
                     JOIN orders o ON o.id = oi.order_id)
    GROUP BY p.name
    ORDER BY covers DESC;
   ```
   Results shows nine steps: `SEARCH c USING COVERING INDEX …` at the top, `LIST SUBQUERY 1` with `SCAN oi` and `SEARCH o …` under it, and the two `USE TEMP B-TREE` steps last. The strip says Steps 9 and that nothing ran; no Cost, Rows or Width column.
2. ↑↓ (`j`/`k`) move; ← on `LIST SUBQUERY 1` (`h`) folds it, "2 steps inside"; → (`l`) opens it. ↩ (`enter`) opens nothing, and no hint offers details.
3. Raw (⌃⌘2, `r`) shows `QUERY PLAN` and the `|--` drawing; Copy plan (⌘C, `yy`) pastes the same text.
4. `EXPLAIN SELECT 1` shows SQLite's program as rows, not a tree.
5. A PostgreSQL plan still shows its numbers, marks and details as before.
