# MySQL's plans as a tree (#475), step 1: the reader and typed plans Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use rubypowers:subagent-driven-development (recommended) or rubypowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A typed `EXPLAIN ANALYZE`, `EXPLAIN FORMAT=TREE` or version-2 `EXPLAIN FORMAT=JSON` on MySQL shows in Results as the plan tree PostgreSQL's plans already use, drawn as the MySQL boards show it.

**Architecture:**
- **tabletist-db.** A new module, `plan/mysql.rs`, reads MySQL's text tree (`-> Step  (cost=… rows=…) (actual time=a..b rows=… loops=…)`, four spaces a level) and the same tree as JSON version 2 (`operation`, `inputs`, `estimated_*`, `actual_*`) into `Plan`'s nodes. `Plan` gets a `source` (`Source::Postgres` or `Source::MySql`) that tells the view what the numbers can hold. `read_result` reads MySQL's one cell under `EXPLAIN`. `measure` learns MySQL's "Nested loop" and lets a step with no numbers (MySQL's `Hash`) pass its children's time up.
- **The view.** `plan_view.rs` draws a MySQL plan with the changes the boards show: no Width column, `–` where MySQL gave no number, the totals from the highest step that has them, MySQL's notes in the strip and footer, and its own detail lines (Condition, Estimate, Actual, As written).
- **Not in this step:** the Explain button on MySQL (step 2) and MariaDB's plans (#476).

**Tech Stack:** Rust, serde_json, egui (headless tests through `src/testing.rs`), mysql_async (server tests), gettext catalogs in `assets/i18n/`.

**Spec:** `docs/superpowers/specs/2026-12-07-explain-plan-tree-design.md` (the plan model, the view and the keys are as built there). Issue: #475.

**Design:** the canvas (https://claude.ai/artifact/4FtP3GnsXevWfpBsotjVb6), page "SQL editor", group "MySQL plan (#475)": `MacPlanMySql`, `MacPlanMySqlCost`, `OmarchyPlanMySql`, `OmarchyPlanMySqlCost`, and the note beside them. Never commit design material or screenshots, and keep them out of tests.

**Runs as PRs:** two steps, a PR each.
1. **This plan (Tasks 1–3):** the reader, and the tree for a typed plan.
2. **Step 2 (its own plan, from `main` once this one is merged):** the Explain button and menu on MySQL. `Explain::prefix` gives `EXPLAIN FORMAT=TREE ` and `EXPLAIN ANALYZE `; the button is shown when the server is MySQL and not MariaDB (`server_version`); Explain analyze runs read-only, and MySQL's refusal of a write (SQLSTATE 25006) shows in Messages. When #474's ask lands, MySQL's ask has no "Run and roll back".

## Decided before code

Igor approved the boards and these points on 2026-12-19 ("Approve as drawn").

| # | The PostgreSQL boards | MySQL, as built | Why |
|---|---|---|---|
| 1 | Operations in PostgreSQL's words (`Seq Scan`, `Hash Join`) | MySQL's words, split at the first ` on `, ` using `, `: ` or ` (`: `Table scan` + `on c`, `Filter` + its condition, `Inner hash join` + its condition. Filter is a step of its own. | MySQL writes each step as one phrase. |
| 2 | Execution, Planning, Rows returned, Buffers | Execution (the top step's last-row time) and Rows returned | MySQL reports no planning time and no buffers. |
| 3 | Every node has an estimate | Sort, temporary-table and aggregate steps have none: their Estimate or Cost cells show `–`. Total cost and estimated rows come from the highest step that has them. | MySQL estimates only joins and scans. |
| 4 | Estimates view: Rows (est.) and Width | Rows (est.) is the last column | MySQL gives no widths. |
| 5 | Details: the node's own lines (Filter, Rows Removed by Filter, Buffers) | Condition, Estimate (cost, rows), Actual (first row, last row, rows, loops) and the line as MySQL wrote it | MySQL writes nothing but the one line. |
| 6 | (Step 2) Explain `EXPLAIN`, Explain analyze `EXPLAIN (ANALYZE, BUFFERS)` | `EXPLAIN FORMAT=TREE` and `EXPLAIN ANALYZE`, both text | Igor's pick over the issue's FORMAT=JSON: one reader, and Raw shows MySQL's text (the spec's Decision 7). |
| 7 | A typed `EXPLAIN` and `FORMAT JSON` are read | `EXPLAIN ANALYZE`, `FORMAT=TREE` and `FORMAT=JSON` version 2 are read; plain `EXPLAIN` (a table) and JSON version 1 (`query_block`, the 8.4 default) stay a grid | Igor's pick. |
| 8 | (Step 2) The ask offers "Run and roll back" | No "Run and roll back" on MySQL | A rollback does not undo MyISAM tables or AUTO_INCREMENT. Igor's pick. |

Departures from the boards found while building, for Igor to see in the PR:
- The boards' "54.5% of cost" draws as "55% of cost": the view writes shares from 1% to 99% in whole percents for every engine.
- Rows read as 2.4e+6 show as "2,400,000", as every row count does.

## Files

- Create `crates/tabletist-db/src/plan/mysql.rs`: the text and JSON readers, their unit tests.
- Create `crates/tabletist-db/fixtures/plans/mysql_analyze.txt`, `mysql_tree.txt`, `mysql_tree.json`: the Bookshop query's plans, written from MySQL 8.4's manual and checked against the server by the test in Task 3.
- Modify `crates/tabletist-db/src/plan.rs`: `Source`, `read_result`'s MySQL branch, `measure`'s two MySQL cases, tests.
- Modify `src/ui/plan_view.rs`, `src/ui/plan_view_tests.rs`: the view's MySQL changes and their headless tests.
- Modify `assets/i18n/tabletist.pot`, `ru.po`, `pt-BR.po`: 12 new messages (Russian and Brazilian Portuguese need a native review).
- Modify `docs/src/content/docs/sql-editor.md`: MySQL in "Plans".
- Modify `crates/tabletist-db/tests/mysql.rs`: the server test. That file is already in both of `ci.yml`'s MySQL and MariaDB jobs; the test returns early on MariaDB.

---

### Task 1: The reader (tabletist-db)

**Files:** create `crates/tabletist-db/src/plan/mysql.rs` and the three fixtures; modify `crates/tabletist-db/src/plan.rs`.

What it does:
- `mysql::read_text` gathers the lines (a line without `->` goes on the step before it, for a string that holds a line break), checks the root is at column 0 and each step at most one level below the last, and reads each step's trailing groups from the right: `(never executed)`, `(actual …)`, `(cost=… rows=…)`. A group it does not know ends the numbers: it is the step's words (`Inner hash join (p.id = c.publisher_id)`).
- `mysql::read_json` reads version 2 only: the root must have `operation`. It walks `inputs` in order. `actual_loops` of 0 is never executed.
- `push` splits a step's words at the first ` on `, ` using `, `: ` or ` (`, keeps a filter's or join's condition as `CONDITION` and the line as `AS_WRITTEN`.
- `Plan::source` tells the view the plan is MySQL's. `read_result` reads one row of one column named `EXPLAIN`, as text or UTF-8 bytes, starting with `->` or `{`.
- `measure`: MySQL's `Nested loop …` gets PostgreSQL's inner-side correction (its inner side's cost is per lookup), and a child with no numbers (MySQL's `Hash`) passes its own children's time up, so the hash join's self time leaves the build side out.

- [ ] **Step 1: Write the tests and the fixtures**

The tests are the `tests` module of the new `mysql.rs` and the seven tests added at the end of `plan.rs`'s `tests` (`mysql_cell` … `mysql_s_nested_loop_takes_its_inner_side_once_a_row`), in the diff of Step 3.

- [ ] **Step 2: Run them to see them fail**

Run: `CARGO_TARGET_DIR=$PWD/target ~/.cargo/bin/cargo test -p tabletist-db --lib plan`
Expected: does not compile: `read_text`, `read_json`, `Source` and `Plan::source` do not exist yet.

- [ ] **Step 3: Write the reader**

````diff
diff --git a/crates/tabletist-db/fixtures/plans/mysql_analyze.txt b/crates/tabletist-db/fixtures/plans/mysql_analyze.txt
new file mode 100644
index 00000000..c52cb71d
--- /dev/null
+++ b/crates/tabletist-db/fixtures/plans/mysql_analyze.txt
@@ -0,0 +1,8 @@
+-> Sort: covers DESC  (actual time=1287..1287 rows=412 loops=1)
+    -> Table scan on <temporary>  (actual time=1286..1286 rows=412 loops=1)
+        -> Aggregate using temporary table  (actual time=1286..1286 rows=412 loops=1)
+            -> Inner hash join (p.id = c.publisher_id)  (cost=48211 rows=1790) (actual time=8.2..1265 rows=18204 loops=1)
+                -> Filter: ((c.kind = 'ebook') and (c.created_at >= <cache>((now() - interval 90 day))))  (cost=26300 rows=1790) (actual time=0.31..1240 rows=18204 loops=1)
+                    -> Table scan on c  (cost=26300 rows=2.4e+6) (actual time=0.29..1102 rows=2.4e+6 loops=1)
+                -> Hash
+                    -> Table scan on p  (cost=42 rows=412) (actual time=0.05..0.4 rows=412 loops=1)
diff --git a/crates/tabletist-db/fixtures/plans/mysql_tree.json b/crates/tabletist-db/fixtures/plans/mysql_tree.json
new file mode 100644
index 00000000..6a1398a7
--- /dev/null
+++ b/crates/tabletist-db/fixtures/plans/mysql_tree.json
@@ -0,0 +1,60 @@
+{
+  "query": "/* select#1 */ select `p`.`name` AS `publisher`,count(0) AS `covers` from `bookshop`.`book_covers` `c` join `bookshop`.`publishers` `p` where ((`p`.`id` = `c`.`publisher_id`) and (`c`.`kind` = 'ebook') and (`c`.`created_at` >= <cache>((now() - interval 90 day)))) group by `p`.`name` order by `covers` desc",
+  "inputs": [
+    {
+      "operation": "Table scan on <temporary>",
+      "access_type": "table",
+      "inputs": [
+        {
+          "operation": "Aggregate using temporary table",
+          "access_type": "temp_table_aggregate",
+          "inputs": [
+            {
+              "join_algorithm": "hash",
+              "operation": "Inner hash join (p.id = c.publisher_id)",
+              "access_type": "join",
+              "estimated_rows": 1790,
+              "estimated_total_cost": 48211,
+              "estimated_first_row_cost": 48211,
+              "hash_condition": ["(p.id = c.publisher_id)"],
+              "join_type": "inner join",
+              "inputs": [
+                {
+                  "operation": "Filter: ((c.kind = 'ebook') and (c.created_at >= <cache>((now() - interval 90 day))))",
+                  "access_type": "filter",
+                  "condition": "((c.kind = 'ebook') and (c.created_at >= <cache>((now() - interval 90 day))))",
+                  "estimated_rows": 1790,
+                  "estimated_total_cost": 26300,
+                  "inputs": [
+                    {
+                      "operation": "Table scan on c",
+                      "access_type": "table",
+                      "table_name": "book_covers",
+                      "alias": "c",
+                      "schema_name": "bookshop",
+                      "estimated_rows": 2400000,
+                      "estimated_total_cost": 26300
+                    }
+                  ]
+                },
+                {
+                  "operation": "Table scan on p",
+                  "access_type": "table",
+                  "table_name": "publishers",
+                  "alias": "p",
+                  "schema_name": "bookshop",
+                  "estimated_rows": 412,
+                  "estimated_total_cost": 42
+                }
+              ]
+            }
+          ]
+        }
+      ]
+    }
+  ],
+  "operation": "Sort: covers DESC",
+  "access_type": "sort",
+  "sort_fields": ["covers DESC"],
+  "json_schema_version": "2.0"
+}
diff --git a/crates/tabletist-db/fixtures/plans/mysql_tree.txt b/crates/tabletist-db/fixtures/plans/mysql_tree.txt
new file mode 100644
index 00000000..b4047361
--- /dev/null
+++ b/crates/tabletist-db/fixtures/plans/mysql_tree.txt
@@ -0,0 +1,8 @@
+-> Sort: covers DESC
+    -> Table scan on <temporary>
+        -> Aggregate using temporary table
+            -> Inner hash join (p.id = c.publisher_id)  (cost=48211 rows=1790)
+                -> Filter: ((c.kind = 'ebook') and (c.created_at >= <cache>((now() - interval 90 day))))  (cost=26300 rows=1790)
+                    -> Table scan on c  (cost=26300 rows=2.4e+6)
+                -> Hash
+                    -> Table scan on p  (cost=42 rows=412)
diff --git a/crates/tabletist-db/src/plan.rs b/crates/tabletist-db/src/plan.rs
index fa3fb525..cd6443e2 100644
--- a/crates/tabletist-db/src/plan.rs
+++ b/crates/tabletist-db/src/plan.rs
@@ -1,15 +1,17 @@
-//! A query plan as PostgreSQL writes it, read from `EXPLAIN`'s text or
-//! JSON into one tree, with the numbers the plan view shows: each node's
-//! own time or cost, the node that takes most of it, and estimates that
-//! are far off.
+//! A query plan as PostgreSQL or MySQL writes it, read from `EXPLAIN`'s
+//! text or JSON into one tree, with the numbers the plan view shows: each
+//! node's own time or cost, the node that takes most of it, and estimates
+//! that are far off.
 
 mod explain;
 mod json;
+mod mysql;
 mod text;
 
 use crate::{ColumnMeta, Dialect, Value};
 
 pub use explain::{Explain, explained, is_explain};
+pub use mysql::{AS_WRITTEN, CONDITION};
 
 /// How far off an estimate must be, either way, to be marked.
 pub const FAR_OFF: f64 = 10.0;
@@ -17,9 +19,20 @@ pub const FAR_OFF: f64 = 10.0;
 /// A branch under this share of the plan's weight starts folded.
 const FOLD_BELOW: f64 = 0.02;
 
+/// Which engine wrote a plan: what its numbers and lines can hold.
+#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
+pub enum Source {
+    #[default]
+    Postgres,
+    /// No planning time, buffers or widths; no estimate for a sort or a
+    /// temporary table; each step's line kept as [`AS_WRITTEN`].
+    MySql,
+}
+
 /// One plan.
 #[derive(Debug, Clone, Default, PartialEq)]
 pub struct Plan {
+    pub source: Source,
     /// Every node in pre-order: the root first, each node before its
     /// children, each child after its elder siblings' whole branches.
     pub nodes: Vec<Node>,
@@ -197,6 +210,23 @@ impl Plan {
             }
         }
         let wall = |at: usize| spent(&self.nodes[at]).map(|ms| ms / divisor[at]);
+        // A step with no numbers of its own (MySQL's Hash) passes its
+        // children's time up to its parent.
+        let wall_through = |at: usize| -> Option<f64> {
+            let mut through = vec![at];
+            let mut sum: Option<f64> = None;
+            while let Some(at) = through.pop() {
+                let node = &self.nodes[at];
+                match wall(at) {
+                    Some(ms) => *sum.get_or_insert(0.0) += ms,
+                    None if node.actual.is_none() && !node.never_executed => {
+                        through.extend(&node.children);
+                    }
+                    None => {}
+                }
+            }
+            sum
+        };
         // The subplans each node holds the time of, besides its children's:
         // the CTE it scans, and the InitPlans it ran by reading them.
         let mut reads: Vec<Vec<usize>> = (0..count)
@@ -221,7 +251,7 @@ impl Plan {
                     !(label.starts_with("CTE ")
                         || (label.starts_with("InitPlan") && !is_gather(node)))
                 })
-                .filter_map(|&child| wall(child))
+                .filter_map(|&child| wall_through(child))
                 .sum();
             // A reader keeps what it did, not the subplan it read: a
             // subplan's time is shared out over its readers, first come
@@ -270,7 +300,11 @@ impl Plan {
     /// (`loop - outer` over the inner's cost), which covers a Memoize.
     fn inner_runs(&self, parent: usize, child: usize) -> Option<f64> {
         let parent_node = &self.nodes[parent];
-        if !parent_node.operation.starts_with("Nested Loop") {
+        // PostgreSQL's "Nested Loop Left Join", MySQL's "Nested loop
+        // inner join".
+        if !parent_node.operation.starts_with("Nested Loop")
+            && !parent_node.operation.starts_with("Nested loop")
+        {
             return None;
         }
         let mut sides = parent_node
@@ -636,8 +670,11 @@ pub enum ResultPlan {
 
 /// Reads a statement's rows, from a database of `dialect`, as a plan.
 /// PostgreSQL answers `EXPLAIN` in one column named `QUERY PLAN`: a row
-/// per line of text, or one cell of JSON. Other engines' plans are not
-/// read, even under a column of that name.
+/// per line of text, or one cell of JSON. MySQL answers in one cell of a
+/// column named `EXPLAIN`: the tree of `EXPLAIN ANALYZE` and `FORMAT=TREE`,
+/// or `FORMAT=JSON`'s version 2; its table (plain `EXPLAIN`) is no plan
+/// here. Other engines' plans are not read, even under a column of that
+/// name.
 pub fn read_result(
     dialect: Dialect,
     columns: &[ColumnMeta],
@@ -646,7 +683,8 @@ pub fn read_result(
 ) -> ResultPlan {
     match dialect {
         Dialect::Postgres => {}
-        Dialect::MySql | Dialect::Sqlite | Dialect::BigQuery | Dialect::DuckDb => {
+        Dialect::MySql => return read_mysql(columns, rows),
+        Dialect::Sqlite | Dialect::BigQuery | Dialect::DuckDb => {
             return ResultPlan::None;
         }
     }
@@ -678,6 +716,39 @@ pub fn read_result(
     }
 }
 
+/// MySQL's one cell under `EXPLAIN`, read as a plan.
+fn read_mysql(columns: &[ColumnMeta], rows: &[Vec<Value>]) -> ResultPlan {
+    let ([column], [row]) = (columns, rows) else {
+        return ResultPlan::None;
+    };
+    if column.name != "EXPLAIN" {
+        return ResultPlan::None;
+    }
+    let text = match row.first() {
+        Some(Value::Text(text)) => text.to_string(),
+        Some(Value::Bytes(bytes)) => match std::str::from_utf8(bytes) {
+            Ok(text) => text.to_owned(),
+            Err(_) => return ResultPlan::None,
+        },
+        _ => return ResultPlan::None,
+    };
+    let start = text.trim_start();
+    let plan = if start.starts_with("->") {
+        mysql::read_text(&text)
+    } else if start.starts_with('{') {
+        mysql::read_json(&text)
+    } else {
+        None
+    };
+    match plan {
+        Some(plan) => ResultPlan::Plan {
+            plan: plan.measure(),
+            text,
+        },
+        None => ResultPlan::None,
+    }
+}
+
 #[cfg(test)]
 #[allow(clippy::unwrap_used)]
 mod tests {
@@ -1892,4 +1963,119 @@ Execution Time: 1.0 ms
             ResultPlan::None
         );
     }
+
+    fn mysql_cell(text: &str) -> (Vec<ColumnMeta>, Vec<Vec<Value>>) {
+        let column = ColumnMeta {
+            name: "EXPLAIN".to_owned(),
+            type_name: "VARCHAR".to_owned(),
+            kind: ValueKind::Text,
+        };
+        (vec![column], vec![vec![Value::Text(text.into())]])
+    }
+
+    #[test]
+    fn mysql_s_one_explain_cell_is_a_plan() {
+        for text in [
+            mysql::tests::ANALYZE,
+            mysql::tests::TREE,
+            mysql::tests::JSON,
+        ] {
+            let (columns, rows) = mysql_cell(text);
+            let ResultPlan::Plan { plan, text: kept } =
+                read_result(Dialect::MySql, &columns, &rows, false)
+            else {
+                panic!("no plan: {text}");
+            };
+            assert_eq!(plan.source, Source::MySql);
+            assert_eq!(kept, text);
+        }
+        // As bytes, as a binary collation hands it over.
+        let (columns, _) = mysql_cell("");
+        let bytes = vec![vec![Value::Bytes(mysql::tests::TREE.as_bytes().into())]];
+        assert!(matches!(
+            read_result(Dialect::MySql, &columns, &bytes, false),
+            ResultPlan::Plan { .. }
+        ));
+    }
+
+    #[test]
+    fn mysql_s_table_and_other_columns_are_no_plan() {
+        let (columns, rows) = mysql_cell(mysql::tests::TREE);
+        // Plain EXPLAIN: a table of id, select_type, table…
+        let table = vec![vec![Value::Text("1".into())]];
+        assert_eq!(
+            read_result(Dialect::MySql, &columns, &table, false),
+            ResultPlan::None
+        );
+        let mut other = columns.clone();
+        other[0].name = "QUERY PLAN".to_owned();
+        assert_eq!(
+            read_result(Dialect::MySql, &other, &rows, false),
+            ResultPlan::None
+        );
+        let two_rows = [rows.clone(), rows.clone()].concat();
+        assert_eq!(
+            read_result(Dialect::MySql, &columns, &two_rows, false),
+            ResultPlan::None
+        );
+        let version_1 = mysql_cell(r#"{"query_block": {"select_id": 1}}"#).1;
+        assert_eq!(
+            read_result(Dialect::MySql, &columns, &version_1, false),
+            ResultPlan::None
+        );
+        // PostgreSQL's reader never sees MySQL's tree.
+        assert_eq!(
+            read_result(Dialect::Postgres, &columns, &rows, false),
+            ResultPlan::None
+        );
+    }
+
+    fn mysql_plan(text: &str) -> Plan {
+        let (columns, rows) = mysql_cell(text);
+        match read_result(Dialect::MySql, &columns, &rows, false) {
+            ResultPlan::Plan { plan, .. } => plan,
+            _ => panic!("no plan"),
+        }
+    }
+
+    #[test]
+    fn mysql_s_self_time_takes_its_children_off() {
+        let plan = mysql_plan(mysql::tests::ANALYZE);
+        assert!(plan.timed);
+        let own: Vec<Option<f64>> = plan.nodes.iter().map(|node| node.self_ms).collect();
+        let near = |got: Option<f64>, want: f64| (got.unwrap() - want).abs() < 1e-6;
+        assert!(near(own[0], 1.0), "{own:?}");
+        assert!(near(own[1], 0.0), "{own:?}");
+        assert!(near(own[2], 21.0), "{own:?}");
+        // The join less the probe side and, through Hash, the build side.
+        assert!(near(own[3], 1265.0 - 1240.0 - 0.4), "{own:?}");
+        assert!(near(own[4], 1240.0 - 1102.0), "{own:?}");
+        assert!(near(own[5], 1102.0), "{own:?}");
+        assert_eq!(own[6], None);
+        assert_eq!(plan.hottest, Some(5));
+        assert!(plan.far_off(3) && plan.far_off(4));
+        assert!(!plan.far_off(5));
+    }
+
+    #[test]
+    fn mysql_s_self_cost_takes_its_children_off() {
+        let plan = mysql_plan(mysql::tests::TREE);
+        assert!(!plan.timed);
+        assert_eq!(plan.nodes[0].self_cost, None);
+        assert_eq!(plan.nodes[3].self_cost, Some(48211.0 - 26300.0));
+        assert_eq!(plan.nodes[4].self_cost, Some(0.0));
+        assert_eq!(plan.nodes[5].self_cost, Some(26300.0));
+        assert_eq!(plan.hottest, Some(5));
+    }
+
+    #[test]
+    fn mysql_s_nested_loop_takes_its_inner_side_once_a_row() {
+        let text = "-> Nested loop inner join  (cost=460 rows=412)\n    \
+                    -> Table scan on p  (cost=42 rows=412)\n    \
+                    -> Index lookup on c using publisher (publisher_id=p.id)  (cost=1 rows=4)";
+        let plan = mysql_plan(text);
+        // 460 less 42 and 412 lookups of 1 each.
+        assert_eq!(plan.nodes[0].self_cost, Some(6.0));
+        assert_eq!(plan.nodes[2].self_cost, Some(412.0));
+    }
 }
diff --git a/crates/tabletist-db/src/plan/mysql.rs b/crates/tabletist-db/src/plan/mysql.rs
new file mode 100644
index 00000000..f958a553
--- /dev/null
+++ b/crates/tabletist-db/src/plan/mysql.rs
@@ -0,0 +1,457 @@
+//! MySQL's plan: the tree `EXPLAIN ANALYZE` and `EXPLAIN FORMAT=TREE`
+//! write, and the same tree as `EXPLAIN FORMAT=JSON` writes it in its
+//! version 2 (`explain_json_format_version = 2`).
+//!
+//! A step is a line `-> Table scan on c  (cost=26300 rows=2.4e+6)
+//! (actual time=0.29..1102 rows=2.4e+6 loops=1)`, its children four
+//! places further in. Its words are split as the plan view shows them:
+//! what it does (`Table scan`) and what on (`on c`).
+
+use serde_json::{Map, Value};
+
+use super::{Actual, Estimate, Node, Plan, Property, Source, unwrapped};
+
+/// The line a step is written in, kept as a detail under this name.
+pub const AS_WRITTEN: &str = "As written";
+
+/// A filter's or a join's condition, kept as a detail under this name.
+pub const CONDITION: &str = "Condition";
+
+/// Reads the text tree. `None` when `text` is not one: it starts with
+/// anything but `->`, or a step stands deeper than one below the last.
+pub(super) fn read_text(text: &str) -> Option<Plan> {
+    // Each step with how far in it stands; a line that is no step goes on
+    // the one before it (a condition's string that holds a line break).
+    let mut lines: Vec<(usize, String)> = Vec::new();
+    for line in text.lines() {
+        let line = line.trim_end_matches('\r');
+        let indent = line.len() - line.trim_start_matches(' ').len();
+        match line[indent..].strip_prefix("->") {
+            Some(step) => lines.push((indent, step.trim_start().to_owned())),
+            None => {
+                let (_, last) = lines.last_mut()?;
+                last.push('\n');
+                last.push_str(line);
+            }
+        }
+    }
+    if lines.first().is_none_or(|(indent, _)| *indent != 0) {
+        return None;
+    }
+    let mut plan = Plan {
+        source: Source::MySql,
+        ..Plan::default()
+    };
+    // The step open at each depth, the deepest last.
+    let mut open: Vec<usize> = Vec::new();
+    for (indent, written) in lines {
+        if indent % 4 != 0 || indent / 4 > open.len() {
+            return None;
+        }
+        let depth = indent / 4;
+        open.truncate(depth);
+        let (name, estimate, actual, never) = numbers(&written);
+        let index = push(&mut plan, open.last().copied(), &name, &written);
+        let node = &mut plan.nodes[index];
+        node.estimate = estimate;
+        node.actual = actual;
+        node.never_executed = never;
+        open.push(index);
+    }
+    Some(plan)
+}
+
+/// Reads `EXPLAIN FORMAT=JSON`'s version 2: an object with an
+/// `operation`, its children under `inputs`. `None` for version 1 (its
+/// `query_block`) and anything else.
+pub(super) fn read_json(text: &str) -> Option<Plan> {
+    let Value::Object(root) = serde_json::from_str::<Value>(text).ok()? else {
+        return None;
+    };
+    root.get("operation")?.as_str()?;
+    let mut plan = Plan {
+        source: Source::MySql,
+        ..Plan::default()
+    };
+    // Each object waiting to be read, with the step it hangs under: the
+    // first child is read before its siblings, as the text lists them.
+    let mut waiting: Vec<(&Map<String, Value>, Option<usize>)> = vec![(&root, None)];
+    while let Some((object, parent)) = waiting.pop() {
+        let written = object
+            .get("operation")
+            .and_then(Value::as_str)
+            .unwrap_or("?");
+        let index = push(&mut plan, parent, written, written);
+        let number = |key: &str| object.get(key).and_then(Value::as_f64);
+        let node = &mut plan.nodes[index];
+        node.estimate = number("estimated_total_cost").map(|total_cost| Estimate {
+            startup_cost: number("estimated_first_row_cost").unwrap_or(total_cost),
+            total_cost,
+            rows: number("estimated_rows").unwrap_or(0.0),
+            width: 0,
+        });
+        if let Some(loops) = number("actual_loops") {
+            node.never_executed = loops == 0.0;
+            node.actual = (loops > 0.0).then(|| Actual {
+                startup_ms: number("actual_first_row_ms"),
+                total_ms: number("actual_last_row_ms"),
+                rows: number("actual_rows").unwrap_or(0.0),
+                loops,
+            });
+        }
+        if let Some(Value::Array(inputs)) = object.get("inputs") {
+            for input in inputs.iter().rev() {
+                if let Value::Object(input) = input {
+                    waiting.push((input, Some(index)));
+                }
+            }
+        }
+    }
+    Some(plan)
+}
+
+/// Adds a step named `name` under `parent`, with its line `written` kept
+/// as a detail. Returns its index.
+fn push(plan: &mut Plan, parent: Option<usize>, name: &str, written: &str) -> usize {
+    let (operation, target) = split(name);
+    let mut properties = Vec::new();
+    let lower = operation.to_lowercase();
+    if !target.is_empty() && (lower == "filter" || lower.contains("join")) {
+        properties.push(Property {
+            name: CONDITION.to_owned(),
+            value: target.clone(),
+        });
+    }
+    properties.push(Property {
+        name: AS_WRITTEN.to_owned(),
+        value: written.to_owned(),
+    });
+    let index = plan.nodes.len();
+    let depth = parent.map_or(0, |parent| plan.nodes[parent].depth + 1);
+    plan.nodes.push(Node {
+        operation,
+        target,
+        properties,
+        parent,
+        depth,
+        ..Node::default()
+    });
+    if let Some(parent) = parent {
+        plan.nodes[parent].children.push(index);
+    }
+    index
+}
+
+/// A step's words split into what it does and what on: `Table scan` and
+/// `on c`; `Filter` and `c.kind = 'ebook'`; `Inner hash join` and
+/// `p.id = c.publisher_id`; `Aggregate` and `using temporary table`. A
+/// step with none of those words is all operation: `Hash`.
+fn split(name: &str) -> (String, String) {
+    let found = [" on ", " using ", ": ", " ("]
+        .iter()
+        .filter_map(|word| Some((name.find(word)?, *word)))
+        .min_by_key(|(at, _)| *at);
+    match found {
+        None => (name.to_owned(), String::new()),
+        Some((at, word)) => {
+            let rest = match word {
+                ": " => &name[at + 2..],
+                _ => &name[at + 1..],
+            };
+            let rest = rest.trim();
+            let target = match word {
+                " on " | " using " => rest,
+                _ => unwrapped(rest),
+            };
+            (name[..at].to_owned(), target.to_owned())
+        }
+    }
+}
+
+/// A step's line without its numbers, and the numbers: the estimate
+/// `(cost=… rows=…)`, what it did `(actual time=a..b rows=… loops=…)`,
+/// and whether it never ran `(never executed)`. Groups it does not know
+/// are words of the step: `Inner hash join (p.id = c.publisher_id)`.
+fn numbers(line: &str) -> (String, Option<Estimate>, Option<Actual>, bool) {
+    let mut rest = line.trim_end();
+    let (mut estimate, mut actual, mut never) = (None, None, false);
+    while let Some(inner) = rest.strip_suffix(')') {
+        let Some(open) = inner.rfind('(') else {
+            break;
+        };
+        let group = &inner[open + 1..];
+        if group == "never executed" {
+            never = true;
+        } else if let Some(did) = group.strip_prefix("actual ") {
+            actual = Some(actual_of(did));
+        } else if group.starts_with("cost=") || group.starts_with("rows=") {
+            match estimate_of(group) {
+                Some(read) => estimate = Some(read),
+                None => break,
+            }
+        } else {
+            break;
+        }
+        rest = inner[..open].trim_end();
+    }
+    (rest.to_owned(), estimate, actual, never)
+}
+
+/// The pairs `key=value` of a group, split at spaces.
+fn pairs(group: &str) -> impl Iterator<Item = (&str, &str)> {
+    group.split(' ').filter_map(|pair| pair.split_once('='))
+}
+
+/// `cost=26300 rows=2.4e+6`; a cost of `a..b` is to the first row and in
+/// all. `None` without a cost.
+fn estimate_of(group: &str) -> Option<Estimate> {
+    let (mut cost, mut rows) = (None, 0.0);
+    for (key, value) in pairs(group) {
+        match key {
+            "cost" => {
+                cost = Some(match value.split_once("..") {
+                    Some((first, all)) => (first.parse().ok()?, all.parse().ok()?),
+                    None => {
+                        let all: f64 = value.parse().ok()?;
+                        (all, all)
+                    }
+                });
+            }
+            "rows" => rows = value.parse().ok()?,
+            _ => {}
+        }
+    }
+    let (startup_cost, total_cost) = cost?;
+    Some(Estimate {
+        startup_cost,
+        total_cost,
+        rows,
+        width: 0,
+    })
+}
+
+/// `time=0.29..1102 rows=2.4e+6 loops=1`: per loop, as PostgreSQL's.
+fn actual_of(group: &str) -> Actual {
+    let mut actual = Actual {
+        startup_ms: None,
+        total_ms: None,
+        rows: 0.0,
+        loops: 1.0,
+    };
+    for (key, value) in pairs(group) {
+        match key {
+            "time" => {
+                if let Some((first, last)) = value.split_once("..") {
+                    actual.startup_ms = first.parse().ok();
+                    actual.total_ms = last.parse().ok();
+                }
+            }
+            "rows" => actual.rows = value.parse().unwrap_or(0.0),
+            "loops" => actual.loops = value.parse().unwrap_or(1.0),
+            _ => {}
+        }
+    }
+    actual
+}
+
+#[cfg(test)]
+#[allow(clippy::unwrap_used)]
+pub(super) mod tests {
+    use super::*;
+
+    pub(in crate::plan) const ANALYZE: &str =
+        include_str!("../../fixtures/plans/mysql_analyze.txt");
+    pub(in crate::plan) const TREE: &str = include_str!("../../fixtures/plans/mysql_tree.txt");
+    pub(in crate::plan) const JSON: &str = include_str!("../../fixtures/plans/mysql_tree.json");
+
+    fn steps(plan: &Plan) -> Vec<(&str, &str, usize)> {
+        plan.nodes
+            .iter()
+            .map(|node| (node.operation.as_str(), node.target.as_str(), node.depth))
+            .collect()
+    }
+
+    #[test]
+    fn the_analyzed_tree_reads_into_steps() {
+        let plan = read_text(ANALYZE).unwrap();
+        assert_eq!(plan.source, Source::MySql);
+        assert_eq!(
+            steps(&plan),
+            [
+                ("Sort", "covers DESC", 0),
+                ("Table scan", "on <temporary>", 1),
+                ("Aggregate", "using temporary table", 2),
+                ("Inner hash join", "p.id = c.publisher_id", 3),
+                (
+                    "Filter",
+                    "(c.kind = 'ebook') and (c.created_at >= <cache>((now() - interval 90 day)))",
+                    4
+                ),
+                ("Table scan", "on c", 5),
+                ("Hash", "", 4),
+                ("Table scan", "on p", 5),
+            ]
+        );
+        assert_eq!(plan.nodes[3].children, [4, 6]);
+        assert_eq!(plan.nodes[6].parent, Some(3));
+        let scan = &plan.nodes[5];
+        assert_eq!(
+            scan.actual,
+            Some(Actual {
+                startup_ms: Some(0.29),
+                total_ms: Some(1102.0),
+                rows: 2.4e6,
+                loops: 1.0,
+            })
+        );
+        assert_eq!(
+            scan.estimate,
+            Some(Estimate {
+                startup_cost: 26300.0,
+                total_cost: 26300.0,
+                rows: 2.4e6,
+                width: 0,
+            })
+        );
+        // MySQL estimates no sort or temporary table.
+        assert_eq!(plan.nodes[0].estimate, None);
+        assert!(plan.nodes[0].actual.is_some());
+        assert_eq!(plan.nodes[6].actual, None);
+    }
+
+    #[test]
+    fn a_step_keeps_its_line_and_its_condition() {
+        let plan = read_text(ANALYZE).unwrap();
+        let join = &plan.nodes[3];
+        assert_eq!(join.property(CONDITION), Some("p.id = c.publisher_id"));
+        assert_eq!(
+            join.property(AS_WRITTEN),
+            Some(
+                "Inner hash join (p.id = c.publisher_id)  (cost=48211 rows=1790) \
+                 (actual time=8.2..1265 rows=18204 loops=1)"
+            )
+        );
+        // A sort's key is no condition.
+        assert_eq!(plan.nodes[0].property(CONDITION), None);
+    }
+
+    #[test]
+    fn the_estimated_tree_has_costs_and_no_actuals() {
+        let plan = read_text(TREE).unwrap();
+        assert_eq!(plan.nodes.len(), 8);
+        assert!(plan.nodes.iter().all(|node| node.actual.is_none()));
+        assert_eq!(plan.nodes[3].estimate.unwrap().total_cost, 48211.0);
+        assert_eq!(plan.nodes[3].estimate.unwrap().rows, 1790.0);
+    }
+
+    #[test]
+    fn a_step_that_never_ran_says_so() {
+        let text = "-> Nested loop inner join  (cost=0.7 rows=1) (actual time=0.01..0.01 rows=0 loops=1)\n    \
+                    -> Table scan on c  (cost=0.35 rows=1) (actual time=0.01..0.01 rows=0 loops=1)\n    \
+                    -> Index lookup on p using PRIMARY (id=c.publisher_id)  (cost=0.35 rows=1) (never executed)";
+        let plan = read_text(text).unwrap();
+        let lookup = &plan.nodes[2];
+        assert!(lookup.never_executed);
+        assert_eq!(lookup.actual, None);
+        assert_eq!(lookup.operation, "Index lookup");
+        assert_eq!(lookup.target, "on p using PRIMARY (id=c.publisher_id)");
+        assert!(plan.analyzed());
+    }
+
+    #[test]
+    fn a_cost_to_the_first_row_and_in_all_is_read() {
+        let (name, estimate, _, _) = numbers("Sort: t.a  (cost=10.5..12.25 rows=3)");
+        assert_eq!(name, "Sort: t.a");
+        let estimate = estimate.unwrap();
+        assert_eq!((estimate.startup_cost, estimate.total_cost), (10.5, 12.25));
+    }
+
+    #[test]
+    fn a_condition_with_parentheses_stays_in_the_words() {
+        let (name, estimate, actual, never) = numbers("Filter: (t.a = (1))");
+        assert_eq!(name, "Filter: (t.a = (1))");
+        assert_eq!((estimate, actual, never), (None, None, false));
+        assert_eq!(split(&name), ("Filter".into(), "t.a = (1)".into()));
+    }
+
+    #[test]
+    fn a_line_that_is_no_step_goes_on_the_one_before() {
+        let text = "-> Filter: (t.note = 'a\nb')  (cost=1 rows=1)\n    -> Table scan on t  (cost=1 rows=1)";
+        let plan = read_text(text).unwrap();
+        assert_eq!(plan.nodes.len(), 2);
+        assert_eq!(plan.nodes[0].target, "t.note = 'a\nb'");
+        assert_eq!(plan.nodes[0].estimate.unwrap().rows, 1.0);
+    }
+
+    #[test]
+    fn what_is_no_tree_is_not_read() {
+        for text in [
+            "",
+            "id\tselect_type",
+            "    -> Table scan on t",
+            "-> Sort: a\n            -> Table scan on t",
+            "Seq Scan on t  (cost=0.00..1.00 rows=1 width=4)",
+        ] {
+            assert_eq!(read_text(text), None, "{text:?}");
+        }
+    }
+
+    #[test]
+    fn json_version_2_reads_into_the_same_steps() {
+        let plan = read_json(JSON).unwrap();
+        assert_eq!(plan.source, Source::MySql);
+        assert_eq!(
+            steps(&plan),
+            [
+                ("Sort", "covers DESC", 0),
+                ("Table scan", "on <temporary>", 1),
+                ("Aggregate", "using temporary table", 2),
+                ("Inner hash join", "p.id = c.publisher_id", 3),
+                (
+                    "Filter",
+                    "(c.kind = 'ebook') and (c.created_at >= <cache>((now() - interval 90 day)))",
+                    4
+                ),
+                ("Table scan", "on c", 5),
+                ("Table scan", "on p", 4),
+            ]
+        );
+        let join = plan.nodes[3].estimate.unwrap();
+        assert_eq!((join.total_cost, join.rows), (48211.0, 1790.0));
+        assert_eq!(plan.nodes[0].estimate, None);
+        assert!(!plan.analyzed());
+    }
+
+    #[test]
+    fn json_with_actuals_is_analyzed() {
+        let text = r#"{"operation": "Table scan on c", "estimated_total_cost": 2.5,
+            "estimated_rows": 10, "actual_first_row_ms": 0.1, "actual_last_row_ms": 0.9,
+            "actual_rows": 12, "actual_loops": 1, "inputs": [
+              {"operation": "Index lookup on p using PRIMARY (id=c.publisher_id)",
+               "actual_loops": 0}]}"#;
+        let plan = read_json(text).unwrap();
+        assert_eq!(
+            plan.nodes[0].actual,
+            Some(Actual {
+                startup_ms: Some(0.1),
+                total_ms: Some(0.9),
+                rows: 12.0,
+                loops: 1.0,
+            })
+        );
+        assert!(plan.nodes[1].never_executed);
+        assert!(plan.analyzed());
+    }
+
+    #[test]
+    fn json_version_1_and_others_are_not_read() {
+        for text in [
+            r#"{"query_block": {"select_id": 1, "table": {"table_name": "c"}}}"#,
+            "[1, 2]",
+            "not json",
+            r#"[{"Plan": {"Node Type": "Seq Scan"}}]"#,
+        ] {
+            assert_eq!(read_json(text), None, "{text}");
+        }
+    }
+}
````

- [ ] **Step 4: Run the tests**

Run: `CARGO_TARGET_DIR=$PWD/target ~/.cargo/bin/cargo test -p tabletist-db --lib plan`
Expected: `test result: ok. 81 passed; 0 failed`.

Run: `CARGO_TARGET_DIR=$PWD/target ~/.cargo/bin/cargo clippy -p tabletist-db --all-targets -- -D warnings` and `RUSTDOCFLAGS="-D warnings" ~/.cargo/bin/cargo doc -p tabletist-db --no-deps`
Expected: no warnings.

- [ ] **Step 5: Commit**

```bash
git add crates/tabletist-db/src/plan.rs crates/tabletist-db/src/plan/mysql.rs crates/tabletist-db/fixtures/plans/mysql_analyze.txt crates/tabletist-db/fixtures/plans/mysql_tree.txt crates/tabletist-db/fixtures/plans/mysql_tree.json
git commit -m "Read MySQL's plans into the plan tree"
```

### Task 2: The view, its words and the docs

**Files:** modify `src/ui/plan_view.rs`, `src/ui/plan_view_tests.rs`, `docs/src/content/docs/sql-editor.md`, `assets/i18n/tabletist.pot`, `assets/i18n/ru.po`, `assets/i18n/pt-BR.po`.

What it does, as the MySQL boards draw it:
- The estimates strip takes Total cost and Estimated rows from the first step that has an estimate (PostgreSQL's root always has one, so nothing changes there).
- `Columns::of` takes whether there is a fourth column: none for MySQL's estimates (no Width), so Rows (est.) is the last.
- `numbers_of` writes `–` for a MySQL step with no estimate; the cost column writes `–` for a MySQL step with no cost.
- `detail_lines` gives PostgreSQL's lines as written, and MySQL's Condition, Estimate, Actual (or "never executed") and As written; `value_role` sets the condition and the line in mono.
- `tree_note` and the strip's second sentence say MySQL's own words (what `–` means; that MySQL costs only joins and scans).

- [ ] **Step 1: Write the tests**

`mysql_cell`, `ran_on_mysql` and the three `mysql_s_…` tests at the end of `plan_view_tests.rs`, in the diff of Step 3. Each walks to the sixth line first: the pane shows five lines of the tree below the strip.

- [ ] **Step 2: Run them to see them fail**

Run: `CARGO_TARGET_DIR=$PWD/target ~/.cargo/bin/cargo test -p tabletist --lib plan_view_tests::mysql`
Expected: all three fail: no `–` is drawn where MySQL gives no estimate, the Width column is still there, and the details show only the MySQL lines' raw names.

- [ ] **Step 3: Write the view**

````diff
diff --git a/docs/src/content/docs/sql-editor.md b/docs/src/content/docs/sql-editor.md
index a46dad5d..6319d13d 100644
--- a/docs/src/content/docs/sql-editor.md
+++ b/docs/src/content/docs/sql-editor.md
@@ -109,13 +109,15 @@ On a PostgreSQL connection, the toolbar's **Explain** button explains the statem
 
 Explain analyze runs the statement in a read-only transaction, whatever the tab's switch says, and rolls it back. PostgreSQL refuses a write to an ordinary table there, and its error shows in Messages. It does allow writes to temporary tables, which the rollback undoes, and it cannot stop a function that writes to another database, through `dblink` for one: the rollback does not undo that.
 
-Run an `EXPLAIN` on PostgreSQL and Results shows the plan as a tree in place of its rows. Each line is one operation, with the time it took itself, its children's left out and its loops counted. With plain `EXPLAIN`, nothing runs, and each line shows its cost instead.
+Run an `EXPLAIN` on PostgreSQL, or an `EXPLAIN ANALYZE` or `EXPLAIN FORMAT=TREE` on MySQL, and Results shows the plan as a tree in place of its rows. Each line is one operation, with the time it took itself, its children's left out and its loops counted. With plain `EXPLAIN`, nothing runs, and each line shows its cost instead.
 
 The operation that takes the most is marked in red with its share ("92% of time"). An estimate that is ten times off or more, either way, is marked in yellow ("152× off"). Branches that take little start folded.
 
 :look[Use Up and Down to move, Left and Right to fold and open, and Return (Enter on Windows and Linux) to see an operation's details. **Tree** (Ctrl+Cmd+1, Alt+1 on Windows and Linux) and **Raw** (Ctrl+Cmd+2, Alt+2) switch between the tree and the plan as PostgreSQL wrote it, and **Copy plan** (Cmd/Ctrl+C) copies all of it, or only the selected text in Raw. In the Omarchy look, with the keyboard on the results (Ctrl+J; Ctrl+K goes back to the script), the status line says PLAN: `j`/`k` move, `h`/`l` fold and open, `za` folds, `gg` and `G` go to the first and last line, `enter` shows an operation's details, `t` shows the tree, `r` the plan as PostgreSQL wrote it, and `yy` copies the plan.]{all}:look[Use :key[Up] and :key[Down] to move, :key[Left] and :key[Right] to fold and open, and :key[Return] to see an operation's details. **Tree** (:key[Ctrl+Cmd+1]) and **Raw** (:key[Ctrl+Cmd+2]) switch between the tree and the plan as PostgreSQL wrote it, and **Copy plan** (:key[Mod+C]) copies all of it, or only the selected text in Raw.]{mac}:look[Use :key[Up] and :key[Down] to move, :key[Left] and :key[Right] to fold and open, and :key[Enter] to see an operation's details. **Tree** (:key[Alt+1]) and **Raw** (:key[Alt+2]) switch between the tree and the plan as PostgreSQL wrote it, and **Copy plan** (:key[Ctrl+C]) copies all of it, or only the selected text in Raw.]{win linux}:look[With the keyboard on the results (:key[Ctrl+J]; :key[Ctrl+K] goes back to the script), the status line says PLAN. `j`/`k` move, `h`/`l` fold and open, `za` folds, `gg` and `G` go to the first and last line, and `enter` shows an operation's details. `t` shows the tree, `r` the plan as PostgreSQL wrote it, and `yy` copies the plan.]{omarchy}
 
-Text plans and `FORMAT JSON` plans both show as a tree. A text plan longer than the row limit shows as rows, with a note; where **Show all** is offered (a run that only read), it reads the plan as a tree. Only PostgreSQL results are read as plans.
+Text plans and `FORMAT JSON` plans both show as a tree. A text plan longer than the row limit shows as rows, with a note; where **Show all** is offered (a run that only read), it reads the plan as a tree. Only PostgreSQL and MySQL results are read as plans.
+
+On MySQL, plain `EXPLAIN` (MySQL's table) and the first version of `FORMAT=JSON` stay rows; its second version (`SET explain_json_format_version = 2`, the default from MySQL 9.5) shows as a tree. MySQL reports no planning time, buffers or widths, and no estimate for a sort or a temporary table: those cells show –. An operation's details show its condition, what MySQL estimated and found, and its line as MySQL wrote it. MariaDB's plans are not read yet.
 
 ## Format
 
diff --git a/src/ui/plan_view.rs b/src/ui/plan_view.rs
index f9aa4830..f70f4713 100644
--- a/src/ui/plan_view.rs
+++ b/src/ui/plan_view.rs
@@ -5,7 +5,7 @@
 
 use crate::plan_view::{PlanKey, PlanView};
 use egui::{Color32, CornerRadius, Rect, Sense, Ui, WidgetInfo, pos2, vec2};
-use tabletist_db::plan::{Node, Plan, Summary};
+use tabletist_db::plan::{AS_WRITTEN, CONDITION, Node, Plan, Source, Summary};
 
 use crate::i18n::{Locale, Msgid, fill, gettext, msgid, ngettext, numbers, pgettext, pmsgid};
 use crate::keymap::Command;
@@ -103,9 +103,11 @@ struct Columns {
 }
 
 impl Columns {
-    /// The columns of a line from `left` to `right`.
-    fn of(look: &Look, left: f32, right: f32) -> Self {
+    /// The columns of a line from `left` to `right`; without the last
+    /// (`estimate`) where the plan has nothing for it.
+    fn of(look: &Look, left: f32, right: f32, estimate: bool) -> Self {
         let (value_width, bar_width, rows_width, estimate_width) = widths(look);
+        let estimate_width = if estimate { estimate_width } else { 0.0 };
         let estimate = right;
         let rows = estimate - estimate_width;
         let bar_right = rows - rows_width;
@@ -282,7 +284,9 @@ fn summary(ui: &mut Ui, rect: Rect, plan: &Plan, analyzed: bool, paint: Paint<'_
                 ..stat(msgid("Buffers"), numbers::number(locale, all))
             });
         }
-    } else if let Some(estimate) = root.estimate {
+    } else if let Some(estimate) = plan.nodes.iter().find_map(|node| node.estimate) {
+        // MySQL estimates no sort or temporary table: the totals are the
+        // highest step's that has them.
         stats.push(stat(
             msgid("Total cost"),
             decimal(locale, estimate.total_cost),
@@ -371,18 +375,31 @@ fn summary(ui: &mut Ui, rect: Rect, plan: &Plan, analyzed: bool, paint: Paint<'_
     if !analyzed {
         // That nothing ran, and how to run it: cut to leave the bar its
         // least where the first sentence still fits whole.
+        // MySQL's also says why some steps have no cost.
+        let mysql = plan.source == Source::MySql;
         let (first, second) = if look.terminal {
             (
                 paint.said(gettext(locale, "Estimates only, nothing ran")),
-                paint.said(gettext(locale, "EXPLAIN ANALYZE measures")),
+                paint.said(if mysql {
+                    gettext(locale, "MySQL costs only joins and scans")
+                } else {
+                    gettext(locale, "EXPLAIN ANALYZE measures")
+                }),
             )
         } else {
             (
                 gettext(locale, "Estimates only: nothing ran.").into_owned(),
-                gettext(
-                    locale,
-                    "EXPLAIN ANALYZE runs it and measures time and rows.",
-                )
+                if mysql {
+                    gettext(
+                        locale,
+                        "MySQL costs only the joins and scans. EXPLAIN ANALYZE runs it and measures time and rows.",
+                    )
+                } else {
+                    gettext(
+                        locale,
+                        "EXPLAIN ANALYZE runs it and measures time and rows.",
+                    )
+                }
                 .into_owned(),
             )
         };
@@ -514,10 +531,31 @@ impl Strip {
 
 /// The tree's footer words: what its numbers are, and that the light
 /// branches start folded.
-pub(super) fn tree_note(look: &Look, locale: Locale, timed: bool) -> Note {
+pub(super) fn tree_note(look: &Look, locale: Locale, timed: bool, source: Source) -> Note {
     // Two sentences on macOS, two parts of one line in the terminal: each
-    // look's words are its own msgids, the full stops inside them.
-    let (first, second) = match (look.terminal, timed) {
+    // look's words are its own msgids, the full stops inside them. MySQL's
+    // first part also says what a dash stands for.
+    let mysql = source == Source::MySql;
+    let first = match (look.terminal, timed, mysql) {
+        (true, true, true) => Some(gettext(
+            locale,
+            "Time is per operation, children excluded, loops counted · – where MySQL gives no estimate",
+        )),
+        (true, false, true) => Some(gettext(
+            locale,
+            "Cost is MySQL's estimate, children excluded · – where MySQL gives none",
+        )),
+        (false, true, true) => Some(gettext(
+            locale,
+            "Time is per operation, children excluded, loops counted; – where MySQL gives no estimate.",
+        )),
+        (false, false, true) => Some(gettext(
+            locale,
+            "Cost is MySQL's estimate in its own units, children excluded; – where MySQL gives none.",
+        )),
+        (_, _, false) => None,
+    };
+    let (postgres, second) = match (look.terminal, timed) {
         (true, true) => (
             gettext(
                 locale,
@@ -556,7 +594,7 @@ pub(super) fn tree_note(look: &Look, locale: Locale, timed: bool) -> Note {
         }
     };
     Note {
-        first: said(first),
+        first: said(first.unwrap_or(postgres)),
         second: Some(said(second)),
         joint: if look.terminal { " · " } else { " " },
     }
@@ -636,7 +674,8 @@ fn tree(
         ui.painter()
             .rect_filled(header, CornerRadius::ZERO, palette.panel);
     }
-    let columns = Columns::of(look, header.left(), header.right() - side);
+    let fourth = fourth_column(plan, analyzed);
+    let columns = Columns::of(look, header.left(), header.right() - side, fourth);
     let center = header.center().y;
     let value_name = match (look.terminal, plan.timed) {
         (true, true) => msgid("Self time"),
@@ -667,11 +706,13 @@ fn tree(
     );
     widgets::paint_text_right(ui, columns.value, center, head(value_name));
     widgets::paint_text_right(ui, columns.rows, center, head(rows_name));
-    widgets::paint_text_right(ui, columns.estimate, center, head(estimate_name));
+    if fourth {
+        widgets::paint_text_right(ui, columns.estimate, center, head(estimate_name));
+    }
     widgets::hline(ui, header.x_range(), header.bottom() - 0.5, palette.outline);
     // The footer: what the numbers are, and the keys.
     let footer = Rect::from_min_max(pos2(rect.left(), rect.bottom() - footer_height), rect.max);
-    let note = tree_note(look, locale, plan.timed);
+    let note = tree_note(look, locale, plan.timed, plan.source);
     let keys = |command| {
         crate::ui::keys::written(ui.ctx(), look, command)
             .as_str()
@@ -746,7 +787,8 @@ fn tree(
     // thousands open.
     area.show_viewport(&mut child, |ui, viewport| {
         let width = ui.available_width();
-        let mut details = open.map(|at| Details::lay(ui, &plan.nodes[shown[at]], width, paint));
+        let mut details =
+            open.map(|at| Details::lay(ui, plan, &plan.nodes[shown[at]], width, paint));
         let extra = details.as_ref().map_or(0.0, Details::height);
         let places = Places {
             line: line_height,
@@ -1068,7 +1110,17 @@ fn draw_line(
         ui,
         columns.value,
         center,
-        paint.text(value_role, value.as_deref().unwrap_or(""), value_color),
+        paint.text(
+            value_role,
+            value
+                .as_deref()
+                .unwrap_or(if plan.source == Source::MySql && !plan.timed {
+                    NONE
+                } else {
+                    ""
+                }),
+            value_color,
+        ),
     );
     if let Some((bar_right, bar_width)) = columns.bar {
         let bar = Rect::from_min_max(
@@ -1085,7 +1137,7 @@ fn draw_line(
                 .rect_filled(fill_rect, round, bar_color(plan, node, paint));
         }
     }
-    let (rows, estimate) = numbers_of(item, analyzed, locale);
+    let (rows, estimate) = numbers_of(item, plan.source, analyzed, locale);
     widgets::paint_text_right(
         ui,
         columns.rows,
@@ -1112,34 +1164,58 @@ fn draw_line(
 
 /// A line's rows and what the planner guessed: its rows when it ran, or
 /// its width when nothing ran.
-fn numbers_of(item: &Node, analyzed: bool, locale: Locale) -> (String, Option<String>) {
+fn numbers_of(
+    item: &Node,
+    source: Source,
+    analyzed: bool,
+    locale: Locale,
+) -> (String, Option<String>) {
+    // MySQL leaves some steps without an estimate: the cell says so.
+    let none = || match source {
+        Source::Postgres => None,
+        Source::MySql => Some(NONE.to_owned()),
+    };
+    let estimated = |estimate: Option<tabletist_db::plan::Estimate>| {
+        estimate
+            .map(|estimate| rows_text(locale, estimate.rows))
+            .or_else(none)
+    };
     match (item.actual, item.estimate) {
         (Some(actual), estimate) => {
             let mut rows = rows_text(locale, actual.rows);
             if actual.loops > 1.0 {
                 rows = format!("{rows} × {}", numbers::number(locale, actual.loops as u64));
             }
-            (
-                rows,
-                estimate.map(|estimate| rows_text(locale, estimate.rows)),
-            )
+            (rows, estimated(estimate))
         }
-        (None, Some(estimate)) if !analyzed => (
-            rows_text(locale, estimate.rows),
-            Some(numbers::number(locale, estimate.width)),
-        ),
-        (None, estimate) => (
-            String::new(),
-            estimate.map(|estimate| rows_text(locale, estimate.rows)),
-        ),
+        (None, estimate) if !analyzed => match source {
+            Source::Postgres => (
+                estimate.map_or_else(String::new, |estimate| rows_text(locale, estimate.rows)),
+                estimate.map(|estimate| numbers::number(locale, estimate.width)),
+            ),
+            // No width: the estimate's rows are the last column.
+            Source::MySql => (estimated(estimate).unwrap_or_default(), None),
+        },
+        (None, estimate) => (String::new(), estimated(estimate)),
     }
 }
 
+/// What a cell holds where the engine gave no number.
+const NONE: &str = "–";
+
+/// Whether the tree has its fourth number column: the estimate beside
+/// what was found, or PostgreSQL's widths. MySQL has no widths.
+fn fourth_column(plan: &Plan, analyzed: bool) -> bool {
+    analyzed || plan.source == Source::Postgres
+}
+
 /// How a details line's value is written: an expression (a filter, a
 /// condition, a key, an output list) in mono, as PostgreSQL wrote it;
 /// any other in the macOS look's semibold sans. All mono in the terminal.
 fn value_role(look: &Look, name: &str) -> TextRole {
-    let expression = name.ends_with("Cond")
+    let expression = name == CONDITION
+        || name == AS_WRITTEN
+        || name.ends_with("Cond")
         || name.ends_with("Key")
         || name.ends_with("Output")
         || (name.ends_with("Filter") && !name.starts_with("Rows Removed"));
@@ -1160,6 +1236,71 @@ fn details_left(item: &Node, look: &Look) -> f32 {
     16.0 + item.depth as f32 * indent + 36.0
 }
 
+/// A node's lines under its details: its key (the line's name as the
+/// engine wrote it), the name shown, and the value. PostgreSQL's lines as
+/// written. MySQL's condition, then what it guessed and what it found, in
+/// the app's words, then the step's line as MySQL wrote it.
+fn detail_lines(source: Source, item: &Node, paint: Paint<'_>) -> Vec<(String, String, String)> {
+    let locale = paint.locale;
+    let said = |text: Msgid| paint.said(text.say(locale).into_owned());
+    match source {
+        Source::Postgres => item
+            .properties
+            .iter()
+            .map(|line| (line.name.clone(), line.name.clone(), line.value.clone()))
+            .collect(),
+        Source::MySql => {
+            let mut lines = Vec::new();
+            if let Some(condition) = item.property(CONDITION) {
+                lines.push((
+                    CONDITION.to_owned(),
+                    said(msgid("Condition")),
+                    condition.to_owned(),
+                ));
+            }
+            if let Some(estimate) = item.estimate {
+                let value = fill(
+                    &gettext(locale, "cost {cost} · rows {rows}"),
+                    &[
+                        ("{cost}", &decimal(locale, estimate.total_cost)),
+                        ("{rows}", &rows_text(locale, estimate.rows)),
+                    ],
+                );
+                lines.push((String::new(), said(msgid("Estimate")), paint.said(value)));
+            }
+            if item.never_executed {
+                let value = gettext(locale, "never executed").into_owned();
+                lines.push((String::new(), said(msgid("Actual")), paint.said(value)));
+            } else if let Some(actual) = item.actual {
+                let time = |value: Option<f64>| {
+                    value.map_or_else(|| NONE.to_owned(), |value| ms(locale, value))
+                };
+                let value = fill(
+                    &gettext(
+                        locale,
+                        "first row {first} · last row {last} · rows {rows} · loops {loops}",
+                    ),
+                    &[
+                        ("{first}", &time(actual.startup_ms)),
+                        ("{last}", &time(actual.total_ms)),
+                        ("{rows}", &rows_text(locale, actual.rows)),
+                        ("{loops}", &rows_text(locale, actual.loops)),
+                    ],
+                );
+                lines.push((String::new(), said(msgid("Actual")), paint.said(value)));
+            }
+            if let Some(written) = item.property(AS_WRITTEN) {
+                lines.push((
+                    AS_WRITTEN.to_owned(),
+                    said(msgid("As written")),
+                    written.to_owned(),
+                ));
+            }
+            lines
+        }
+    }
+}
+
 /// A node's lines under its own, laid out: each name, then its value as
 /// written, which may run over more than one line.
 struct Details {
@@ -1173,15 +1314,15 @@ struct Details {
 impl Details {
     /// Lays out `item`'s lines for a line `width` wide: each value wraps
     /// at the room right of the names, the pane's side kept.
-    fn lay(ui: &Ui, item: &Node, width: f32, paint: Paint<'_>) -> Self {
+    fn lay(ui: &Ui, plan: &Plan, item: &Node, width: f32, paint: Paint<'_>) -> Self {
         let Paint { look, palette, .. } = paint;
         let line = if look.terminal { 20.0 } else { 18.0 };
-        let names: Vec<Laid> = item
-            .properties
+        let entries = detail_lines(plan.source, item, paint);
+        let names: Vec<Laid> = entries
             .iter()
-            .map(|property| {
+            .map(|(_, name, _)| {
                 paint
-                    .text(paint.secondary(), &property.name, palette.secondary)
+                    .text(paint.secondary(), name, palette.secondary)
                     .layout(ui.ctx())
             })
             .collect();
@@ -1192,14 +1333,10 @@ impl Details {
         let wrap = (width - 16.0 - details_left(item, look) - values_at).max(VALUE_AT_LEAST);
         let lines = names
             .into_iter()
-            .zip(&item.properties)
-            .map(|(name, property)| {
+            .zip(&entries)
+            .map(|(name, (key, _, value))| {
                 let value = paint
-                    .text(
-                        value_role(look, &property.name),
-                        &property.value,
-                        palette.text,
-                    )
+                    .text(value_role(look, key), value, palette.text)
                     .wrap(wrap)
                     .layout(ui.ctx());
                 let height = value.height().max(line);
diff --git a/src/ui/plan_view_tests.rs b/src/ui/plan_view_tests.rs
index 7cecd6f5..0dc5b93d 100644
--- a/src/ui/plan_view_tests.rs
+++ b/src/ui/plan_view_tests.rs
@@ -910,7 +910,12 @@ fn the_footer_note_is_whole_sentences_or_ends_with_an_ellipsis() {
                 let (mut harness, _tab) = narrow(look, locale, width, ANALYZE);
                 let pane = pane(&mut harness);
                 let (_, footer) = strip_and_footer(&look, pane);
-                let note = crate::ui::plan_view::tree_note(&look, locale, true);
+                let note = crate::ui::plan_view::tree_note(
+                    &look,
+                    locale,
+                    true,
+                    tabletist_db::plan::Source::Postgres,
+                );
                 let second = note.second.as_deref().unwrap_or_default();
                 let both = format!("{}{}{second}", note.first, note.joint);
                 // The note is the footer's text that begins as it does, if
@@ -1171,3 +1176,141 @@ fn only_the_lines_in_view_are_built() {
     // A scan has no lines of its own: its details are their padding.
     assert!(next.top() - scan.top() > line + 6.0, "{scan:?} {next:?}");
 }
+
+const MYSQL_ANALYZE: &str =
+    include_str!("../../crates/tabletist-db/fixtures/plans/mysql_analyze.txt");
+const MYSQL_TREE: &str = include_str!("../../crates/tabletist-db/fixtures/plans/mysql_tree.txt");
+
+/// MySQL's answer to an EXPLAIN: one cell under `EXPLAIN`.
+fn mysql_cell(text: &str) -> StatementOutcome {
+    StatementOutcome::Rows {
+        columns: vec![ColumnMeta {
+            name: "EXPLAIN".to_owned(),
+            type_name: "VARCHAR".to_owned(),
+            kind: ValueKind::Text,
+        }],
+        rows: vec![vec![Value::Text(text.into())]],
+        truncated: false,
+        origins: Vec::new(),
+    }
+}
+
+/// A SQL editor on MySQL in `look` that ran a typed EXPLAIN and got
+/// `plan`, with Results holding the keys.
+fn ran_on_mysql(look: Look, plan: StatementOutcome) -> (Harness, ConnTabId) {
+    let mut harness = Harness::new();
+    harness.set_look(look);
+    let tab = harness.connect_fake();
+    harness.app.workspace_mut(tab).unwrap().driver = Driver::MySql;
+    harness.press(Key::T, Modifiers::COMMAND);
+    harness.frame(vec![egui::Event::Paste("EXPLAIN ANALYZE SELECT 1".into())]);
+    harness.settle();
+    harness.press(Key::Enter, Modifiers::COMMAND);
+    harness.answer_sql(Ok(script_outcome(vec![plan])), None);
+    harness.settle();
+    harness.leave_editor();
+    harness.app.apply(Action::GridKeys(tab));
+    harness.settle();
+    (harness, tab)
+}
+
+#[test]
+fn mysql_s_analyzed_plan_draws_as_a_tree() {
+    for look in Look::ALL {
+        let (mut harness, _tab) = ran_on_mysql(look, mysql_cell(MYSQL_ANALYZE));
+        // The scan on c is the sixth line: bring it into view.
+        for _ in 0..5 {
+            harness.press(Key::ArrowDown, Modifiers::NONE);
+        }
+        let said = |text: &str| {
+            if look.terminal {
+                text.to_lowercase()
+            } else {
+                text.to_owned()
+            }
+        };
+        for text in [
+            "Table scan".to_owned(),
+            "on c".to_owned(),
+            "Inner hash join".to_owned(),
+            "86% of time".to_owned(),
+            "10× off".to_owned(),
+            "1,102 ms".to_owned(),
+            "1,287 ms".to_owned(),
+            said("Execution"),
+            // MySQL gives no estimate for the sort.
+            "–".to_owned(),
+        ] {
+            assert!(
+                shows(&mut harness, &text),
+                "{text} in {}: {:?}",
+                look.name,
+                labels(&harness.settle())
+            );
+        }
+        // MySQL reports no planning time and no buffers.
+        assert!(!shows(&mut harness, &said("Planning")), "{}", look.name);
+        assert!(!shows(&mut harness, &said("Buffers")), "{}", look.name);
+        assert!(!harness.has("Row 1"), "{}", look.name);
+    }
+}
+
+#[test]
+fn mysql_s_estimates_have_no_width_column() {
+    for look in Look::ALL {
+        let (mut harness, _tab) = ran_on_mysql(look, mysql_cell(MYSQL_TREE));
+        for _ in 0..5 {
+            harness.press(Key::ArrowDown, Modifiers::NONE);
+        }
+        let said = |text: &str| {
+            if look.terminal {
+                text.to_lowercase()
+            } else {
+                text.to_owned()
+            }
+        };
+        for text in [
+            said("Total cost"),
+            said("Rows (est.)"),
+            "48,211".to_owned(),
+            "1,790".to_owned(),
+            "55% of cost".to_owned(),
+        ] {
+            assert!(
+                shows(&mut harness, &text),
+                "{text} in {}: {:?}",
+                look.name,
+                labels(&harness.settle())
+            );
+        }
+        assert!(!shows(&mut harness, &said("Width")), "{}", look.name);
+    }
+}
+
+#[test]
+fn mysql_s_details_say_what_was_guessed_found_and_written() {
+    let (mut harness, tab) = ran_on_mysql(Look::macos(), mysql_cell(MYSQL_ANALYZE));
+    for _ in 0..5 {
+        harness.press(Key::ArrowDown, Modifiers::NONE);
+    }
+    harness.press(Key::Enter, Modifiers::NONE);
+    assert_eq!(sql(&harness, tab).plan_view.details, Some(5));
+    for text in [
+        "Estimate",
+        "cost 26,300 · rows 2,400,000",
+        "Actual",
+        "first row 0.29 ms · last row 1,102 ms · rows 2,400,000 · loops 1",
+        "As written",
+        "Table scan on c  (cost=26300 rows=2.4e+6) (actual time=0.29..1102 rows=2.4e+6 loops=1)",
+    ] {
+        assert!(
+            shows(&mut harness, text),
+            "{text}: {:?}",
+            labels(&harness.settle())
+        );
+    }
+    // The filter's condition, in its details.
+    harness.press(Key::ArrowUp, Modifiers::NONE);
+    harness.press(Key::Enter, Modifiers::NONE);
+    assert!(shows(&mut harness, "Condition"));
+}
````

- [ ] **Step 4: The catalogs**

Run: `assets/i18n/update.sh`. It adds 12 messages to the template and both catalogs. Translate them (a native speaker should review both):

| msgid | ru | pt-BR |
|---|---|---|
| Actual | Фактически | Real |
| As written | Как записано | Como escrito |
| Condition | Условие | Condição |
| cost {cost} · rows {rows} | стоимость {cost} · строк {rows} | custo {cost} · linhas {rows} |
| first row {first} · last row {last} · rows {rows} · loops {loops} | первая строка {first} · последняя строка {last} · строк {rows} · циклов {loops} | primeira linha {first} · última linha {last} · linhas {rows} · loops {loops} |
| never executed | не выполнялась | nunca executada |
| MySQL costs only joins and scans | MySQL оценивает только соединения и чтения | O MySQL estima o custo só de junções e leituras |
| MySQL costs only the joins and scans. EXPLAIN ANALYZE runs it and measures time and rows. | MySQL оценивает только соединения и чтения. EXPLAIN ANALYZE выполняет запрос и измеряет время и строки. | O MySQL estima o custo só das junções e leituras. EXPLAIN ANALYZE executa a instrução e mede o tempo e as linhas. |
| Time is per operation, children excluded, loops counted · – where MySQL gives no estimate | Время каждой операции, без дочерних, с учётом циклов · – где MySQL не даёт оценки | O tempo é por operação, sem as operações filhas, contando os loops · – onde o MySQL não dá estimativa |
| Time is per operation, children excluded, loops counted; – where MySQL gives no estimate. | Время каждой операции, без дочерних, с учётом циклов; – где MySQL не даёт оценки. | O tempo é por operação, sem as operações filhas, contando os loops; – onde o MySQL não dá estimativa. |
| Cost is MySQL's estimate, children excluded · – where MySQL gives none | Стоимость: оценка MySQL, без дочерних операций · – где MySQL её не даёт | O custo é a estimativa do MySQL, sem as operações filhas · – onde o MySQL não dá nenhuma |
| Cost is MySQL's estimate in its own units, children excluded; – where MySQL gives none. | Стоимость: оценка MySQL в его собственных единицах, без дочерних операций; – где MySQL её не даёт. | O custo é a estimativa do MySQL em unidades próprias, sem as operações filhas; – onde o MySQL não dá nenhuma. |

Run: `assets/i18n/update.sh --check`
Expected: exit 0, "2927 translated messages." for each catalog.

- [ ] **Step 5: Run the checks**

Run: `CARGO_TARGET_DIR=$PWD/target ~/.cargo/bin/cargo test -p tabletist --lib plan_view`
Expected: `test result: ok. 44 passed; 0 failed`.

Run: `~/.cargo/bin/cargo fmt --all --check` and `CARGO_TARGET_DIR=$PWD/target ~/.cargo/bin/cargo clippy --workspace --all-targets -- -D warnings`
Expected: no output, no warnings.

- [ ] **Step 6: Commit**

```bash
git add src/ui/plan_view.rs src/ui/plan_view_tests.rs docs/src/content/docs/sql-editor.md assets/i18n/tabletist.pot assets/i18n/ru.po assets/i18n/pt-BR.po
git commit -m "Draw MySQL's plans as the MySQL boards show them"
```

### Task 3: The server test

**Files:** modify `crates/tabletist-db/tests/mysql.rs`. It is already in `ci.yml`'s `mysql integration` and `mariadb integration` jobs; on MariaDB the test returns at once.

The test runs a join of `users` and `orders` (the MySQL fixture) as `EXPLAIN ANALYZE`, `FORMAT=TREE`, `FORMAT=TRADITIONAL` and, where the server takes `explain_json_format_version` (8.3 on), as JSON versions 1 and 2. It checks that the analyzed tree ran and is timed, that the estimated tree has the same steps and a cost, that the table is no plan, that JSON version 1 is no plan, and that version 2 has the text's steps less `Hash`.

- [ ] **Step 1: Write the test**

````diff
diff --git a/crates/tabletist-db/tests/mysql.rs b/crates/tabletist-db/tests/mysql.rs
index 6ef5e918..f69eb1f4 100644
--- a/crates/tabletist-db/tests/mysql.rs
+++ b/crates/tabletist-db/tests/mysql.rs
@@ -5437,3 +5437,97 @@ async fn a_view_named_like_a_table_of_another_database_is_not_offered_for_deleti
     };
     assert_eq!(refused, Err(expected));
 }
+
+/// Runs `text` (setup statements, then an EXPLAIN last) and reads the last
+/// statement's rows as MySQL's plan: `None` when they are none.
+async fn mysql_plan(connection: &Connection, text: &str) -> Option<tabletist_db::plan::Plan> {
+    let outcome = run(connection, text, 1000).await.unwrap();
+    let last = outcome.results.last().unwrap();
+    let StatementOutcome::Rows {
+        columns,
+        rows,
+        truncated,
+        ..
+    } = &last.outcome
+    else {
+        panic!("{text}: {:?}", last.outcome);
+    };
+    match tabletist_db::plan::read_result(tabletist_db::Dialect::MySql, columns, rows, *truncated) {
+        tabletist_db::plan::ResultPlan::Plan { plan, .. } => Some(plan),
+        _ => None,
+    }
+}
+
+#[tokio::test]
+async fn mysql_s_plans_read_as_trees() {
+    let Some(connection) = connect().await else {
+        return;
+    };
+    // MariaDB writes its plans otherwise (#476).
+    if on_mariadb(&connection).await {
+        return;
+    }
+    let query = "SELECT u.name, count(*) AS n FROM users u JOIN orders o ON o.user_id = u.id \
+                 WHERE o.total > 0 GROUP BY u.name ORDER BY n DESC";
+    // EXPLAIN ANALYZE ran it: every step that ran has what it did.
+    let analyzed = mysql_plan(&connection, &format!("EXPLAIN ANALYZE {query}"))
+        .await
+        .expect("EXPLAIN ANALYZE reads as a plan");
+    assert!(analyzed.analyzed(), "{analyzed:?}");
+    assert!(analyzed.timed, "{analyzed:?}");
+    assert!(analyzed.nodes.len() >= 3, "{analyzed:?}");
+    assert!(analyzed.nodes[0].actual.is_some(), "{analyzed:?}");
+    assert!(
+        analyzed
+            .nodes
+            .iter()
+            .any(|node| node.target.contains('u') && node.estimate.is_some()),
+        "{analyzed:?}"
+    );
+    // FORMAT=TREE: the same steps, estimated.
+    let tree = mysql_plan(&connection, &format!("EXPLAIN FORMAT=TREE {query}"))
+        .await
+        .expect("FORMAT=TREE reads as a plan");
+    assert!(!tree.analyzed(), "{tree:?}");
+    let operations = |plan: &tabletist_db::plan::Plan| -> Vec<String> {
+        plan.nodes
+            .iter()
+            .map(|node| node.operation.clone())
+            .collect()
+    };
+    assert_eq!(operations(&tree), operations(&analyzed));
+    assert!(tree.total > 0.0, "{tree:?}");
+    // Plain EXPLAIN is MySQL's table: no plan.
+    assert!(
+        mysql_plan(&connection, &format!("EXPLAIN FORMAT=TRADITIONAL {query}"))
+            .await
+            .is_none()
+    );
+    // FORMAT=JSON's version 1 stays a grid; version 2 (MySQL 8.3 on) is
+    // the tree again, with no Hash step of its own.
+    let versions = run(&connection, "SET explain_json_format_version = 2", 10).await;
+    if versions.is_ok() {
+        assert!(
+            mysql_plan(
+                &connection,
+                &format!("SET explain_json_format_version = 1; EXPLAIN FORMAT=JSON {query}")
+            )
+            .await
+            .is_none()
+        );
+        let json = mysql_plan(
+            &connection,
+            &format!("SET explain_json_format_version = 2; EXPLAIN FORMAT=JSON {query}"),
+        )
+        .await
+        .expect("FORMAT=JSON version 2 reads as a plan");
+        let steps = |plan: &tabletist_db::plan::Plan| -> Vec<String> {
+            operations(plan)
+                .into_iter()
+                .filter(|operation| operation != "Hash")
+                .collect()
+        };
+        assert_eq!(steps(&json), steps(&tree));
+        assert!(!json.analyzed(), "{json:?}");
+    }
+}
````

- [ ] **Step 2: Run it against MySQL 8.4 and MariaDB 11.4**

Run: `ss -ltn | grep -E '5330[67]'` to see whether the servers are up (they are the user's compose stack). If they are:
`TABLETIST_TEST_MYSQL_URL=mysql://tabletist:tabletist@localhost:53306/tabletist CARGO_TARGET_DIR=$PWD/target ~/.cargo/bin/cargo test -p tabletist-db --test mysql mysql_s_plans_read_as_trees`
Expected: `1 passed`. Then the same with port 53307 (MariaDB): `1 passed`, having returned early.
If they are not up, CI's two jobs run it: after the run, grep the `mysql integration` job's log for `mysql_s_plans_read_as_trees ... ok`.

- [ ] **Step 3: Commit**

```bash
git add crates/tabletist-db/tests/mysql.rs
git commit -m "Check MySQL's plans read as trees against the server"
```

## Hand test (Bookshop demo on MySQL, port 53306)

1. Connect to the Bookshop demo on MySQL. In a SQL editor run `EXPLAIN ANALYZE SELECT p.name AS publisher, count(*) AS covers FROM book_covers c JOIN publishers p ON p.id = c.publisher_id WHERE c.kind = 'ebook' GROUP BY p.name ORDER BY covers DESC`. Results shows the tree: Sort, Table scan on <temporary>, Aggregate, Inner hash join, then the scan of `c`; the strip says Execution and Rows returned, with no Planning and no Buffers; the sort's Estimate says `–`.
2. Move to the scan of `c` and press Return (Omarchy: `enter`): Estimate, Actual and As written show; on the Filter, Condition too.
3. Run the same with `EXPLAIN FORMAT=TREE`: Cost (self) and Rows (est.), no Width column; the strip says "MySQL costs only the joins and scans."
4. Raw (Ctrl+Cmd+2, Omarchy `r`) shows MySQL's text; Copy plan copies it.
5. `EXPLAIN SELECT …` (plain) shows the grid. `SET explain_json_format_version = 2; EXPLAIN FORMAT=JSON SELECT …` shows the tree.
6. Both looks: switch to Omarchy and repeat 1–3.
