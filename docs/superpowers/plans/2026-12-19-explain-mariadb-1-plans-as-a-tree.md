# MariaDB's plans as a tree (#476), step 1: the reader and a typed ANALYZE Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use rubypowers:subagent-driven-development (recommended) or rubypowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A typed `ANALYZE FORMAT=JSON` on MariaDB shows in Results as the plan tree, drawn as the MariaDB boards show it.

**Architecture:**
- **tabletist-db.** A new module, `plan/mariadb.rs`, reads MariaDB's JSON (`query_block` and the steps nested in it: `filesort`, `temporary_table`, `nested_loop`, `table`, `union_result`, `window_functions_computation`, `duplicates_removal`, `subqueries`, a derived table's `materialized`) into `Plan`'s nodes, with `Engine::MariaDb`. MariaDB times and costs each table or sort by itself, children excluded. The reader adds each step's children's numbers to its own, so `measure` (which takes a step's numbers to hold its children's, as PostgreSQL's do) gives each step its own back. `read_result` reads MariaDB's one cell under `ANALYZE`, a column name MySQL never writes.
- **The view.** `plan_view.rs` draws a MariaDB plan as the boards show it: Pages in place of Buffers (the tables' pages, added up), `–` for steps MariaDB does not time, cost or count, Filtered in place of Width, MariaDB's notes in the strip and footer, and its own details (conditions, rows read and kept, or keys and rows examined, and pages).
- **Not in this step:** the Explain button on MariaDB and reading a typed `EXPLAIN FORMAT=JSON` (step 2). Both need the app to know the server is MariaDB, from `plan::Engine`, which #475's step 2 adds. Its `EXPLAIN FORMAT=JSON` comes back under `EXPLAIN` and starts at `query_block`, as MySQL 8.4's version 1 does, so it cannot be told apart from MySQL's by what it holds.

**Tech Stack:** Rust, serde_json, egui (headless tests through `src/testing.rs`), mysql_async (server tests), gettext catalogs in `assets/i18n/`.

**Spec:** `docs/superpowers/specs/2026-12-07-explain-plan-tree-design.md`. Issue: #476. Built on #481 (MySQL's step 1: `plan::Engine` on `Plan.engine`, shared with SQLite's #478, `wall_through` in `measure`, the view's MySQL arms); this branch is rebased on `main` once #481 is merged.

**Design:** the canvas (https://claude.ai/artifact/4FtP3GnsXevWfpBsotjVb6), page "SQL editor", group "MariaDB plan (#476)": `MacPlanTreeMariaDb`, `MacPlanCostMariaDb`, `MacPlanRawMariaDb`, the same three as `Omarchy…`, and the note beside them. Never commit design material or screenshots, and keep them out of tests.

**Fixtures:** recorded from MariaDB 11.4.13 (`compose.yaml`'s `mariadb`, port 53307) on 2026-12-19, over two tables shaped like the Bookshop's `publishers` and `book_covers` (412 publishers, 30,000 covers), table names as the Bookshop's.

**Runs as PRs:** two steps, a PR each.
1. **This plan (Tasks 1–3).**
2. **Step 2 (its own plan, from `main` once #475's step 2 has added `plan::Engine`):** `Engine::MariaDb`'s arms: `Explain::prefix` gives `EXPLAIN FORMAT=JSON ` and `ANALYZE FORMAT=JSON `; the button shows once the server's version says MariaDB; `read_result` reads `EXPLAIN`'s `query_block` cell on MariaDB only; Raw shows the JSON. Explain analyze runs read-only, and MariaDB's refusal of a write (SQLSTATE 25006, checked by Task 3's test) shows in Messages. When #474's ask lands, MariaDB's "Run and roll back" warns that MyISAM and Aria tables and AUTO_INCREMENT are not rolled back.

## Decided before code

Igor approved on 2026-12-19, before the boards were drawn and then on the boards ("Approve 5–9"):

| # | What | As built |
|---|---|---|
| 1 | Operation names | MySQL's tree words from `access_type`: `ALL` Table scan, `index` Index scan, `range` Index range scan, `ref` Index lookup, `eq_ref` Single-row index lookup, `const`/`system` Constant row, `index_merge` Index merge, `fulltext` Full-text index search; an unknown one as MariaDB wrote it. Target `on <table> using <key>`. |
| 2 | Joins | One Nested loop step, the tables under it in join order; Sort and Temporary table above. |
| 3 | Analyze strip | Execution, Rows returned, Pages (with "from disk" where MariaDB reports reads). No Buffers. |
| 4 | Estimates columns | Operation, Cost (self), Rows (est.), Filtered. No Width. A write under Explain analyze is refused read-only (25006), as on PostgreSQL. |
| 5 | Untimed steps | `–`, and the strip's bar leaves the untimed rest grey. |
| 6 | Rows | Actual rows kept per loop (`r_rows` × `r_filtered`) against the estimate's (`rows` × `filtered`), loops beside them; ten times apart is marked. |
| 7 | Details | Analyze: Condition, Rows read and kept, Pages. Estimates: Condition, Possible keys, Rows examined. |
| 8 | Statements | (Step 2) `EXPLAIN FORMAT=JSON` and `ANALYZE FORMAT=JSON`; plain `EXPLAIN` stays a grid; Raw shows the JSON. |
| 9 | The button | (Step 2) Shown once the server's version says MariaDB. |

**Departures found in MariaDB's real output, for Igor's yes before this step's code is merged:**

| # | The boards | As built | Why |
|---|---|---|---|
| D1 | No Planning stat | Planning shows, from `query_optimization.r_total_time_ms` | MariaDB 11.4's `ANALYZE` does report it. |
| D2 | A subquery under the table whose condition runs it | Under its query's top step, labelled "Subquery 2" | MariaDB lists subqueries under the query (`subqueries`), not under a table. |
| D3 | Temporary table and Nested loop show rows (412, 18,204) | They show `–` for rows too | MariaDB counts no rows for them. |
| D4 | Sort's words "covers DESC · filesort, 49 kB" | MariaDB's `sort_key` as written: "count(0) desc" | MariaDB writes the key so; the buffer size stays in Raw. |
| D5 | The estimates strip has Total cost and Estimated rows | Total cost only (the tables' costs added up) | MariaDB guesses no rows for the query as a whole. |
| D6 | (not drawn) | One table needs no Nested loop step; an UPDATE or DELETE is an "Update on t" / "Delete from t" step above its read; a derived table's query hangs under it, labelled "Derived <derived2>"; `Impossible WHERE` and the like are a step of their own | Shapes the boards do not show. |
| D7 | Pages detail "31,402 · 19,190 read from disk · 300 MB in 413 ms" | "1,934", or "1,934 · 120 read from disk" | MariaDB 11.4 writes only the counts it has; no size or read time. |
| D8 | Footer note "MariaDB times tables and sorts; other steps show —." | The same words with `–` (the en dash MySQL's cells use) | One dash for "no number" in every engine. |
| D9 | The estimates board is reached by a typed `EXPLAIN FORMAT=JSON` | Not in this step: only a typed `ANALYZE FORMAT=JSON` reads as a plan | See Architecture; step 2. |
| D10 | Filtered "0.01%", Rows read "2,400,000 · kept 0.76% · estimated 0.0059% kept", Possible keys "publisher_id · none used" | Filtered and kept shares below 1% to two decimals ("0.01%", "0.76%"); Rows read "2,400,000 · kept 0.76%"; Possible keys as MariaDB lists them | The other engines' shares round to whole percents, which would write a share that keeps some rows as "0%". The detail lines carry one figure each. Found while drawing the boards to the code, after D1-D9 were accepted. |

## Files

- Create `crates/tabletist-db/src/plan/mariadb.rs`: the reader and its unit tests.
- Create `crates/tabletist-db/fixtures/plans/mariadb_*.json` (9): `analyze` and `explain` (the boards' join, group and sort), `subquery`, `semijoin`, `derived`, `union`, `window`, `update`, `impossible`.
- Modify `crates/tabletist-db/src/plan.rs`: `Engine::MariaDb`, the module and its detail names, `Plan::shape_only`'s arm, `read_result`'s `ANALYZE` column.
- Modify `src/ui/plan_view.rs`, `src/ui/plan_view_tests.rs`: the view's MariaDB arms and their headless tests.
- Modify `assets/i18n/tabletist.pot`, `ru.po`, `pt-BR.po`: 16 new messages (Russian and Brazilian Portuguese need a native review).
- Modify `docs/src/content/docs/sql-editor.md`: MariaDB in "Plans".
- Modify `crates/tabletist-db/tests/mysql.rs`: the server test. That file already runs in `ci.yml`'s `mysql integration` and `mariadb` jobs; the test returns early on MySQL.

---

### Task 1: The reader, and the view's MariaDB arms

**Files:** create `crates/tabletist-db/src/plan/mariadb.rs` and the nine fixtures; modify `crates/tabletist-db/src/plan.rs`, `src/ui/plan_view.rs`.

`Engine::MariaDb` makes the view's `match`es on `Engine` fail to build, so the view's arms come in the same task. Each place says what MariaDB shows; #481's `is_mysql` goes, since each of its uses becomes a `match` on the engine.

What the reader does:
- `read` takes the top object's `query_block`; `None` without one, or when the block holds no step. `execution_ms` is the block's `r_total_time_ms`, `planning_ms` `query_optimization.r_total_time_ms`.
- `query_block` reads a query's steps, its HAVING onto its top step, then each of `subqueries` (inside a `subquery_cache` or `expression_cache` when there is one) under its top step, labelled "Subquery N".
- `steps` reads the one step an object holds, in this order: `filesort` (Sort, `r_output_rows`, `r_total_time_ms`), `read_sorted_file` (passed through), `window_functions_computation` (its `sorts`, then its own steps), `temporary_table`, `union_result` (its `query_specifications`), `nested_loop` (a Nested loop step only for two items or more), `table`.
- `table_step`: a `message` alone is that message. `update` or `delete` puts an Update or Delete step above. Estimate rows per loop = `rows` × `filtered`; actual rows per loop = `r_rows` × `r_filtered`, loops `r_loops` (0: never executed). Own time = `r_table_time_ms` + `r_other_time_ms` (else `r_total_time_ms`). `r_engine_stats` pages become `Buffers` (accessed less read as hit, `pages_read_count` as read). Details: `CONDITION` (`attached_condition`), `INDEX_CONDITION`, `POSSIBLE_KEYS`, `ROWS_EXAMINED` and `FILTERED` (estimates), `ROWS_READ` (`r_rows` × `r_loops`) and `KEPT` (analyzed). A derived table's `materialized` query hangs under it.
- `Own::add_up` sets each timed step's total to its own plus the totals of the nearest timed steps below it, passing through untimed ones, as `measure`'s `wall_through` takes them off again; each costed step's to its own plus its direct children's costs, as `measure` takes those off.

- [ ] **Step 1: Add the fixtures**

Record them from a MariaDB 11.4 with a throwaway test (not committed), or take them from this plan's branch. Each file is the one cell the statement returns.

- [ ] **Step 2: Write the reader's tests, with a `read` that returns `None`**

Create `crates/tabletist-db/src/plan/mariadb.rs` with the test module from the whole file in Step 4 and `pub(super) fn read(_: &str) -> Option<Plan> { None }`, add `mod mariadb;` to `plan.rs`.

- [ ] **Step 3: Run them and see them fail**

Run: `cargo test -p tabletist-db --lib plan::mariadb`
Expected: FAIL: `no_query_block_is_no_plan` passes, the other six panic on `unwrap()` of `None`.

- [ ] **Step 4: Write the reader, `Engine::MariaDb`, `read_result`'s `ANALYZE` column and the view's arms**

The whole of `mariadb.rs`, and the changes to `plan.rs` and `plan_view.rs`:

````diff
diff --git c/crates/tabletist-db/src/plan.rs w/crates/tabletist-db/src/plan.rs
index f4a19c5e..a76234fd 100644
--- c/crates/tabletist-db/src/plan.rs
+++ w/crates/tabletist-db/src/plan.rs
@@ -6,6 +6,7 @@
 
 mod explain;
 mod json;
+mod mariadb;
 mod mysql;
 mod sqlite;
 mod text;
@@ -13,6 +14,9 @@ mod text;
 use crate::{ColumnMeta, Dialect, Value};
 
 pub use explain::{Explain, explained, is_explain};
+pub use mariadb::{
+    FILTERED, HAVING, INDEX_CONDITION, KEPT, POSSIBLE_KEYS, ROWS_EXAMINED, ROWS_READ,
+};
 pub use mysql::{AS_WRITTEN, CONDITION};
 
 /// How far off an estimate must be, either way, to be marked.
@@ -32,6 +36,10 @@ pub enum Engine {
     MySql,
     /// Each step's words alone: no costs, rows or times.
     Sqlite,
+    /// Times and costs only for tables and sorts, each its own; pages
+    /// for buffers; no widths; each table's filtered share as
+    /// [`FILTERED`].
+    MariaDb,
 }
 
 /// One plan.
@@ -493,7 +501,7 @@ impl Plan {
     /// SQLite's.
     pub fn shape_only(&self) -> bool {
         match self.engine {
-            Engine::Postgres | Engine::MySql => false,
+            Engine::Postgres | Engine::MySql | Engine::MariaDb => false,
             Engine::Sqlite => true,
         }
     }
@@ -750,7 +758,9 @@ fn read_mysql(columns: &[ColumnMeta], rows: &[Vec<Value>]) -> ResultPlan {
     let ([column], [row]) = (columns, rows) else {
         return ResultPlan::None;
     };
-    if column.name != "EXPLAIN" {
+    // MariaDB's ANALYZE FORMAT=JSON: a column no MySQL statement names.
+    let mariadb = column.name == "ANALYZE";
+    if column.name != "EXPLAIN" && !mariadb {
         return ResultPlan::None;
     }
     let text = match row.first() {
@@ -762,7 +772,9 @@ fn read_mysql(columns: &[ColumnMeta], rows: &[Vec<Value>]) -> ResultPlan {
         _ => return ResultPlan::None,
     };
     let start = text.trim_start();
-    let plan = if start.starts_with("->") {
+    let plan = if mariadb {
+        mariadb::read(&text)
+    } else if start.starts_with("->") {
         mysql::read_text(&text)
     } else if start.starts_with('{') {
         mysql::read_json(&text)
diff --git c/crates/tabletist-db/src/plan/mariadb.rs w/crates/tabletist-db/src/plan/mariadb.rs
new file mode 100644
index 00000000..b16ea4b5
--- /dev/null
+++ w/crates/tabletist-db/src/plan/mariadb.rs
@@ -0,0 +1,651 @@
+//! MariaDB's plan, as `EXPLAIN FORMAT=JSON` and `ANALYZE FORMAT=JSON`
+//! write it: a `query_block` whose steps nest as objects (`filesort`,
+//! `temporary_table`, `nested_loop`, `table`, `union_result`), read into
+//! the tree the other readers make.
+//!
+//! MariaDB names a table's access (`ALL`, `eq_ref`); the tree says it in
+//! MySQL's words (Table scan, Single-row index lookup) so the two read
+//! alike. Joined tables hang under one Nested loop step, in join order;
+//! a query's subqueries under its top step.
+//!
+//! MariaDB times and costs a table or a sort by itself, children
+//! excluded. The tree's measures take a step's numbers to hold its
+//! children's, as PostgreSQL's do: each step's are added up here.
+
+use serde_json::{Map, Value};
+
+use super::{Actual, Buffers, CONDITION, Engine, Estimate, Node, Plan, Property};
+
+/// A table's ways in, as `access_type` names them, in MySQL's words.
+const ACCESS: &[(&str, &str)] = &[
+    ("ALL", "Table scan"),
+    ("index", "Index scan"),
+    ("range", "Index range scan"),
+    ("ref", "Index lookup"),
+    ("ref_or_null", "Index lookup"),
+    ("eq_ref", "Single-row index lookup"),
+    ("const", "Constant row"),
+    ("system", "Constant row"),
+    ("index_merge", "Index merge"),
+    ("fulltext", "Full-text index search"),
+    ("unique_subquery", "Single-row index lookup"),
+    ("index_subquery", "Index lookup"),
+    ("hash_ALL", "Hash join scan"),
+    ("hash_index", "Hash join scan"),
+    ("hash_range", "Hash join scan"),
+];
+
+/// The details a table's step keeps, besides [`CONDITION`]: its
+/// conditions and keys as MariaDB wrote them, and its numbers as plain
+/// decimals for the view to write in the reader's language.
+pub const INDEX_CONDITION: &str = "Index condition";
+pub const POSSIBLE_KEYS: &str = "Possible keys";
+/// Rows MariaDB guessed it reads per loop (`rows`).
+pub const ROWS_EXAMINED: &str = "Rows examined";
+/// The share of them it guessed the condition keeps, in percent
+/// (`filtered`).
+pub const FILTERED: &str = "Filtered";
+/// Rows it read over all its loops (`r_rows` × `r_loops`).
+pub const ROWS_READ: &str = "Rows read";
+/// The share of them the condition kept, in percent (`r_filtered`).
+pub const KEPT: &str = "Kept";
+/// A query's HAVING, on its top step.
+pub const HAVING: &str = "Having";
+
+/// Reads a plan MariaDB wrote. `None` when `text` is no `query_block`.
+pub(super) fn read(text: &str) -> Option<Plan> {
+    let Value::Object(top) = serde_json::from_str::<Value>(text).ok()? else {
+        return None;
+    };
+    let block = top.get("query_block")?.as_object()?;
+    let mut plan = Plan {
+        engine: Engine::MariaDb,
+        ..Plan::default()
+    };
+    let mut own = Own::default();
+    query_block(&mut plan, &mut own, block, None, None)?;
+    plan.execution_ms = number(block, "r_total_time_ms");
+    plan.planning_ms = top
+        .get("query_optimization")
+        .and_then(Value::as_object)
+        .and_then(|optimization| number(optimization, "r_total_time_ms"));
+    own.add_up(&mut plan);
+    Some(plan)
+}
+
+/// Each step's own time and cost, children excluded, as MariaDB gives
+/// them: added up into the steps' numbers once the tree is read.
+#[derive(Default)]
+struct Own {
+    ms: Vec<Option<f64>>,
+    cost: Vec<Option<f64>>,
+}
+
+impl Own {
+    /// Sets each step's time and cost to its own and its children's, the
+    /// way `measure` takes them apart again: a step without its own
+    /// passes its children's up.
+    fn add_up(&self, plan: &mut Plan) {
+        let count = plan.nodes.len();
+        let mut ms = vec![None::<f64>; count];
+        let mut cost = vec![None::<f64>; count];
+        // Children come after their parent: from the last node back.
+        for at in (0..count).rev() {
+            let through = |sums: &[Option<f64>], own: &[Option<f64>]| {
+                let mut sum = 0.0;
+                let mut waiting: Vec<usize> = plan.nodes[at].children.clone();
+                while let Some(child) = waiting.pop() {
+                    match (own[child], sums[child]) {
+                        (Some(_), Some(child_sum)) => sum += child_sum,
+                        _ => waiting.extend(&plan.nodes[child].children),
+                    }
+                }
+                sum
+            };
+            ms[at] = self.ms[at].map(|own| own + through(&ms, &self.ms));
+            cost[at] = self.cost[at].map(|own| own + through_cost(plan, at, &cost));
+        }
+        for (at, node) in plan.nodes.iter_mut().enumerate() {
+            if let (Some(actual), Some(total)) = (node.actual.as_mut(), ms[at]) {
+                actual.total_ms = Some(total / actual.loops.max(1.0));
+            }
+            if let (Some(estimate), Some(total)) = (node.estimate.as_mut(), cost[at]) {
+                estimate.total_cost = total;
+            }
+        }
+    }
+}
+
+/// The costs `measure` takes off a step's: its children's that have one.
+fn through_cost(plan: &Plan, at: usize, cost: &[Option<f64>]) -> f64 {
+    plan.nodes[at]
+        .children
+        .iter()
+        .filter_map(|&child| cost[child])
+        .sum()
+}
+
+fn number(object: &Map<String, Value>, key: &str) -> Option<f64> {
+    object.get(key).and_then(Value::as_f64)
+}
+
+fn text(object: &Map<String, Value>, key: &str) -> Option<String> {
+    match object.get(key)? {
+        Value::String(text) => Some(text.clone()),
+        Value::Array(items) => Some(
+            items
+                .iter()
+                .map(|item| {
+                    item.as_str()
+                        .map_or_else(|| item.to_string(), str::to_owned)
+                })
+                .collect::<Vec<_>>()
+                .join(", "),
+        ),
+        other => Some(other.to_string()),
+    }
+}
+
+/// Adds a step under `parent`. Returns its index.
+fn push(
+    plan: &mut Plan,
+    own: &mut Own,
+    parent: Option<usize>,
+    operation: &str,
+    target: String,
+) -> usize {
+    let index = plan.nodes.len();
+    let depth = parent.map_or(0, |parent| plan.nodes[parent].depth + 1);
+    plan.nodes.push(Node {
+        operation: operation.to_owned(),
+        target,
+        parent,
+        depth,
+        ..Node::default()
+    });
+    own.ms.push(None);
+    own.cost.push(None);
+    if let Some(parent) = parent {
+        plan.nodes[parent].children.push(index);
+    }
+    index
+}
+
+fn property(plan: &mut Plan, at: usize, name: &str, value: String) {
+    plan.nodes[at].properties.push(Property {
+        name: name.to_owned(),
+        value,
+    });
+}
+
+/// What a step did, from its `r_loops`: none when it holds none (an
+/// estimate), never executed at 0.
+fn ran(plan: &mut Plan, at: usize, object: &Map<String, Value>, rows: f64) {
+    let Some(loops) = number(object, "r_loops") else {
+        return;
+    };
+    if loops <= 0.0 {
+        plan.nodes[at].never_executed = true;
+        return;
+    }
+    plan.nodes[at].actual = Some(Actual {
+        startup_ms: None,
+        total_ms: None,
+        rows,
+        loops,
+    });
+}
+
+/// A query: its steps, then its subqueries under its top step. Returns
+/// its top step.
+fn query_block(
+    plan: &mut Plan,
+    own: &mut Own,
+    block: &Map<String, Value>,
+    parent: Option<usize>,
+    label: Option<String>,
+) -> Option<usize> {
+    let top = steps(plan, own, block, parent)?;
+    if label.is_some() {
+        plan.nodes[top].label = label;
+    }
+    if let Some(having) = text(block, "having_condition") {
+        property(plan, top, HAVING, having);
+    }
+    for subquery in block
+        .get("subqueries")
+        .and_then(Value::as_array)
+        .into_iter()
+        .flatten()
+        .filter_map(Value::as_object)
+    {
+        // A subquery's result may be cached: the block is inside the cache.
+        let inner = subquery
+            .get("subquery_cache")
+            .or_else(|| subquery.get("expression_cache"))
+            .and_then(Value::as_object)
+            .unwrap_or(subquery);
+        let Some(child) = inner.get("query_block").and_then(Value::as_object) else {
+            continue;
+        };
+        let select = number(child, "select_id").map_or_else(String::new, |id| format!(" {id}"));
+        query_block(
+            plan,
+            own,
+            child,
+            Some(top),
+            Some(format!("Subquery{select}")),
+        );
+    }
+    Some(top)
+}
+
+/// The step an object holds (a sort, a temporary table, a join, a table,
+/// a union), with what it holds under it. `None` when it holds none.
+fn steps(
+    plan: &mut Plan,
+    own: &mut Own,
+    object: &Map<String, Value>,
+    parent: Option<usize>,
+) -> Option<usize> {
+    if let Some(sort) = object.get("filesort").and_then(Value::as_object) {
+        let at = push(
+            plan,
+            own,
+            parent,
+            "Sort",
+            text(sort, "sort_key").unwrap_or_default(),
+        );
+        let rows = number(sort, "r_output_rows").unwrap_or(0.0);
+        ran(plan, at, sort, rows);
+        own.ms[at] = number(sort, "r_total_time_ms");
+        if let Some(limit) = number(sort, "r_limit") {
+            property(plan, at, "Limit", format!("{limit}"));
+        }
+        steps(plan, own, sort, Some(at));
+        return Some(at);
+    }
+    if let Some(sorted) = object.get("read_sorted_file").and_then(Value::as_object) {
+        return steps(plan, own, sorted, parent);
+    }
+    if let Some(window) = object
+        .get("window_functions_computation")
+        .and_then(Value::as_object)
+    {
+        let at = push(plan, own, parent, "Window functions", String::new());
+        for sort in window
+            .get("sorts")
+            .and_then(Value::as_array)
+            .into_iter()
+            .flatten()
+            .filter_map(Value::as_object)
+        {
+            steps(plan, own, sort, Some(at));
+        }
+        steps(plan, own, window, Some(at));
+        return Some(at);
+    }
+    if let Some(temporary) = object.get("temporary_table").and_then(Value::as_object) {
+        let at = push(plan, own, parent, "Temporary table", String::new());
+        steps(plan, own, temporary, Some(at));
+        return Some(at);
+    }
+    if let Some(union) = object.get("union_result").and_then(Value::as_object) {
+        let at = push(plan, own, parent, "Union", String::new());
+        let rows = number(union, "r_rows").unwrap_or(0.0);
+        ran(plan, at, union, rows);
+        for part in union
+            .get("query_specifications")
+            .and_then(Value::as_array)
+            .into_iter()
+            .flatten()
+            .filter_map(Value::as_object)
+            .filter_map(|part| part.get("query_block")?.as_object())
+        {
+            query_block(plan, own, part, Some(at), None);
+        }
+        return Some(at);
+    }
+    if let Some(Value::Array(joined)) = object.get("nested_loop") {
+        let joined: Vec<&Map<String, Value>> = joined.iter().filter_map(Value::as_object).collect();
+        // One table needs no join step.
+        let under = match joined.len() {
+            1 => parent,
+            count => Some(push(
+                plan,
+                own,
+                parent,
+                "Nested loop",
+                format!("{count} tables"),
+            )),
+        };
+        let mut first = None;
+        for item in joined {
+            let at = joined_item(plan, own, item, under);
+            first = first.or(at);
+        }
+        return under.filter(|_| under != parent).or(first);
+    }
+    if let Some(table) = object.get("table").and_then(Value::as_object) {
+        return Some(table_step(plan, own, table, parent));
+    }
+    None
+}
+
+/// One item of a join: a table, or tables whose duplicates are removed.
+fn joined_item(
+    plan: &mut Plan,
+    own: &mut Own,
+    item: &Map<String, Value>,
+    parent: Option<usize>,
+) -> Option<usize> {
+    if let Some(Value::Array(tables)) = item.get("duplicates_removal") {
+        let at = push(plan, own, parent, "Duplicates removal", String::new());
+        for table in tables.iter().filter_map(Value::as_object) {
+            joined_item(plan, own, table, Some(at));
+        }
+        return Some(at);
+    }
+    steps(plan, own, item, parent)
+}
+
+/// A table's step: how it is read, from `access_type`; what MariaDB
+/// guessed and found; a derived table's query under it. A table that
+/// stands for a message (`Impossible WHERE`) is that message alone. An
+/// UPDATE's or DELETE's table is a step of its own above its read.
+fn table_step(
+    plan: &mut Plan,
+    own: &mut Own,
+    table: &Map<String, Value>,
+    parent: Option<usize>,
+) -> usize {
+    if let Some(message) = text(table, "message") {
+        return push(plan, own, parent, &message, String::new());
+    }
+    let name = text(table, "table_name").unwrap_or_default();
+    let parent = match ["update", "delete"]
+        .into_iter()
+        .find(|write| table.contains_key(*write))
+    {
+        Some("update") => Some(push(plan, own, parent, "Update", format!("on {name}"))),
+        Some(_) => Some(push(plan, own, parent, "Delete", format!("from {name}"))),
+        None => parent,
+    };
+    let access = text(table, "access_type").unwrap_or_default();
+    let operation = ACCESS
+        .iter()
+        .find(|(written, _)| *written == access)
+        .map_or(access.as_str(), |(_, words)| words);
+    let target = match text(table, "key") {
+        Some(key) => format!("on {name} using {key}"),
+        None => format!("on {name}"),
+    };
+    let at = push(plan, own, parent, operation, target);
+    let filtered = number(table, "filtered").unwrap_or(100.0);
+    if let Some(rows) = number(table, "rows") {
+        plan.nodes[at].estimate = Some(Estimate {
+            startup_cost: 0.0,
+            total_cost: number(table, "cost").unwrap_or(0.0),
+            rows: rows * filtered / 100.0,
+            width: 0,
+        });
+        own.cost[at] = number(table, "cost");
+    }
+    let read = number(table, "r_rows").unwrap_or(0.0);
+    let kept = number(table, "r_filtered").unwrap_or(100.0);
+    ran(plan, at, table, read * kept / 100.0);
+    own.ms[at] = match (
+        number(table, "r_table_time_ms"),
+        number(table, "r_other_time_ms"),
+    ) {
+        (None, None) => number(table, "r_total_time_ms"),
+        (table, other) => Some(table.unwrap_or(0.0) + other.unwrap_or(0.0)),
+    };
+    if let Some(stats) = table.get("r_engine_stats").and_then(Value::as_object) {
+        let accessed = number(stats, "pages_accessed").unwrap_or(0.0) as u64;
+        let read = number(stats, "pages_read_count").unwrap_or(0.0) as u64;
+        plan.nodes[at].buffers = Some(Buffers {
+            shared_hit: accessed.saturating_sub(read),
+            shared_read: read,
+        });
+    }
+    for (key, name) in [
+        ("attached_condition", CONDITION),
+        ("index_condition", INDEX_CONDITION),
+        ("possible_keys", POSSIBLE_KEYS),
+    ] {
+        if let Some(value) = text(table, key) {
+            property(plan, at, name, value);
+        }
+    }
+    if let Some(rows) = number(table, "rows") {
+        property(plan, at, ROWS_EXAMINED, format!("{rows}"));
+        property(plan, at, FILTERED, format!("{filtered}"));
+    }
+    if let (Some(read), Some(loops)) = (number(table, "r_rows"), number(table, "r_loops")) {
+        property(plan, at, ROWS_READ, format!("{}", read * loops));
+        property(plan, at, KEPT, format!("{kept}"));
+    }
+    if let Some(block) = table
+        .get("materialized")
+        .and_then(Value::as_object)
+        .and_then(|materialized| materialized.get("query_block")?.as_object())
+    {
+        query_block(plan, own, block, Some(at), Some(format!("Derived {name}")));
+    }
+    at
+}
+
+#[cfg(test)]
+#[allow(clippy::unwrap_used)]
+pub(super) mod tests {
+    use super::*;
+
+    pub(in super::super) const ANALYZE: &str =
+        include_str!("../../fixtures/plans/mariadb_analyze.json");
+    pub(in super::super) const EXPLAIN: &str =
+        include_str!("../../fixtures/plans/mariadb_explain.json");
+    const SUBQUERY: &str = include_str!("../../fixtures/plans/mariadb_subquery.json");
+    const SEMIJOIN: &str = include_str!("../../fixtures/plans/mariadb_semijoin.json");
+    const DERIVED: &str = include_str!("../../fixtures/plans/mariadb_derived.json");
+    const UNION: &str = include_str!("../../fixtures/plans/mariadb_union.json");
+    const WINDOW: &str = include_str!("../../fixtures/plans/mariadb_window.json");
+    const UPDATE: &str = include_str!("../../fixtures/plans/mariadb_update.json");
+    const IMPOSSIBLE: &str = include_str!("../../fixtures/plans/mariadb_impossible.json");
+
+    fn shape(plan: &Plan) -> Vec<(usize, String)> {
+        plan.nodes
+            .iter()
+            .map(|node| {
+                let mut line = node.operation.clone();
+                if !node.target.is_empty() {
+                    line = format!("{line} {}", node.target);
+                }
+                if let Some(label) = &node.label {
+                    line = format!("{label}: {line}");
+                }
+                (node.depth, line)
+            })
+            .collect()
+    }
+
+    fn lines(text: &str) -> Vec<(usize, String)> {
+        shape(&read(text).unwrap().measure())
+    }
+
+    fn own(pairs: &[(usize, &str)]) -> Vec<(usize, String)> {
+        pairs
+            .iter()
+            .map(|(depth, line)| (*depth, (*line).to_owned()))
+            .collect()
+    }
+
+    #[test]
+    fn a_join_reads_as_a_sort_over_a_nested_loop() {
+        assert_eq!(
+            lines(ANALYZE),
+            own(&[
+                (0, "Sort count(0) desc"),
+                (1, "Temporary table"),
+                (2, "Nested loop 2 tables"),
+                (3, "Index range scan on c using kind_created"),
+                (3, "Single-row index lookup on p using PRIMARY"),
+            ])
+        );
+        assert_eq!(lines(EXPLAIN), lines(ANALYZE));
+    }
+
+    #[test]
+    fn analyze_gives_each_step_its_own_time_and_rows() {
+        let plan = read(ANALYZE).unwrap().measure();
+        assert_eq!(plan.engine, Engine::MariaDb);
+        assert!(plan.analyzed() && plan.timed);
+        assert_eq!(plan.execution_ms, Some(1.504620124));
+        assert_eq!(plan.planning_ms, Some(0.077957356));
+        let close = |left: f64, right: f64| (left - right).abs() < 1e-9;
+        // r_table_time_ms + r_other_time_ms, children excluded.
+        assert!(close(
+            plan.nodes[3].self_ms.unwrap(),
+            0.684778461 + 0.039304797
+        ));
+        assert!(close(
+            plan.nodes[4].self_ms.unwrap(),
+            0.312983383 + 0.415254122
+        ));
+        assert!(close(plan.nodes[0].self_ms.unwrap(), 0.037127329));
+        // Steps MariaDB does not time have no time of their own.
+        assert_eq!(plan.nodes[1].self_ms, None);
+        assert_eq!(plan.nodes[2].self_ms, None);
+        assert_eq!(plan.hottest, Some(4));
+        // Rows per loop: read and kept, against the estimate's.
+        let lookup = &plan.nodes[4];
+        let actual = lookup.actual.unwrap();
+        assert_eq!((actual.rows, actual.loops), (1.0, 963.0));
+        assert_eq!(lookup.estimate.unwrap().rows, 1.0);
+        assert_eq!(plan.nodes[0].actual.unwrap().rows, 412.0);
+        assert_eq!(lookup.property(ROWS_READ), Some("963"));
+        assert_eq!(lookup.property(KEPT), Some("100"));
+        assert_eq!(
+            plan.nodes[3].buffers,
+            Some(Buffers {
+                shared_hit: 1934,
+                shared_read: 0
+            })
+        );
+        assert_eq!(
+            plan.nodes[3].property(CONDITION),
+            None,
+            "an index condition is no attached condition"
+        );
+        assert_eq!(
+            plan.nodes[3].property(INDEX_CONDITION),
+            Some("c.kind = 'ebook' and c.created_at >= '2026-09-20 15:43:49'")
+        );
+    }
+
+    #[test]
+    fn explain_is_weighed_by_each_table_s_cost() {
+        let plan = read(EXPLAIN).unwrap().measure();
+        assert!(!plan.analyzed() && !plan.timed);
+        let close = |left: f64, right: f64| (left - right).abs() < 1e-9;
+        assert!(close(plan.nodes[3].self_cost.unwrap(), 1.03943696));
+        assert!(close(plan.nodes[4].self_cost.unwrap(), 0.86216492));
+        // A sort and a join MariaDB does not cost.
+        assert_eq!(plan.nodes[0].self_cost, None);
+        assert_eq!(plan.nodes[2].self_cost, None);
+        assert_eq!(plan.hottest, Some(3));
+        assert_eq!(
+            plan.nodes[3].property(POSSIBLE_KEYS),
+            Some("publisher_id, kind_created")
+        );
+        assert_eq!(plan.nodes[3].property(ROWS_EXAMINED), Some("963"));
+        assert_eq!(plan.nodes[3].property(FILTERED), Some("100"));
+        assert_eq!(plan.nodes[3].property(ROWS_READ), None);
+    }
+
+    #[test]
+    fn a_subquery_hangs_under_its_query_s_top_step() {
+        assert_eq!(
+            lines(SUBQUERY),
+            own(&[
+                (0, "Index range scan on p using PRIMARY"),
+                (1, "Subquery 2: Index lookup on c using publisher_id"),
+            ])
+        );
+        let plan = read(SUBQUERY).unwrap().measure();
+        // The outer table's own time is not the subquery's.
+        let close = |left: f64, right: f64| (left - right).abs() < 1e-9;
+        assert!(close(
+            plan.nodes[0].self_ms.unwrap(),
+            0.00188647 + 0.007455569
+        ));
+        assert_eq!(plan.nodes[1].actual.unwrap().loops, 19.0);
+    }
+
+    #[test]
+    fn other_shapes_read_as_their_steps() {
+        assert_eq!(
+            lines(SEMIJOIN),
+            own(&[
+                (0, "Duplicates removal"),
+                (1, "Index range scan on book_covers using PRIMARY"),
+                (1, "Single-row index lookup on publishers using PRIMARY"),
+            ])
+        );
+        assert_eq!(
+            lines(DERIVED),
+            own(&[
+                (0, "Sort d.n desc"),
+                (1, "Table scan on <derived2>"),
+                (
+                    2,
+                    "Derived <derived2>: Index scan on book_covers using publisher_id"
+                ),
+            ])
+        );
+        assert_eq!(
+            lines(UNION),
+            own(&[
+                (0, "Union"),
+                (1, "Index range scan on publishers using PRIMARY"),
+                (1, "Index range scan on book_covers using PRIMARY"),
+            ])
+        );
+        assert_eq!(
+            lines(WINDOW),
+            own(&[
+                (0, "Window functions"),
+                (1, "Sort book_covers.publisher_id, book_covers.created_at"),
+                (1, "Temporary table"),
+                (2, "Index range scan on book_covers using PRIMARY"),
+            ])
+        );
+        assert_eq!(
+            lines(UPDATE),
+            own(&[
+                (0, "Update on book_covers"),
+                (1, "Index range scan on book_covers using PRIMARY"),
+            ])
+        );
+        assert_eq!(lines(IMPOSSIBLE), own(&[(0, "Impossible WHERE")]));
+    }
+
+    #[test]
+    fn a_derived_table_s_time_is_its_own_not_its_query_s() {
+        let plan = read(DERIVED).unwrap().measure();
+        let close = |left: f64, right: f64| (left - right).abs() < 1e-9;
+        assert!(close(
+            plan.nodes[1].self_ms.unwrap(),
+            0.007169254 + 0.015037906
+        ));
+        assert!(close(plan.nodes[0].self_ms.unwrap(), 0.014268936));
+        assert_eq!(plan.hottest, Some(2));
+    }
+
+    #[test]
+    fn no_query_block_is_no_plan() {
+        for text in ["", "[]", "{}", r#"{"query": {}}"#, r#"{"query_block": {}}"#] {
+            assert_eq!(read(text), None, "{text}");
+        }
+    }
+}
diff --git c/src/ui/plan_view.rs w/src/ui/plan_view.rs
index e1277841..83345a36 100644
--- c/src/ui/plan_view.rs
+++ w/src/ui/plan_view.rs
@@ -7,7 +7,10 @@
 
 use crate::plan_view::{PlanKey, PlanView};
 use egui::{Color32, CornerRadius, Rect, Sense, Ui, WidgetInfo, pos2, vec2};
-use tabletist_db::plan::{AS_WRITTEN, CONDITION, Engine, Node, Plan, Summary};
+use tabletist_db::plan::{
+    AS_WRITTEN, Buffers, CONDITION, Engine, FILTERED, HAVING, INDEX_CONDITION, KEPT, Node,
+    POSSIBLE_KEYS, Plan, ROWS_EXAMINED, ROWS_READ, Summary,
+};
 
 use crate::i18n::{Locale, Msgid, fill, gettext, msgid, ngettext, numbers, pgettext, pmsgid};
 use crate::keymap::Command;
@@ -225,6 +228,23 @@ fn percent(locale: Locale, share: f64) -> String {
     )
 }
 
+/// A share MariaDB gives in percent, as [`percent`] writes it, but to
+/// two decimals below 1%: a condition that keeps 0.0059% of the rows
+/// keeps some, so "0%" would mislead.
+fn kept_share(locale: Locale, value: f64) -> String {
+    if value <= 0.0 || value >= 1.0 {
+        return percent(locale, value / 100.0);
+    }
+    let text = format!("{value:.2}");
+    let text = text.trim_end_matches('0').trim_end_matches('.');
+    let text = if text == "0" { "0.01" } else { text };
+    let point = numbers::marks(locale).1;
+    fill(
+        &pgettext(locale, "percent", "{n}%"),
+        &[("{n}", &text.replace('.', &point.to_string()))],
+    )
+}
+
 fn rows_text(locale: Locale, rows: f64) -> String {
     numbers::number(locale, rows.round().max(0.0) as u64)
 }
@@ -289,7 +309,22 @@ fn summary(ui: &mut Ui, rect: Rect, plan: &Plan, analyzed: bool, paint: Paint<'_
             };
             stats.push(stat(label, rows_text(locale, actual.rows * actual.loops)));
         }
-        if let Some(buffers) = root.buffers {
+        // MariaDB counts each table's pages by itself: the plan's are
+        // all of them.
+        let (buffers, label) = match plan.engine {
+            Engine::MariaDb => (
+                plan.nodes
+                    .iter()
+                    .filter_map(|node| node.buffers)
+                    .reduce(|left, right| Buffers {
+                        shared_hit: left.shared_hit + right.shared_hit,
+                        shared_read: left.shared_read + right.shared_read,
+                    }),
+                msgid("Pages"),
+            ),
+            Engine::Postgres | Engine::MySql | Engine::Sqlite => (root.buffers, msgid("Buffers")),
+        };
+        if let Some(buffers) = buffers {
             let all = buffers.shared_hit + buffers.shared_read;
             let disk = if all > 0 {
                 buffers.shared_read as f64 / all as f64
@@ -302,9 +337,15 @@ fn summary(ui: &mut Ui, rect: Rect, plan: &Plan, analyzed: bool, paint: Paint<'_
             );
             stats.push(Stat {
                 after: Some(format!(" · {}", paint.said(from_disk))),
-                ..stat(msgid("Buffers"), numbers::number(locale, all))
+                ..stat(label, numbers::number(locale, all))
             });
         }
+    } else if plan.engine == Engine::MariaDb {
+        // MariaDB costs each table by itself, and guesses no rows for the
+        // query as a whole.
+        if plan.total > 0.0 {
+            stats.push(stat(msgid("Total cost"), decimal(locale, plan.total)));
+        }
     } else if let Some(estimate) = plan.nodes.iter().find_map(|node| node.estimate) {
         // MySQL estimates no sort or temporary table: the totals are the
         // highest step's that has them.
@@ -398,7 +439,6 @@ fn summary(ui: &mut Ui, rect: Rect, plan: &Plan, analyzed: bool, paint: Paint<'_
         // least where the first sentence still fits whole. A plan of steps
         // alone has no bar: what it lacks, and what its two reads mean.
         // MySQL's also says why some steps have no cost.
-        let mysql = is_mysql(plan.engine);
         let (first, second) = if shape_only && look.terminal {
             (
                 paint.said(gettext(locale, "No costs, rows or times, nothing ran")),
@@ -423,20 +463,27 @@ fn summary(ui: &mut Ui, rect: Rect, plan: &Plan, analyzed: bool, paint: Paint<'_
         } else if look.terminal {
             (
                 paint.said(gettext(locale, "Estimates only, nothing ran")),
-                paint.said(if mysql {
-                    gettext(locale, "MySQL costs only joins and scans")
-                } else {
-                    gettext(locale, "EXPLAIN ANALYZE measures")
+                paint.said(match plan.engine {
+                    Engine::MySql => gettext(locale, "MySQL costs only joins and scans"),
+                    Engine::MariaDb => gettext(locale, "ANALYZE FORMAT=JSON measures"),
+                    Engine::Postgres | Engine::Sqlite => {
+                        gettext(locale, "EXPLAIN ANALYZE measures")
+                    }
                 }),
             )
         } else {
             (
                 gettext(locale, "Estimates only: nothing ran.").into_owned(),
-                if mysql {
+                if plan.engine == Engine::MySql {
                     gettext(
                         locale,
                         "MySQL costs only the joins and scans. EXPLAIN ANALYZE runs it and measures time and rows.",
                     )
+                } else if plan.engine == Engine::MariaDb {
+                    gettext(
+                        locale,
+                        "ANALYZE FORMAT=JSON runs it and measures time and rows.",
+                    )
                 } else {
                     gettext(
                         locale,
@@ -578,24 +625,42 @@ pub(super) fn tree_note(look: &Look, locale: Locale, timed: bool, source: Engine
     // Two sentences on macOS, two parts of one line in the terminal: each
     // look's words are its own msgids, the full stops inside them. MySQL's
     // first part also says what a dash stands for.
-    let first = match (look.terminal, timed, is_mysql(source)) {
-        (true, true, true) => Some(gettext(
+    let first = match (source, look.terminal, timed) {
+        (Engine::MySql, true, true) => Some(gettext(
             locale,
             "Time is per operation, children excluded, loops counted · – where MySQL gives no estimate",
         )),
-        (true, false, true) => Some(gettext(
+        (Engine::MySql, true, false) => Some(gettext(
             locale,
             "Cost is MySQL's estimate, children excluded · – where MySQL gives none",
         )),
-        (false, true, true) => Some(gettext(
+        (Engine::MySql, false, true) => Some(gettext(
             locale,
             "Time is per operation, children excluded, loops counted; – where MySQL gives no estimate.",
         )),
-        (false, false, true) => Some(gettext(
+        (Engine::MySql, false, false) => Some(gettext(
             locale,
             "Cost is MySQL's estimate in its own units, children excluded; – where MySQL gives none.",
         )),
-        (_, _, false) => None,
+        // MariaDB times its tables and sorts, and costs its tables, each
+        // by itself.
+        (Engine::MariaDb, true, true) => Some(gettext(
+            locale,
+            "Time is per operation, children excluded, loops counted · MariaDB times tables and sorts, – elsewhere",
+        )),
+        (Engine::MariaDb, true, false) => Some(gettext(
+            locale,
+            "Cost is MariaDB's estimate per table, – elsewhere · rows are per loop",
+        )),
+        (Engine::MariaDb, false, true) => Some(gettext(
+            locale,
+            "Time is per operation, children excluded, loops counted. MariaDB times tables and sorts; other steps show –.",
+        )),
+        (Engine::MariaDb, false, false) => Some(gettext(
+            locale,
+            "Cost is MariaDB's estimate in its own units. MariaDB costs each table; other steps show –. Rows are per loop.",
+        )),
+        (Engine::Postgres | Engine::Sqlite, _, _) => None,
     };
     let (postgres, second) = match (look.terminal, timed) {
         (true, true) => (
@@ -755,7 +820,11 @@ fn tree(
     let (rows_name, estimate_name) = if analyzed {
         (msgid("Rows"), msgid("Estimate"))
     } else {
-        (msgid("Rows (est.)"), msgid("Width"))
+        let fourth = match plan.engine {
+            Engine::MariaDb => msgid("Filtered"),
+            Engine::Postgres | Engine::MySql | Engine::Sqlite => msgid("Width"),
+        };
+        (msgid("Rows (est.)"), fourth)
     };
     // A word picked at run time is marked with `msgid` where it is
     // written, so `assets/i18n/update.sh` extracts it.
@@ -1196,13 +1265,13 @@ fn draw_line(
         center,
         paint.text(
             value_role,
-            value
-                .as_deref()
-                .unwrap_or(if is_mysql(plan.engine) && !plan.timed {
+            value.as_deref().unwrap_or(
+                if plan.engine == Engine::MariaDb || (plan.engine == Engine::MySql && !plan.timed) {
                     NONE
                 } else {
                     ""
-                }),
+                },
+            ),
             value_color,
         ),
     );
@@ -1257,7 +1326,7 @@ fn numbers_of(
     // MySQL leaves some steps without an estimate: the cell says so.
     let none = || match source {
         Engine::Postgres | Engine::Sqlite => None,
-        Engine::MySql => Some(NONE.to_owned()),
+        Engine::MySql | Engine::MariaDb => Some(NONE.to_owned()),
     };
     let estimated = |estimate: Option<tabletist_db::plan::Estimate>| {
         estimate
@@ -1272,14 +1341,30 @@ fn numbers_of(
             }
             (rows, estimated(estimate))
         }
-        (None, estimate) if !analyzed => match source {
-            Engine::Postgres | Engine::Sqlite => (
-                estimate.map_or_else(String::new, |estimate| rows_text(locale, estimate.rows)),
-                estimate.map(|estimate| numbers::number(locale, estimate.width)),
-            ),
-            // No width: the estimate's rows are the last column.
-            Engine::MySql => (estimated(estimate).unwrap_or_default(), None),
-        },
+        (None, estimate) if !analyzed => {
+            match source {
+                Engine::Postgres | Engine::Sqlite => (
+                    estimate.map_or_else(String::new, |estimate| rows_text(locale, estimate.rows)),
+                    estimate.map(|estimate| numbers::number(locale, estimate.width)),
+                ),
+                // No width: the estimate's rows are the last column.
+                Engine::MySql => (estimated(estimate).unwrap_or_default(), None),
+                // The rows it reads and the share its condition keeps.
+                Engine::MariaDb => {
+                    let number = |name: &str| item.property(name)?.parse::<f64>().ok();
+                    (
+                        number(ROWS_EXAMINED)
+                            .map_or_else(|| NONE.to_owned(), |rows| rows_text(locale, rows)),
+                        Some(
+                            number(FILTERED)
+                                .map_or_else(|| NONE.to_owned(), |share| kept_share(locale, share)),
+                        ),
+                    )
+                }
+            }
+        }
+        // A step MariaDB counts no rows for.
+        (None, estimate) if source == Engine::MariaDb => (NONE.to_owned(), estimated(estimate)),
         (None, estimate) => (String::new(), estimated(estimate)),
     }
 }
@@ -1291,26 +1376,19 @@ const NONE: &str = "–";
 /// what was found, or PostgreSQL's widths. MySQL has no widths.
 fn fourth_column(plan: &Plan, analyzed: bool) -> bool {
     match plan.engine {
-        Engine::Postgres => true,
+        Engine::Postgres | Engine::MariaDb => true,
         Engine::MySql => analyzed,
         Engine::Sqlite => false,
     }
 }
 
-/// Whether MySQL wrote the plan. A match, so that an engine added to
-/// `Engine` must be decided for here.
-fn is_mysql(engine: Engine) -> bool {
-    match engine {
-        Engine::Postgres | Engine::Sqlite => false,
-        Engine::MySql => true,
-    }
-}
-
 /// How a details line's value is written: an expression (a filter, a
 /// condition, a key, an output list) in mono, as PostgreSQL wrote it;
 /// any other in the macOS look's semibold sans. All mono in the terminal.
 fn value_role(look: &Look, name: &str) -> TextRole {
     let expression = name == CONDITION
+        || name == INDEX_CONDITION
+        || name == HAVING
         || name == AS_WRITTEN
         || name.ends_with("Cond")
         || name.ends_with("Key")
@@ -1395,9 +1473,80 @@ fn detail_lines(source: Engine, item: &Node, paint: Paint<'_>) -> Vec<(String, S
             }
             lines
         }
+        Engine::MariaDb => mariadb_lines(item, paint),
     }
 }
 
+/// MariaDB's details: its conditions as written; what a table read and
+/// kept, or (before it ran) its keys and what it guessed; its pages.
+fn mariadb_lines(item: &Node, paint: Paint<'_>) -> Vec<(String, String, String)> {
+    let locale = paint.locale;
+    let said = |text: Msgid| paint.said(text.say(locale).into_owned());
+    let number = |name: &str| item.property(name)?.parse::<f64>().ok();
+    let share = |value: f64| kept_share(locale, value);
+    let mut lines = Vec::new();
+    for (key, name) in [
+        (CONDITION, msgid("Condition")),
+        (INDEX_CONDITION, msgid("Index condition")),
+        (HAVING, msgid("Having")),
+    ] {
+        if let Some(value) = item.property(key) {
+            lines.push((key.to_owned(), said(name), value.to_owned()));
+        }
+    }
+    if item.never_executed {
+        let value = gettext(locale, "never executed").into_owned();
+        lines.push((String::new(), said(msgid("Actual")), paint.said(value)));
+    } else if let (Some(read), Some(kept)) = (number(ROWS_READ), number(KEPT)) {
+        let value = fill(
+            &gettext(locale, "{rows} · kept {percent}"),
+            &[
+                ("{rows}", &rows_text(locale, read)),
+                ("{percent}", &share(kept)),
+            ],
+        );
+        lines.push((String::new(), said(msgid("Rows read")), paint.said(value)));
+    } else {
+        if let Some(keys) = item.property(POSSIBLE_KEYS) {
+            lines.push((
+                POSSIBLE_KEYS.to_owned(),
+                said(msgid("Possible keys")),
+                keys.to_owned(),
+            ));
+        }
+        if let (Some(rows), Some(filtered)) = (number(ROWS_EXAMINED), number(FILTERED)) {
+            let value = fill(
+                &gettext(locale, "{rows} · {percent} kept"),
+                &[
+                    ("{rows}", &rows_text(locale, rows)),
+                    ("{percent}", &share(filtered)),
+                ],
+            );
+            lines.push((
+                String::new(),
+                said(msgid("Rows examined")),
+                paint.said(value),
+            ));
+        }
+    }
+    if let Some(buffers) = item.buffers {
+        let all = buffers.shared_hit + buffers.shared_read;
+        let value = if buffers.shared_read > 0 {
+            fill(
+                &gettext(locale, "{pages} · {read} read from disk"),
+                &[
+                    ("{pages}", &numbers::number(locale, all)),
+                    ("{read}", &numbers::number(locale, buffers.shared_read)),
+                ],
+            )
+        } else {
+            numbers::number(locale, all)
+        };
+        lines.push((String::new(), said(msgid("Pages")), paint.said(value)));
+    }
+    lines
+}
+
 /// A node's lines under its own, laid out: each name, then its value as
 /// written, which may run over more than one line.
 struct Details {
@@ -1544,6 +1693,10 @@ fn raw(ui: &mut Ui, rect: Rect, shown: &Shown<'_>, paint: Paint<'_>) -> bool {
                 locale,
                 "The plan as SQLite's shell draws it. Select to copy part of it.",
             ),
+            Engine::MariaDb => gettext(
+                locale,
+                "The plan as MariaDB wrote it. Select to copy part of it.",
+            ),
         };
         let note = Note {
             first: first.into_owned(),
@@ -1802,6 +1955,17 @@ pub fn switch(
 mod tests {
     use super::*;
 
+    #[test]
+    fn a_small_kept_share_is_not_written_as_none() {
+        let locale = Locale::default();
+        assert_eq!(kept_share(locale, 100.0), "100%");
+        assert_eq!(kept_share(locale, 75.85), "76%");
+        assert_eq!(kept_share(locale, 0.7585), "0.76%");
+        assert_eq!(kept_share(locale, 0.5), "0.5%");
+        assert_eq!(kept_share(locale, 0.0059), "0.01%");
+        assert_eq!(kept_share(locale, 0.0), "0%");
+    }
+
     #[test]
     fn a_height_inside_open_details_is_on_their_line() {
         let places = Places {
````

The fixtures:

`crates/tabletist-db/fixtures/plans/mariadb_analyze.json`:

````json
{
  "query_optimization": {
    "r_total_time_ms": 0.077957356
  },
  "query_block": {
    "select_id": 1,
    "cost": 1.90160188,
    "r_loops": 1,
    "r_total_time_ms": 1.504620124,
    "filesort": {
      "sort_key": "count(0) desc",
      "r_loops": 1,
      "r_total_time_ms": 0.037127329,
      "r_used_priority_queue": false,
      "r_output_rows": 412,
      "r_buffer_size": "9KiB",
      "r_sort_mode": "sort_key,rowid",
      "temporary_table": {
        "nested_loop": [
          {
            "table": {
              "table_name": "c",
              "access_type": "range",
              "possible_keys": ["publisher_id", "kind_created"],
              "key": "kind_created",
              "key_length": "47",
              "used_key_parts": ["kind", "created_at"],
              "loops": 1,
              "r_loops": 1,
              "rows": 963,
              "r_rows": 963,
              "cost": 1.03943696,
              "r_table_time_ms": 0.684778461,
              "r_other_time_ms": 0.039304797,
              "r_engine_stats": {
                "pages_accessed": 1934
              },
              "filtered": 100,
              "r_filtered": 100,
              "index_condition": "c.kind = 'ebook' and c.created_at >= '2026-09-20 15:43:49'"
            }
          },
          {
            "table": {
              "table_name": "p",
              "access_type": "eq_ref",
              "possible_keys": ["PRIMARY"],
              "key": "PRIMARY",
              "key_length": "4",
              "used_key_parts": ["id"],
              "ref": ["tabletist.c.publisher_id"],
              "loops": 963,
              "r_loops": 963,
              "rows": 1,
              "r_rows": 1,
              "cost": 0.86216492,
              "r_table_time_ms": 0.312983383,
              "r_other_time_ms": 0.415254122,
              "r_engine_stats": {
                "pages_accessed": 963
              },
              "filtered": 100,
              "r_filtered": 100
            }
          }
        ]
      }
    }
  }
}
````

`crates/tabletist-db/fixtures/plans/mariadb_explain.json`:

````json
{
  "query_block": {
    "select_id": 1,
    "cost": 1.90160188,
    "filesort": {
      "sort_key": "count(0) desc",
      "temporary_table": {
        "nested_loop": [
          {
            "table": {
              "table_name": "c",
              "access_type": "range",
              "possible_keys": ["publisher_id", "kind_created"],
              "key": "kind_created",
              "key_length": "47",
              "used_key_parts": ["kind", "created_at"],
              "loops": 1,
              "rows": 963,
              "cost": 1.03943696,
              "filtered": 100,
              "index_condition": "c.kind = 'ebook' and c.created_at >= <cache>(current_timestamp() - interval 90 day)"
            }
          },
          {
            "table": {
              "table_name": "p",
              "access_type": "eq_ref",
              "possible_keys": ["PRIMARY"],
              "key": "PRIMARY",
              "key_length": "4",
              "used_key_parts": ["id"],
              "ref": ["tabletist.c.publisher_id"],
              "loops": 963,
              "rows": 1,
              "cost": 0.86216492,
              "filtered": 100
            }
          }
        ]
      }
    }
  }
}
````

The other seven are as recorded; their shapes are in `other_shapes_read_as_their_steps`.

- [ ] **Step 5: Run the tests and see them pass, and the workspace build**

Run: `cargo test -p tabletist-db --lib plan:: && cargo clippy --workspace --all-targets -- -D warnings`
Expected: `test result: ok. 94 passed`; clippy clean.

- [ ] **Step 6: Commit**

```bash
git add crates/tabletist-db/src/plan.rs crates/tabletist-db/src/plan/mariadb.rs crates/tabletist-db/fixtures/plans/mariadb_*.json src/ui/plan_view.rs
git commit -m "Read MariaDB's plans into the plan tree"
```

### Task 2: The view's tests, and the new messages

**Files:** modify `src/ui/plan_view_tests.rs`, `assets/i18n/tabletist.pot`, `assets/i18n/ru.po`, `assets/i18n/pt-BR.po`.

- [ ] **Step 1: Write the view's tests**

````diff
diff --git c/src/ui/plan_view_tests.rs w/src/ui/plan_view_tests.rs
index d576aef8..7e5aaa79 100644
--- c/src/ui/plan_view_tests.rs
+++ w/src/ui/plan_view_tests.rs
@@ -1522,3 +1522,82 @@ fn mysql_s_details_say_what_was_guessed_found_and_written() {
     harness.press(Key::Enter, Modifiers::NONE);
     assert!(shows(&mut harness, "Condition"));
 }
+
+const MARIADB_ANALYZE: &str =
+    include_str!("../../crates/tabletist-db/fixtures/plans/mariadb_analyze.json");
+
+/// MariaDB's answer to a typed ANALYZE FORMAT=JSON: one cell under
+/// `ANALYZE`.
+fn mariadb_cell(text: &str) -> StatementOutcome {
+    StatementOutcome::Rows {
+        columns: vec![ColumnMeta {
+            name: "ANALYZE".to_owned(),
+            type_name: "LONGTEXT".to_owned(),
+            kind: ValueKind::Text,
+        }],
+        rows: vec![vec![Value::Text(text.into())]],
+        truncated: false,
+        origins: Vec::new(),
+    }
+}
+
+#[test]
+fn mariadb_s_analyzed_plan_draws_as_a_tree() {
+    for look in Look::ALL {
+        let (mut harness, _tab) = ran_on_mysql(look, mariadb_cell(MARIADB_ANALYZE));
+        let said = |text: &str| {
+            if look.terminal {
+                text.to_lowercase()
+            } else {
+                text.to_owned()
+            }
+        };
+        for text in [
+            "Sort".to_owned(),
+            "Temporary table".to_owned(),
+            "Nested loop".to_owned(),
+            "Index range scan".to_owned(),
+            "on c using kind_created".to_owned(),
+            "Single-row index lookup".to_owned(),
+            "on p using PRIMARY".to_owned(),
+            said("Execution"),
+            said("Pages"),
+            "2,897".to_owned(),
+            // Steps MariaDB does not time.
+            "–".to_owned(),
+        ] {
+            assert!(
+                shows(&mut harness, &text),
+                "{text} in {}: {:?}",
+                look.name,
+                labels(&harness.settle())
+            );
+        }
+        assert!(!shows(&mut harness, &said("Buffers")), "{}", look.name);
+        assert!(!harness.has("Row 1"), "{}", look.name);
+    }
+}
+
+#[test]
+fn mariadb_s_details_say_what_a_table_read_and_kept() {
+    let (mut harness, tab) = ran_on_mysql(Look::macos(), mariadb_cell(MARIADB_ANALYZE));
+    for _ in 0..3 {
+        harness.press(Key::ArrowDown, Modifiers::NONE);
+    }
+    harness.press(Key::Enter, Modifiers::NONE);
+    assert_eq!(sql(&harness, tab).plan_view.details, Some(3));
+    for text in [
+        "Index condition",
+        "c.kind = 'ebook' and c.created_at >= '2026-09-20 15:43:49'",
+        "Rows read",
+        "963 · kept 100%",
+        "Pages",
+        "1,934",
+    ] {
+        assert!(
+            shows(&mut harness, text),
+            "{text}: {:?}",
+            labels(&harness.settle())
+        );
+    }
+}
````

- [ ] **Step 2: Run them**

Run: `cargo test --lib mariadb_s_`
Expected: `test result: ok. 2 passed`. (The view was written in Task 1: these pin it in both looks.)

- [ ] **Step 3: Update the catalogs and translate the 16 new messages**

Run: `assets/i18n/update.sh`, then fill the Russian and Brazilian Portuguese `msgstr`s:

````diff
diff --git c/assets/i18n/pt-BR.po w/assets/i18n/pt-BR.po
index 7c4a20b8..70820885 100644
--- c/assets/i18n/pt-BR.po
+++ w/assets/i18n/pt-BR.po
@@ -7,7 +7,7 @@ msgid ""
 msgstr ""
 "Project-Id-Version: Tabletist\n"
 "Report-Msgid-Bugs-To: https://github.com/igor-alexandrov/tabletist/issues\n"
-"POT-Creation-Date: 2026-12-19 23:25-0500\n"
+"POT-Creation-Date: 2026-12-19 23:35-0500\n"
 "PO-Revision-Date: 2026-11-19 16:11-0500\n"
 "Last-Translator: Automatically generated\n"
 "Language-Team: none\n"
@@ -5990,7 +5990,7 @@ msgstr "DDL"
 msgid "Detail"
 msgstr "Detalhe"
 
-#: src/ui/data_view.rs
+#: src/ui/data_view.rs src/ui/plan_view.rs
 msgid "Filtered"
 msgstr "Filtrado"
 
@@ -8972,6 +8972,14 @@ msgstr "segredos: Acesso às Chaves"
 msgid "secrets: keyring"
 msgstr "segredos: chaveiro"
 
+#: src/ui/plan_view.rs
+msgid "ANALYZE FORMAT=JSON measures"
+msgstr "ANALYZE FORMAT=JSON mede"
+
+#: src/ui/plan_view.rs
+msgid "ANALYZE FORMAT=JSON runs it and measures time and rows."
+msgstr "ANALYZE FORMAT=JSON executa a instrução e mede o tempo e as linhas."
+
 #: src/ui/plan_view.rs
 msgid "Actual"
 msgstr "Real"
@@ -9004,6 +9012,19 @@ msgstr "Custo"
 msgid "Cost (self)"
 msgstr "Custo (próprio)"
 
+#: src/ui/plan_view.rs
+msgid ""
+"Cost is MariaDB's estimate in its own units. MariaDB costs each table; other "
+"steps show –. Rows are per loop."
+msgstr ""
+"O custo é a estimativa do MariaDB em suas próprias unidades. O MariaDB "
+"estima cada tabela; os outros passos mostram –. As linhas são por laço."
+
+#: src/ui/plan_view.rs
+msgid "Cost is MariaDB's estimate per table, – elsewhere · rows are per loop"
+msgstr ""
+"O custo é a estimativa do MariaDB por tabela, – nos demais · linhas por laço"
+
 #: src/ui/plan_view.rs
 msgid ""
 "Cost is MySQL's estimate in its own units, children excluded; – where MySQL "
@@ -9066,6 +9087,14 @@ msgstr "Ramos rápidos começam recolhidos"
 msgid "Fast branches start folded."
 msgstr "Ramos rápidos começam recolhidos."
 
+#: src/ui/plan_view.rs
+msgid "Having"
+msgstr "HAVING"
+
+#: src/ui/plan_view.rs
+msgid "Index condition"
+msgstr "Condição de índice"
+
 #: src/ui/plan_view.rs
 msgid "MySQL costs only joins and scans"
 msgstr "O MySQL estima o custo só de junções e leituras"
@@ -9086,6 +9115,10 @@ msgstr "Sem custos, linhas ou tempos, nada foi executado"
 msgid "Operation"
 msgstr "Operação"
 
+#: src/ui/plan_view.rs
+msgid "Pages"
+msgstr "Páginas"
+
 #. Translators: what a screen reader calls the view of a query plan
 #. shown in Results.
 #: src/ui/plan_view.rs
@@ -9100,6 +9133,10 @@ msgstr "Visualização do plano"
 msgid "Planning"
 msgstr "Planejamento"
 
+#: src/ui/plan_view.rs
+msgid "Possible keys"
+msgstr "Chaves possíveis"
+
 #: src/ui/plan_view.rs
 msgid "Raw"
 msgstr "Texto"
@@ -9108,6 +9145,14 @@ msgstr "Texto"
 msgid "Rows (est.)"
 msgstr "Linhas (est.)"
 
+#: src/ui/plan_view.rs
+msgid "Rows examined"
+msgstr "Linhas examinadas"
+
+#: src/ui/plan_view.rs
+msgid "Rows read"
+msgstr "Linhas lidas"
+
 #: src/ui/plan_view.rs
 msgid "Rows returned"
 msgstr "Linhas retornadas"
@@ -9135,6 +9180,10 @@ msgstr "Tempo próprio"
 msgid "Steps"
 msgstr "Passos"
 
+#: src/ui/plan_view.rs
+msgid "The plan as MariaDB wrote it. Select to copy part of it."
+msgstr "O plano como o MariaDB o escreveu. Selecione para copiar parte dele."
+
 #: src/ui/plan_view.rs
 msgid "The plan as MySQL wrote it. Select to copy part of it."
 msgstr "O plano como o MySQL o escreveu. Selecione para copiar parte dele."
@@ -9173,6 +9222,14 @@ msgstr "Tempo (próprio)"
 msgid "Time is per operation, children excluded, loops counted"
 msgstr "O tempo é por operação, sem as operações filhas, contando os loops"
 
+#: src/ui/plan_view.rs
+msgid ""
+"Time is per operation, children excluded, loops counted · MariaDB times "
+"tables and sorts, – elsewhere"
+msgstr ""
+"Tempo por operação, sem as filhas, contando os laços · o MariaDB mede "
+"tabelas e ordenações, – nos demais"
+
 #: src/ui/plan_view.rs
 msgid ""
 "Time is per operation, children excluded, loops counted · – where MySQL "
@@ -9185,6 +9242,14 @@ msgstr ""
 msgid "Time is per operation, children excluded, loops counted."
 msgstr "O tempo é por operação, sem as operações filhas, contando os loops."
 
+#: src/ui/plan_view.rs
+msgid ""
+"Time is per operation, children excluded, loops counted. MariaDB times "
+"tables and sorts; other steps show –."
+msgstr ""
+"Tempo por operação, sem as filhas, contando os laços. O MariaDB mede tabelas "
+"e ordenações; os outros passos mostram –."
+
 #: src/ui/plan_view.rs
 msgid ""
 "Time is per operation, children excluded, loops counted; – where MySQL gives "
@@ -9288,6 +9353,11 @@ msgctxt "percent"
 msgid "{n}%"
 msgstr "{n}%"
 
+#: src/ui/plan_view.rs
+#, rust-format
+msgid "{pages} · {read} read from disk"
+msgstr "{pages} · {read} lidas do disco"
+
 #: src/ui/plan_view.rs
 #, rust-format
 msgid "{percent} from disk"
@@ -9303,6 +9373,16 @@ msgstr "{percent} do custo"
 msgid "{percent} of time"
 msgstr "{percent} do tempo"
 
+#: src/ui/plan_view.rs
+#, rust-format
+msgid "{rows} · kept {percent}"
+msgstr "{rows} · mantidas {percent}"
+
+#: src/ui/plan_view.rs
+#, rust-format
+msgid "{rows} · {percent} kept"
+msgstr "{rows} · {percent} mantidas"
+
 #: src/ui/plan_view.rs
 #, rust-format
 msgid "{times}× off"
diff --git c/assets/i18n/ru.po w/assets/i18n/ru.po
index 99f7ebc2..c767b9ff 100644
--- c/assets/i18n/ru.po
+++ w/assets/i18n/ru.po
@@ -7,7 +7,7 @@ msgid ""
 msgstr ""
 "Project-Id-Version: Tabletist\n"
 "Report-Msgid-Bugs-To: https://github.com/igor-alexandrov/tabletist/issues\n"
-"POT-Creation-Date: 2026-12-19 23:25-0500\n"
+"POT-Creation-Date: 2026-12-19 23:35-0500\n"
 "PO-Revision-Date: 2026-11-17 22:38-0500\n"
 "Last-Translator: Automatically generated\n"
 "Language-Team: none\n"
@@ -6024,7 +6024,7 @@ msgstr "DDL"
 msgid "Detail"
 msgstr "Подробности"
 
-#: src/ui/data_view.rs
+#: src/ui/data_view.rs src/ui/plan_view.rs
 msgid "Filtered"
 msgstr "Отфильтровано"
 
@@ -9078,6 +9078,14 @@ msgstr "секреты: связка ключей"
 msgid "secrets: keyring"
 msgstr "секреты: связка ключей"
 
+#: src/ui/plan_view.rs
+msgid "ANALYZE FORMAT=JSON measures"
+msgstr "ANALYZE FORMAT=JSON измеряет"
+
+#: src/ui/plan_view.rs
+msgid "ANALYZE FORMAT=JSON runs it and measures time and rows."
+msgstr "ANALYZE FORMAT=JSON выполняет запрос и измеряет время и строки."
+
 #: src/ui/plan_view.rs
 msgid "Actual"
 msgstr "Фактически"
@@ -9110,6 +9118,18 @@ msgstr "Стоимость"
 msgid "Cost (self)"
 msgstr "Стоимость (своя)"
 
+#: src/ui/plan_view.rs
+msgid ""
+"Cost is MariaDB's estimate in its own units. MariaDB costs each table; other "
+"steps show –. Rows are per loop."
+msgstr ""
+"Стоимость: оценка MariaDB в её собственных единицах. MariaDB оценивает "
+"каждую таблицу; у остальных шагов –. Строки указаны на цикл."
+
+#: src/ui/plan_view.rs
+msgid "Cost is MariaDB's estimate per table, – elsewhere · rows are per loop"
+msgstr "Стоимость: оценка MariaDB по таблице, – у остальных · строки на цикл"
+
 #: src/ui/plan_view.rs
 msgid ""
 "Cost is MySQL's estimate in its own units, children excluded; – where MySQL "
@@ -9171,6 +9191,14 @@ msgstr "Быстрые ветви сначала свёрнуты"
 msgid "Fast branches start folded."
 msgstr "Быстрые ветви сначала свёрнуты."
 
+#: src/ui/plan_view.rs
+msgid "Having"
+msgstr "HAVING"
+
+#: src/ui/plan_view.rs
+msgid "Index condition"
+msgstr "Условие индекса"
+
 #: src/ui/plan_view.rs
 msgid "MySQL costs only joins and scans"
 msgstr "MySQL оценивает только соединения и чтения"
@@ -9191,6 +9219,10 @@ msgstr "Ни стоимости, ни строк, ни времени, ниче
 msgid "Operation"
 msgstr "Операция"
 
+#: src/ui/plan_view.rs
+msgid "Pages"
+msgstr "Страницы"
+
 #. Translators: what a screen reader calls the view of a query plan
 #. shown in Results.
 #: src/ui/plan_view.rs
@@ -9205,6 +9237,10 @@ msgstr "Вид плана"
 msgid "Planning"
 msgstr "Планирование"
 
+#: src/ui/plan_view.rs
+msgid "Possible keys"
+msgstr "Возможные ключи"
+
 #: src/ui/plan_view.rs
 msgid "Raw"
 msgstr "Текст"
@@ -9213,6 +9249,14 @@ msgstr "Текст"
 msgid "Rows (est.)"
 msgstr "Строки (оц.)"
 
+#: src/ui/plan_view.rs
+msgid "Rows examined"
+msgstr "Строк просмотрено"
+
+#: src/ui/plan_view.rs
+msgid "Rows read"
+msgstr "Строк прочитано"
+
 #: src/ui/plan_view.rs
 msgid "Rows returned"
 msgstr "Возвращено строк"
@@ -9239,6 +9283,12 @@ msgstr "Своё время"
 msgid "Steps"
 msgstr "Шаги"
 
+#: src/ui/plan_view.rs
+msgid "The plan as MariaDB wrote it. Select to copy part of it."
+msgstr ""
+"План в том виде, в каком его вывел MariaDB. Выделите часть, чтобы "
+"скопировать её."
+
 #: src/ui/plan_view.rs
 msgid "The plan as MySQL wrote it. Select to copy part of it."
 msgstr ""
@@ -9279,6 +9329,14 @@ msgstr "Время (своё)"
 msgid "Time is per operation, children excluded, loops counted"
 msgstr "Время каждой операции, без дочерних, с учётом циклов"
 
+#: src/ui/plan_view.rs
+msgid ""
+"Time is per operation, children excluded, loops counted · MariaDB times "
+"tables and sorts, – elsewhere"
+msgstr ""
+"Время по операциям, без дочерних, с учётом циклов · MariaDB замеряет таблицы "
+"и сортировки, – у остальных"
+
 #: src/ui/plan_view.rs
 msgid ""
 "Time is per operation, children excluded, loops counted · – where MySQL "
@@ -9291,6 +9349,14 @@ msgstr ""
 msgid "Time is per operation, children excluded, loops counted."
 msgstr "Время каждой операции, без дочерних, с учётом циклов."
 
+#: src/ui/plan_view.rs
+msgid ""
+"Time is per operation, children excluded, loops counted. MariaDB times "
+"tables and sorts; other steps show –."
+msgstr ""
+"Время по операциям, без дочерних, с учётом циклов. MariaDB замеряет таблицы "
+"и сортировки; у остальных шагов –."
+
 #: src/ui/plan_view.rs
 msgid ""
 "Time is per operation, children excluded, loops counted; – where MySQL gives "
@@ -9398,6 +9464,11 @@ msgctxt "percent"
 msgid "{n}%"
 msgstr "{n}%"
 
+#: src/ui/plan_view.rs
+#, rust-format
+msgid "{pages} · {read} read from disk"
+msgstr "{pages} · {read} прочитано с диска"
+
 #: src/ui/plan_view.rs
 #, rust-format
 msgid "{percent} from disk"
@@ -9413,6 +9484,16 @@ msgstr "{percent} стоимости"
 msgid "{percent} of time"
 msgstr "{percent} времени"
 
+#: src/ui/plan_view.rs
+#, rust-format
+msgid "{rows} · kept {percent}"
+msgstr "{rows} · оставлено {percent}"
+
+#: src/ui/plan_view.rs
+#, rust-format
+msgid "{rows} · {percent} kept"
+msgstr "{rows} · оставлено {percent}"
+
 #: src/ui/plan_view.rs
 #, rust-format
 msgid "{times}× off"
````

- [ ] **Step 4: Check them**

Run: `assets/i18n/update.sh --check`
Expected: exits 0, `2953 translated messages.` for each catalog.

- [ ] **Step 5: Commit**

```bash
git add src/ui/plan_view_tests.rs assets/i18n/
git commit -m "Draw MariaDB's plans as the MariaDB boards show them"
```

### Task 3: The server test, and the docs

**Files:** modify `crates/tabletist-db/tests/mysql.rs`, `docs/src/content/docs/sql-editor.md`.

- [ ] **Step 1: Write the server test**

````diff
diff --git c/crates/tabletist-db/tests/mysql.rs w/crates/tabletist-db/tests/mysql.rs
index f69eb1f4..4d30a6f2 100644
--- c/crates/tabletist-db/tests/mysql.rs
+++ w/crates/tabletist-db/tests/mysql.rs
@@ -5531,3 +5531,61 @@ async fn mysql_s_plans_read_as_trees() {
         assert!(!json.analyzed(), "{json:?}");
     }
 }
+
+#[tokio::test]
+async fn mariadb_s_analyze_reads_as_a_tree_and_a_write_is_refused() {
+    let Some(connection) = connect().await else {
+        return;
+    };
+    if !on_mariadb(&connection).await {
+        return;
+    }
+    let query = "SELECT u.name, count(*) AS n FROM users u JOIN orders o ON o.user_id = u.id \
+                 WHERE o.total > 0 GROUP BY u.name ORDER BY n DESC";
+    // A typed ANALYZE FORMAT=JSON ran it: the tables say what they did.
+    let analyzed = mysql_plan(&connection, &format!("ANALYZE FORMAT=JSON {query}"))
+        .await
+        .expect("ANALYZE FORMAT=JSON reads as a plan");
+    assert_eq!(analyzed.engine, tabletist_db::plan::Engine::MariaDb);
+    assert!(analyzed.analyzed() && analyzed.timed, "{analyzed:?}");
+    assert!(analyzed.execution_ms.is_some(), "{analyzed:?}");
+    let tables: Vec<&tabletist_db::plan::Node> = analyzed
+        .nodes
+        .iter()
+        .filter(|node| node.estimate.is_some())
+        .collect();
+    assert_eq!(tables.len(), 2, "{analyzed:?}");
+    for table in tables {
+        assert!(
+            table.actual.is_some() && table.self_ms.is_some(),
+            "{table:?}"
+        );
+        assert!(table.target.starts_with("on "), "{table:?}");
+    }
+    // EXPLAIN FORMAT=JSON's column is MySQL's name: not read before the
+    // app knows the server is MariaDB.
+    assert!(
+        mysql_plan(&connection, &format!("EXPLAIN FORMAT=JSON {query}"))
+            .await
+            .is_none()
+    );
+    // ANALYZE runs the statement: a write in a read-only run is refused
+    // as PostgreSQL's is, by its SQLSTATE.
+    let outcome = run(
+        &connection,
+        "ANALYZE FORMAT=JSON UPDATE orders SET total = total WHERE id < 0",
+        10,
+    )
+    .await
+    .unwrap();
+    assert!(
+        matches!(
+            &outcome.results.last().unwrap().outcome,
+            StatementOutcome::Error {
+                error: Error::Query { code: Some(code), .. },
+                ..
+            } if code == "25006"
+        ),
+        "{outcome:?}"
+    );
+}
````

- [ ] **Step 2: Run it on MariaDB and on MySQL**

Run: `TABLETIST_TEST_MYSQL_URL=mysql://tabletist:tabletist@localhost:53307/tabletist cargo test -p tabletist-db --test mysql`
Expected: all pass, `mariadb_s_analyze_reads_as_a_tree_and_a_write_is_refused` among them. With `…@localhost:53306/tabletist` (MySQL) it returns early and passes. CI runs it in both jobs: grep the `mariadb` job's log for `mariadb_s_analyze_reads_as_a_tree_and_a_write_is_refused ... ok`.

- [ ] **Step 3: Write the docs**

````diff
diff --git c/docs/src/content/docs/sql-editor.md w/docs/src/content/docs/sql-editor.md
index c1c4891b..e645f9f1 100644
--- c/docs/src/content/docs/sql-editor.md
+++ w/docs/src/content/docs/sql-editor.md
@@ -117,7 +117,9 @@ The operation that takes the most is marked in red with its share ("92% of time"
 
 Text plans and `FORMAT JSON` plans both show as a tree. A text plan longer than the row limit shows as rows, with a note; where **Show all** is offered (a run that only read), it reads the plan as a tree.
 
-On MySQL, plain `EXPLAIN` (MySQL's table) and the first version of `FORMAT=JSON` stay rows; its second version (`SET explain_json_format_version = 2`, the default from MySQL 9.5) shows as a tree. MySQL reports no planning time, buffers or widths, and no estimate for a sort or a temporary table: those cells show –. An operation's details show its condition, what MySQL estimated and found, and its line as MySQL wrote it. MariaDB's plans are not read yet.
+On MySQL, plain `EXPLAIN` (MySQL's table) and the first version of `FORMAT=JSON` stay rows; its second version (`SET explain_json_format_version = 2`, the default from MySQL 9.5) shows as a tree. MySQL reports no planning time, buffers or widths, and no estimate for a sort or a temporary table: those cells show –. An operation's details show its condition, what MySQL estimated and found, and its line as MySQL wrote it.
+
+On MariaDB, a typed `ANALYZE FORMAT=JSON` shows as a tree. Remember that `ANALYZE` runs the statement. Each table is one line, named as MySQL names it ("Table scan", "Single-row index lookup"), and tables joined together hang under one Nested loop line, in the order they are joined. MariaDB times and costs only its tables and sorts, each by itself: other lines show –. The summary shows the pages the tables read instead of buffers. An operation's details show its conditions, the rows it read and the share its condition kept, and its pages. `EXPLAIN FORMAT=JSON` and plain `EXPLAIN` stay rows for now.
 
 Run an `EXPLAIN QUERY PLAN` on SQLite and Results shows its steps as a tree, each under the step it belongs to, in SQLite's own words: `SCAN` reads a whole table and `SEARCH` reads part of it through an index. SQLite's plan has no costs, rows or times, so nothing is marked, nothing starts folded, and a step has no details to open. **Raw** shows the plan as SQLite's shell draws it, and **Copy plan** copies that text. SQLite's plain `EXPLAIN`, its program, shows as rows.
 
````

- [ ] **Step 4: Run everything**

Run: `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`
Expected: clean; all pass (server tests print "skipped" without their URLs).

- [ ] **Step 5: Commit**

```bash
git add crates/tabletist-db/tests/mysql.rs docs/src/content/docs/sql-editor.md
git commit -m "Check MariaDB's plans read as trees against the server"
```

## Hand test (the PR's list)

On the Bookshop demo, on MariaDB (`compose.yaml`'s `mariadb`, port 53307), in both looks:
1. Type `ANALYZE FORMAT=JSON SELECT p.name, count(*) AS covers FROM book_covers c JOIN publishers p ON p.id = c.publisher_id GROUP BY p.name ORDER BY covers DESC` and run it. Results shows the tree: Sort, Temporary table, Nested loop, then the two tables in MySQL's words; Execution, Planning, Rows returned and Pages above; `–` on the untimed steps.
2. Select a table and press Return (Omarchy `enter`): Condition or Index condition, Rows read with the share kept, Pages.
3. Raw (⌃⌘2 / Alt+2 / `r`) shows the JSON as MariaDB wrote it; Copy plan copies it.
4. With the tab Read-only, run `ANALYZE FORMAT=JSON UPDATE book_covers SET kind = kind WHERE id < 0`: Messages shows MariaDB's refusal (25006), nothing changes.
5. A typed `EXPLAIN FORMAT=JSON …` stays a grid (step 2), and no Explain button shows on MariaDB.
6. On MySQL (53306), `EXPLAIN ANALYZE …` still reads as #481 draws it.
