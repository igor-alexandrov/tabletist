# DuckDB plans (#477), PR 1: DuckDB's JSON as the plan tree Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use rubypowers:subagent-driven-development (recommended) or rubypowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** On a Files connection, a typed `EXPLAIN (FORMAT JSON)` or `EXPLAIN (ANALYZE, FORMAT JSON)` shows DuckDB's plan in Results as the tree PostgreSQL's plans use, in both looks; DuckDB's plain `EXPLAIN` (boxes) stays a grid.

**Architecture:**
- **tabletist-db.** A new reader, `plan/duck.rs`, turns DuckDB's JSON into `Plan`'s one tree. Before a run: `{name, children, extra_info}`, an estimate of rows and no cost (costs 0, width 0). Analyzed: the profile, its `RESULT_COLLECTOR > EXECUTE > EXPLAIN_ANALYZE` wrappers left out. Each operator's own time is added up with its children's, so `measure` takes them off again unchanged. `Plan` gets `source: Source` (`Postgres`, `DuckDb`; the MySQL session #475 adds `MySql` to the same enum) and `bytes_read`. `read_result` reads `Dialect::DuckDb`: two columns `explain_key` / `explain_value`, one row.
- **The plan view.** `Source::DuckDb` changes words, not layout. The summary reads Total time · Rows returned · Data read; before a run, Estimated rows alone. With nothing weighed (a DuckDB estimate), the line has Operation and Rows (est.) only: no bar, no value column, no marks, nothing folded. The footer notes and Raw's note are DuckDB's own.

**Tech Stack:** Rust, serde_json, the `duckdb` crate (bundled 2.0), egui headless tests (`src/testing.rs`), gettext catalogs (`assets/i18n/`).

**Spec:** `docs/superpowers/specs/2026-12-07-explain-plan-tree-design.md`; issue #477.

**Design:** the canvas (https://claude.ai/artifact/4FtP3GnsXevWfpBsotjVb6), page "SQL editor", group g477 "DuckDB plan, Files connections (#477)": `MacPlanDuckDb`, `MacPlanDuckDbEstimate`, `MacPlanDuckDbRaw` and the three Omarchy ones. Note n477's seven proposals were all approved by Igor on 2026-12-19. Never commit design material or screenshots, and keep them out of tests.

**Runs as PRs:** two.
1. **PR 1 (this plan, Tasks 1–7):** the reader and the view, for a typed `EXPLAIN (FORMAT JSON)`. Nothing new in the toolbar.
2. **PR 2 (a plan of its own, after PR 1 merges):** the Explain button on Files (`Workspace::explains()`, `plan::explain::prefix` for `Dialect::DuckDb`: `EXPLAIN (ANALYZE, FORMAT JSON) ` and `EXPLAIN (FORMAT JSON) `), the Files card after Explain analyze of a write (`blocked()` lets `Why::Files` through for an Explain run; no ask, #474 never applies to Files), the guide, and the hand-test list.

Rebase on `main`, never merge it in: the MySQL (#475), MariaDB (#476) and SQLite (#478) sessions also change `plan.rs`, `plan_view.rs` and `Columns::of`.

**Departures from the boards, to put to Igor in the PR:**
- The words after a join are DuckDB's condition as written: `CAST(book_id AS HUGEINT) = CAST(id AS HUGEINT)`, not the board's tidied `book_id = id`.
- Rows scanned is the number alone (the board's "· kept 80%" is left out): DuckDB pushes the filter into the scan, so the rows scanned are those kept and the share would always read 100%.
- The File line keeps the full path, not `~/…`: the db crate does not know the home folder.
- Numbers in details lines are written as DuckDB wrote them (802418), as PostgreSQL's are.

---

## File structure

- Create `crates/tabletist-db/fixtures/plans/duckdb_estimate.json` and `duckdb_analyze.json`: DuckDB 2.0's own answers over Bookshop-named files (publishers.csv, books.csv, order_items.parquet), the folder written as `/Users/reader/Data/bookshop-exports`. `.gitattributes` already keeps `fixtures/plans/*` LF.
- Create `crates/tabletist-db/src/plan/duck.rs`: the reader and its unit tests.
- Modify `crates/tabletist-db/src/plan.rs`: `Source`, `Plan::source`, `Plan::bytes_read`, `read_duckdb`, tests.
- Modify `crates/tabletist-db/tests/files.rs`: a real DuckDB session's plans read.
- Modify `src/ui/plan_view.rs`, `src/ui/plan_view_tests.rs`: the words and the rows-only columns.
- Modify `assets/i18n/tabletist.pot`, `ru.po`, `pt-BR.po` (through `assets/i18n/update.sh`).
- Modify `docs/src/content/docs/sql-editor.md`: the Plans section.

Build with `CARGO_TARGET_DIR=target ~/.cargo/bin/cargo …` (never the mise shim, never /tmp). DuckDB's C++ takes about 15 minutes the first time.

### Task 1: The fixtures

- [ ] **Step 1: Capture DuckDB's answers.** In a scratch test (not committed) over an in-memory `duckdb::Connection`, write the three files and their views, then, inside `BEGIN TRANSACTION READ ONLY`, run both EXPLAINs of

```sql
SELECT p.name AS publisher, sum(oi.quantity) AS sold
FROM order_items oi JOIN books b ON b.id = oi.book_id
JOIN publishers p ON p.id = b.publisher_id
WHERE oi.price > 20 GROUP BY p.name ORDER BY sold DESC
```

with the files made as

```sql
COPY (SELECT range + 1 AS id, 'Publisher ' || (range + 1) AS name FROM range(38)) TO '<dir>/publishers.csv';
COPY (SELECT range + 1 AS id, 'Book ' || (range + 1) AS title, (range % 38) + 1 AS publisher_id FROM range(20000)) TO '<dir>/books.csv';
COPY (SELECT range + 1 AS id, (hash(range) % 20000) + 1 AS book_id, (range % 5) + 1 AS quantity,
      ((hash(range * 7) % 6000) / 100.0)::DECIMAL(8,2) AS price FROM range(1204880))
  TO '<dir>/order_items.parquet' (FORMAT parquet, ROW_GROUP_SIZE 102400);
```

Save each `explain_value` with `<dir>` replaced by `/Users/reader/Data/bookshop-exports` as `duckdb_estimate.json` (key `physical_plan`) and `duckdb_analyze.json` (key `analyzed_plan`).

- [ ] **Step 2: Commit.** `git add crates/tabletist-db/fixtures/plans/duckdb_*.json && git commit -m "Keep DuckDB's two JSON plans of a Bookshop query as fixtures"`

### Task 2: The reader, `plan/duck.rs`

**Files:** create `crates/tabletist-db/src/plan/duck.rs`; `plan.rs` gets `mod duck;` and `Source` (Task 3, Step 1 first if building task by task).

- [ ] **Step 1: Write the file with its tests** (the tests at its foot fail to build until Step 2 of Task 3 adds `Source` and `bytes_read`):

```rust
//! DuckDB's plans: `EXPLAIN (FORMAT JSON)` answers a list of operators,
//! each `{name, children, extra_info}`; `EXPLAIN (ANALYZE, FORMAT JSON)`
//! the profile of the run, its operators under `operator`, each with its
//! own time in seconds (`timing`) and the rows it gave
//! (`intermediate_rows`). Both are read into [`Plan`]'s one tree.

use serde_json::{Map, Value};

use super::{Actual, Estimate, Node, Plan, Property, Source};

/// The operators DuckDB wraps an analyzed statement in: not the
/// statement's own.
const WRAPPERS: &[&str] = &["RESULT_COLLECTOR", "EXECUTE", "EXPLAIN_ANALYZE"];

/// The `extra_info` keys a node's details show first, in this order; the
/// rest follow in the order of their names.
const FIRST: &[&str] = &[
    "Join Type",
    "Conditions",
    "Expression",
    "Filters",
    "Dynamic Filters",
    "Order By",
    "Groups",
    "Aggregates",
    "Projections",
    "Function",
    "Table",
];

/// The keys read into the node's other fields, and those its details
/// leave out: the files are its File line.
const READ: &[&str] = &["Estimated Cardinality", "Filename(s)", "Total Files Read"];

/// Reads `text`, DuckDB's JSON of `key` (`physical_plan` or
/// `analyzed_plan`). `None` when it is not a plan.
pub(super) fn read(key: &str, text: &str) -> Option<Plan> {
    let value: Value = serde_json::from_str(text).ok()?;
    let mut plan = Plan {
        source: Source::DuckDb,
        ..Plan::default()
    };
    match key {
        "physical_plan" => {
            // A plan of one statement: one root.
            let [root] = value.as_array()?.as_slice() else {
                return None;
            };
            add(&mut plan, root.as_object()?, None, 0, false);
        }
        "analyzed_plan" => {
            let profile = value.as_object()?;
            let mut root = profile.get("operator")?.as_array()?.first()?.as_object()?;
            while WRAPPERS.contains(&kind(root)) {
                let [child] = children(root)[..] else {
                    return None;
                };
                root = child;
            }
            add(&mut plan, root, None, 0, true);
            let query = profile.get("query").and_then(Value::as_object);
            plan.execution_ms = query
                .and_then(|query| query.get("total_time")?.as_f64())
                .map(|seconds| seconds * 1000.0);
            plan.bytes_read = profile
                .get("io")
                .and_then(|io| io.get("total_bytes_read")?.as_u64());
            cumulate(&mut plan);
        }
        _ => return None,
    }
    Some(plan)
}

/// The operator's kind: `name` before it runs, `type` after.
fn kind(object: &Map<String, Value>) -> &str {
    object
        .get("type")
        .or_else(|| object.get("name"))
        .and_then(Value::as_str)
        .unwrap_or("UNKNOWN")
}

fn children(object: &Map<String, Value>) -> Vec<&Map<String, Value>> {
    object
        .get("children")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_object)
        .collect()
}

/// Adds `object` and its children, in pre-order.
fn add(
    plan: &mut Plan,
    object: &Map<String, Value>,
    parent: Option<usize>,
    depth: usize,
    analyzed: bool,
) {
    let index = plan.nodes.len();
    plan.nodes.push(node(object, parent, depth, analyzed));
    if let Some(parent) = parent {
        plan.nodes[parent].children.push(index);
    }
    for child in children(object) {
        add(plan, child, Some(index), depth + 1, analyzed);
    }
}

fn node(object: &Map<String, Value>, parent: Option<usize>, depth: usize, analyzed: bool) -> Node {
    let empty = Map::new();
    let info = object
        .get("extra_info")
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    // DuckDB gives no costs: an estimate is its rows alone.
    let estimate = info
        .get("Estimated Cardinality")
        .and_then(number)
        .map(|rows| Estimate {
            startup_cost: 0.0,
            total_cost: 0.0,
            rows,
            width: 0,
        });
    // Its own time for now: `cumulate` adds its children's.
    let actual = analyzed.then(|| Actual {
        startup_ms: None,
        total_ms: object
            .get("timing")
            .and_then(Value::as_f64)
            .map(|seconds| seconds * 1000.0),
        rows: object
            .get("intermediate_rows")
            .and_then(Value::as_f64)
            .unwrap_or(0.0),
        loops: 1.0,
    });
    let files = info.get("Filename(s)").map(shown);
    let mut properties: Vec<Property> = FIRST
        .iter()
        .filter_map(|&name| Some(line(name, info.get(name)?)))
        .collect();
    properties.extend(
        info.iter()
            .filter(|(name, _)| !FIRST.contains(&name.as_str()) && !READ.contains(&name.as_str()))
            .map(|(name, value)| line(name, value)),
    );
    let count = |key: &str| object.get(key).and_then(Value::as_u64);
    if let Some(scanned) = count("rows_scanned").filter(|_| analyzed) {
        properties.push(Property {
            name: "Rows Scanned".to_owned(),
            value: scanned.to_string(),
        });
    }
    if let (Some(scanned), Some(all)) = (
        count("row_groups_scanned"),
        count("total_row_groups_to_scan"),
    ) && all > 0
    {
        properties.push(Property {
            name: "Row Groups".to_owned(),
            value: format!("{scanned} of {all}"),
        });
    }
    if let Some(files) = &files {
        let many = info
            .get("Total Files Read")
            .and_then(number)
            .is_some_and(|count| count > 1.0);
        properties.push(Property {
            name: if many { "Files" } else { "File" }.to_owned(),
            value: files.clone(),
        });
    }
    Node {
        operation: spelled(kind(object)),
        target: target(info, files.as_deref()),
        estimate,
        actual,
        properties,
        parent,
        depth,
        ..Node::default()
    }
}

/// Adds each node's children's times to its own, from the leaves up: the
/// plan's times are a node's with its children, as PostgreSQL's are, and
/// `measure` takes them off again.
fn cumulate(plan: &mut Plan) {
    // Pre-order: each child comes after its parent.
    for at in (0..plan.nodes.len()).rev() {
        let below: f64 = plan.nodes[at]
            .children
            .iter()
            .filter_map(|&child| plan.nodes[child].actual?.total_ms)
            .sum();
        if let Some(actual) = plan.nodes[at].actual.as_mut()
            && let Some(total) = actual.total_ms.as_mut()
        {
            *total += below;
        }
    }
}

/// An operator's name as DuckDB's text plan writes it: `HASH_GROUP_BY`
/// as "Hash Group By".
fn spelled(kind: &str) -> String {
    kind.split('_')
        .filter(|word| !word.is_empty())
        .map(|word| {
            let lower = word.to_lowercase();
            let mut chars = lower.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().chain(chars).collect(),
                None => String::new(),
            }
        })
        .collect::<Vec<String>>()
        .join(" ")
}

/// The words after the operation: the file it reads (its name, without
/// the folder), or its table; else its condition, its filters, its order
/// or its groups; a scan of a file not yet named, its columns and filters.
fn target(info: &Map<String, Value>, files: Option<&str>) -> String {
    if let Some(files) = files {
        // Several files are written with commas between.
        return files
            .split(", ")
            .map(|file| file.rsplit(['/', '\\']).next().unwrap_or(file))
            .collect::<Vec<_>>()
            .join(", ");
    }
    let said = |key: &str| info.get(key).map(shown);
    if let Some(table) = said("Table") {
        return table;
    }
    if let Some(groups) = said("Groups") {
        return match said("Aggregates") {
            Some(aggregates) => format!("{groups} · {aggregates}"),
            None => groups,
        };
    }
    if info.contains_key("Function") {
        // A file before it runs: what it reads of it.
        return [said("Projections"), said("Filters")]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
    }
    [
        "Conditions",
        "Expression",
        "Filters",
        "Order By",
        "Aggregates",
        "Projections",
    ]
    .iter()
    .find_map(|&key| said(key))
    .unwrap_or_default()
}

fn line(name: &str, value: &Value) -> Property {
    Property {
        name: name.to_owned(),
        value: shown(value),
    }
}

/// A value as a line shows it: a list as its items with commas, a list
/// of lists (DuckDB's joins write one condition each) the same.
fn shown(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Array(items) => items.iter().map(shown).collect::<Vec<_>>().join(", "),
        other => other.to_string(),
    }
}

/// A number DuckDB may write as a string: "Estimated Cardinality": "59".
fn number(value: &Value) -> Option<f64> {
    match value {
        Value::String(text) => text.trim().parse().ok(),
        other => other.as_f64(),
    }
    .filter(|number: &f64| number.is_finite())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const ESTIMATE: &str = include_str!("../../fixtures/plans/duckdb_estimate.json");
    const ANALYZE: &str = include_str!("../../fixtures/plans/duckdb_analyze.json");

    fn lines(plan: &Plan) -> Vec<(usize, &str, &str)> {
        plan.nodes
            .iter()
            .map(|node| (node.depth, node.operation.as_str(), node.target.as_str()))
            .collect()
    }

    #[test]
    fn an_estimate_reads_duckdb_s_names_and_what_each_works_on() {
        let plan = read("physical_plan", ESTIMATE).unwrap();
        assert_eq!(plan.source, Source::DuckDb);
        assert_eq!(
            lines(&plan),
            vec![
                (0, "Order By", "sold DESC"),
                (1, "Hash Group By", "#0 · sum(#1)"),
                (2, "Projection", "name, quantity"),
                (
                    3,
                    "Hash Join",
                    "CAST(book_id AS HUGEINT) = CAST(id AS HUGEINT)"
                ),
                (4, "Read Parquet", "book_id, quantity · (price > 20.00)"),
                (4, "Hash Join", "publisher_id = id"),
                (5, "Read Csv", "id, publisher_id"),
                (5, "Read Csv", "id, name"),
            ]
        );
        assert_eq!(plan.nodes[3].children, vec![4, 5]);
        assert_eq!(plan.nodes[4].parent, Some(3));
        let scan = &plan.nodes[4];
        assert_eq!(scan.estimate.unwrap().rows, 240976.0);
        assert_eq!(scan.actual, None);
        assert_eq!(scan.property("Filters"), Some("(price > 20.00)"));
        assert_eq!(scan.property("Function"), Some("READ_PARQUET"));
        assert_eq!(scan.property("Estimated Cardinality"), None);
    }

    #[test]
    fn an_analyzed_plan_leaves_out_duckdb_s_wrappers_and_names_its_files() {
        let plan = read("analyzed_plan", ANALYZE).unwrap();
        let (_, operation, _) = lines(&plan)[0];
        assert_eq!(operation, "Order By");
        assert!(plan.nodes.iter().all(|node| {
            !["Result Collector", "Execute", "Explain Analyze"].contains(&node.operation.as_str())
        }));
        let scan = plan
            .nodes
            .iter()
            .find(|node| node.target == "order_items.parquet")
            .unwrap();
        assert_eq!(scan.operation, "Table Scan");
        assert_eq!(
            scan.property("File"),
            Some("/Users/reader/Data/bookshop-exports/order_items.parquet")
        );
        assert_eq!(scan.property("Row Groups"), Some("12 of 12"));
        assert_eq!(scan.property("Rows Scanned"), Some("802418"));
        assert_eq!(scan.actual.unwrap().rows, 802418.0);
        assert_eq!(scan.estimate.unwrap().rows, 240976.0);
        assert_eq!(plan.bytes_read, Some(5973487));
        assert!((plan.execution_ms.unwrap() - 59.704078).abs() < 1e-6);
    }

    #[test]
    fn each_node_s_time_is_its_own_with_its_children_s_added() {
        let plan = read("analyzed_plan", ANALYZE).unwrap();
        for node in &plan.nodes {
            let below: f64 = node
                .children
                .iter()
                .map(|&child| plan.nodes[child].actual.unwrap().total_ms.unwrap())
                .sum();
            assert!(node.actual.unwrap().total_ms.unwrap() >= below - 1e-9);
        }
    }

    #[test]
    fn names_are_spelled_as_duckdb_s_text_writes_them() {
        assert_eq!(spelled("HASH_GROUP_BY"), "Hash Group By");
        assert_eq!(spelled("READ_CSV"), "Read Csv");
        assert_eq!(spelled("FILTER"), "Filter");
    }

    #[test]
    fn what_is_not_a_plan_reads_as_none() {
        assert_eq!(read("physical_plan", "not json"), None);
        assert_eq!(read("physical_plan", "[]"), None);
        assert_eq!(read("analyzed_plan", "{}"), None);
        assert_eq!(read("logical_plan", ESTIMATE), None);
    }
}
```

- [ ] **Step 2: Run** `CARGO_TARGET_DIR=target ~/.cargo/bin/cargo test -p tabletist-db --lib plan::duck` once Task 3 is in. Expected: 5 passed.

### Task 3: `Source`, `bytes_read` and `read_result` for DuckDB

**Files:** modify `crates/tabletist-db/src/plan.rs`.

- [ ] **Step 1: Apply this change** (the model, `read_duckdb`, and three tests; the PostgreSQL-only test is renamed, as DuckDB now reads its own columns):

```diff
diff --git i/crates/tabletist-db/src/plan.rs w/crates/tabletist-db/src/plan.rs
index fa3fb525..2032dc86 100644
--- i/crates/tabletist-db/src/plan.rs
+++ w/crates/tabletist-db/src/plan.rs
@@ -1,9 +1,10 @@
-//! A query plan as PostgreSQL writes it, read from `EXPLAIN`'s text or
-//! JSON into one tree, with the numbers the plan view shows: each node's
+//! A query plan as PostgreSQL or DuckDB writes it, read from `EXPLAIN`'s
+//! text or JSON into one tree, with the numbers the plan view shows: each node's
 //! own time or cost, the node that takes most of it, and estimates that
 //! are far off.
 
+mod duck;
 mod explain;
 mod json;
 mod text;
 
@@ -16,16 +17,30 @@ pub const FAR_OFF: f64 = 10.0;
 
 /// A branch under this share of the plan's weight starts folded.
 const FOLD_BELOW: f64 = 0.02;
 
+/// Which engine wrote a plan: what its numbers and lines can hold.
+#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
+pub enum Source {
+    #[default]
+    Postgres,
+    /// No costs, widths, planning time or buffers: an estimate is its rows
+    /// alone (its costs 0). Analyzed, the time the run took and the bytes
+    /// it read.
+    DuckDb,
+}
+
 /// One plan.
 #[derive(Debug, Clone, Default, PartialEq)]
 pub struct Plan {
+    pub source: Source,
     /// Every node in pre-order: the root first, each node before its
     /// children, each child after its elder siblings' whole branches.
     pub nodes: Vec<Node>,
     pub planning_ms: Option<f64>,
     pub execution_ms: Option<f64>,
+    /// What the run read from its files (DuckDB's).
+    pub bytes_read: Option<u64>,
     /// The plan's lines other than its two times (triggers, JIT, the
     /// planner's buffers), as written.
     pub notes: Vec<Property>,
     /// Whether nodes are weighed by time (`ANALYZE` with timing) or by
@@ -645,9 +660,10 @@ pub fn read_result(
     truncated: bool,
 ) -> ResultPlan {
     match dialect {
         Dialect::Postgres => {}
-        Dialect::MySql | Dialect::Sqlite | Dialect::BigQuery | Dialect::DuckDb => {
+        Dialect::DuckDb => return read_duckdb(columns, rows),
+        Dialect::MySql | Dialect::Sqlite | Dialect::BigQuery => {
             return ResultPlan::None;
         }
     }
     let [column] = columns else {
@@ -677,8 +693,31 @@ pub fn read_result(
         None => ResultPlan::None,
     }
 }
 
+/// DuckDB answers `EXPLAIN (FORMAT JSON)` in two columns, `explain_key`
+/// and `explain_value`: one row, its key `physical_plan` (or, analyzed,
+/// `analyzed_plan`) and its JSON. Its plain `EXPLAIN` draws boxes in the
+/// same columns: not read, the grid shows it.
+fn read_duckdb(columns: &[ColumnMeta], rows: &[Vec<Value>]) -> ResultPlan {
+    let ([key_column, value_column], [row]) = (columns, rows) else {
+        return ResultPlan::None;
+    };
+    if key_column.name != "explain_key" || value_column.name != "explain_value" {
+        return ResultPlan::None;
+    }
+    let (Some(Value::Text(key)), Some(Value::Text(text))) = (row.first(), row.get(1)) else {
+        return ResultPlan::None;
+    };
+    match duck::read(key, text).map(Plan::measure) {
+        Some(plan) => ResultPlan::Plan {
+            plan,
+            text: text.to_string(),
+        },
+        None => ResultPlan::None,
+    }
+}
+
 #[cfg(test)]
 #[allow(clippy::unwrap_used)]
 mod tests {
     use super::*;
@@ -1800,9 +1839,9 @@ Execution Time: 1.0 ms
         assert_eq!(plan.nodes.len(), 6);
     }
 
     #[test]
-    fn only_postgresql_rows_are_read_as_a_plan() {
+    fn only_postgresql_rows_are_read_as_a_postgresql_plan() {
         // `SELECT 'Seq Scan on t' AS "QUERY PLAN"` names its column so too.
         let (columns, rows) = plan_rows(ANALYZE);
         for dialect in [
             Dialect::MySql,
@@ -1817,8 +1856,83 @@ Execution Time: 1.0 ms
             );
         }
     }
 
+    const DUCKDB_ESTIMATE: &str = include_str!("../fixtures/plans/duckdb_estimate.json");
+    const DUCKDB_ANALYZE: &str = include_str!("../fixtures/plans/duckdb_analyze.json");
+
+    fn duckdb_rows(key: &str, text: &str) -> (Vec<ColumnMeta>, Vec<Vec<Value>>) {
+        let column = |name: &str| ColumnMeta {
+            name: name.to_owned(),
+            type_name: "VARCHAR".to_owned(),
+            kind: ValueKind::Text,
+        };
+        (
+            vec![column("explain_key"), column("explain_value")],
+            vec![vec![Value::Text(key.into()), Value::Text(text.into())]],
+        )
+    }
+
+    #[test]
+    fn duckdb_s_json_is_a_plan_its_text_as_it_came() {
+        let (columns, rows) = duckdb_rows("physical_plan", DUCKDB_ESTIMATE);
+        let ResultPlan::Plan { plan, text } = read_result(Dialect::DuckDb, &columns, &rows, false)
+        else {
+            panic!("no plan");
+        };
+        assert_eq!(plan.source, Source::DuckDb);
+        assert_eq!(text, DUCKDB_ESTIMATE);
+        assert!(!plan.analyzed());
+        // No costs: nothing weighed, nothing marked, nothing folded.
+        assert!(!plan.timed);
+        assert_eq!(plan.total, 0.0);
+        assert_eq!(plan.hottest, None);
+        assert!((0..plan.nodes.len()).all(|node| !plan.starts_folded(node)));
+    }
+
+    #[test]
+    fn duckdb_s_analyzed_json_weighs_each_operator_by_its_own_time() {
+        let (columns, rows) = duckdb_rows("analyzed_plan", DUCKDB_ANALYZE);
+        let ResultPlan::Plan { plan, .. } = read_result(Dialect::DuckDb, &columns, &rows, false)
+        else {
+            panic!("no plan");
+        };
+        assert!(plan.analyzed() && plan.timed);
+        // Each operator's self time is DuckDB's own timing, in ms.
+        let join = plan
+            .nodes
+            .iter()
+            .position(|node| node.operation == "Hash Join")
+            .unwrap();
+        assert!(close(plan.nodes[join].self_ms.unwrap(), 147.236454));
+        let scan = plan
+            .nodes
+            .iter()
+            .position(|node| node.target == "order_items.parquet")
+            .unwrap();
+        assert!(close(plan.nodes[scan].self_ms.unwrap(), 143.605223));
+        assert_eq!(plan.hottest, Some(join));
+        // 802,418 rows found for 299,665 guessed: not 10 times off.
+        assert!(!plan.far_off(join));
+    }
+
+    #[test]
+    fn duckdb_s_boxes_and_other_rows_are_no_plan() {
+        let boxes = "┌───────────────────────────┐\n│         ORDER_BY          │";
+        for (key, text) in [("physical_plan", boxes), ("physical_plan", "[]")] {
+            let (columns, rows) = duckdb_rows(key, text);
+            assert_eq!(
+                read_result(Dialect::DuckDb, &columns, &rows, false),
+                ResultPlan::None
+            );
+        }
+        let (columns, rows) = plan_rows(ANALYZE);
+        assert_eq!(
+            read_result(Dialect::DuckDb, &columns, &rows, false),
+            ResultPlan::None
+        );
+    }
+
     #[test]
     fn a_cte_is_found_in_the_query_level_that_defines_it() {
         // Each operand of the UNION ALL defines its own x: each scan reads
         // its own, and each CTE's time is taken off its own reader.
```

- [ ] **Step 2: Run** `CARGO_TARGET_DIR=target ~/.cargo/bin/cargo test -p tabletist-db --lib plan::`. Expected: 68 passed. The analyzed fixture's hottest node is the upper Hash Join (147 ms of DuckDB's own time); its estimate (299,665 for 802,418) is under 10× off.

- [ ] **Step 3: Commit.** `git add crates/tabletist-db/src/plan.rs crates/tabletist-db/src/plan/duck.rs && git commit -m "Read DuckDB's JSON plans into the plan tree"`

### Task 4: A real DuckDB session's plans

**Files:** modify `crates/tabletist-db/tests/files.rs` (the Bookshop exports; `orders.csv` and `returns.csv`).

- [ ] **Step 1: Add the test:**

```diff
diff --git i/crates/tabletist-db/tests/files.rs w/crates/tabletist-db/tests/files.rs
index 1dc896d8..5f98f812 100644
--- i/crates/tabletist-db/tests/files.rs
+++ w/crates/tabletist-db/tests/files.rs
@@ -673,3 +673,53 @@ async fn a_duckdb_file_named_as_a_catalog_schema_leaves_the_others_readable() {
         assert!(schemas.iter().any(|s| s == schema), "{schemas:?}");
     }
 }
+
+/// The columns and rows of a script of one statement, which must be rows.
+async fn result(
+    connection: &Connection,
+    text: &str,
+) -> (Vec<tabletist_db::ColumnMeta>, Vec<Vec<Value>>) {
+    match script(connection, text).await.unwrap().remove(0) {
+        StatementOutcome::Rows { columns, rows, .. } => (columns, rows),
+        other => panic!("{text}: {other:?}"),
+    }
+}
+
+#[tokio::test]
+async fn duckdb_s_json_plans_read_as_a_tree_and_its_boxes_do_not() {
+    use tabletist_db::plan::{ResultPlan, Source as PlanSource, read_result};
+    let (connection, _dir) = exports().await;
+    let query = "SELECT count(*) FROM orders o JOIN returns r ON r.order_id = o.id";
+    for (explain, analyzed) in [
+        ("EXPLAIN (FORMAT JSON)", false),
+        ("EXPLAIN (ANALYZE, FORMAT JSON)", true),
+    ] {
+        let text = format!("{explain} {query}");
+        let (columns, rows) = result(&connection, &text).await;
+        let ResultPlan::Plan { plan, .. } = read_result(Dialect::DuckDb, &columns, &rows, false)
+        else {
+            panic!("{text}: no plan in {columns:?}");
+        };
+        assert_eq!(plan.source, PlanSource::DuckDb);
+        assert_eq!(plan.analyzed(), analyzed, "{text}");
+        assert_eq!(plan.timed, analyzed, "{text}");
+        assert!(
+            plan.nodes
+                .iter()
+                .any(|node| node.operation.contains("Join")),
+            "{text}: {:?}",
+            plan.nodes
+        );
+        if analyzed {
+            assert!(plan.nodes.iter().any(|node| node.target == "orders.csv"));
+            assert!(plan.execution_ms.is_some());
+        }
+    }
+    // Its plain EXPLAIN draws boxes: the grid shows them.
+    let text = format!("EXPLAIN {query}");
+    let (columns, rows) = result(&connection, &text).await;
+    assert_eq!(
+        read_result(Dialect::DuckDb, &columns, &rows, false),
+        ResultPlan::None
+    );
+}
```

- [ ] **Step 2: Run** `CARGO_TARGET_DIR=target ~/.cargo/bin/cargo test -p tabletist-db --test files duckdb_s_json`. Expected: PASS: both EXPLAINs run in the Files session's read-only transaction, and the guard lets `EXPLAIN (ANALYZE, FORMAT JSON)` of a SELECT through.

- [ ] **Step 3: Commit.** `git add crates/tabletist-db/tests/files.rs && git commit -m "Test DuckDB's plans read from a Files session"`

### Task 5: The plan view's DuckDB words and rows-only columns

**Files:** modify `src/ui/plan_view.rs`, `src/ui/plan_view_tests.rs`.

- [ ] **Step 1: Write the failing tests** (`explained` gains `explained_on(driver)`; three tests at the end):

```diff
diff --git i/src/ui/plan_view_tests.rs w/src/ui/plan_view_tests.rs
index 7cecd6f5..f868537a 100644
--- i/src/ui/plan_view_tests.rs
+++ w/src/ui/plan_view_tests.rs
@@ -13,8 +13,37 @@ use crate::theme::Look;
 use crate::ui::tests::type_keys;
 
 const ANALYZE: &str = include_str!("../../crates/tabletist-db/fixtures/plans/analyze.txt");
 const ESTIMATE: &str = include_str!("../../crates/tabletist-db/fixtures/plans/estimate.txt");
+const DUCKDB_ANALYZE: &str =
+    include_str!("../../crates/tabletist-db/fixtures/plans/duckdb_analyze.json");
+const DUCKDB_ESTIMATE: &str =
+    include_str!("../../crates/tabletist-db/fixtures/plans/duckdb_estimate.json");
+
+/// DuckDB's answer to `EXPLAIN (FORMAT JSON)`: its key and its JSON.
+fn duckdb_rows(key: &str, text: &str) -> StatementOutcome {
+    let column = |name: &str| ColumnMeta {
+        name: name.to_owned(),
+        type_name: "VARCHAR".to_owned(),
+        kind: ValueKind::Text,
+    };
+    StatementOutcome::Rows {
+        columns: vec![column("explain_key"), column("explain_value")],
+        rows: vec![vec![Value::Text(key.into()), Value::Text(text.into())]],
+        truncated: false,
+        origins: Vec::new(),
+    }
+}
+
+/// A SQL editor on a Files connection in `look` that ran a typed EXPLAIN
+/// and got DuckDB's `plan`, with Results holding the keys.
+fn ran_duckdb(look: Look, plan: StatementOutcome) -> (Harness, ConnTabId) {
+    let (mut harness, tab) = explained_on(Harness::new(), Driver::Files, look, plan);
+    harness.leave_editor();
+    harness.app.apply(Action::GridKeys(tab));
+    harness.settle();
+    (harness, tab)
+}
 
 fn plan_rows(text: &str, truncated: bool) -> StatementOutcome {
     StatementOutcome::Rows {
         columns: vec![ColumnMeta {
@@ -48,13 +77,22 @@ fn ran_in(harness: Harness, look: Look, plan: StatementOutcome) -> (Harness, Con
 }
 
 /// A SQL editor on PostgreSQL in `look`, in the window of `harness`, that
 /// ran a typed EXPLAIN and got `plan`: the script keeps the keyboard.
-fn explained(mut harness: Harness, look: Look, plan: StatementOutcome) -> (Harness, ConnTabId) {
+fn explained(harness: Harness, look: Look, plan: StatementOutcome) -> (Harness, ConnTabId) {
+    explained_on(harness, Driver::Postgres, look, plan)
+}
+
+/// [`explained`] on a connection of `driver`: its engine's plans are read.
+fn explained_on(
+    mut harness: Harness,
+    driver: Driver,
+    look: Look,
+    plan: StatementOutcome,
+) -> (Harness, ConnTabId) {
     harness.set_look(look);
     let tab = harness.connect_fake();
-    // Only PostgreSQL's plans are read.
-    harness.app.workspace_mut(tab).unwrap().driver = Driver::Postgres;
+    harness.app.workspace_mut(tab).unwrap().driver = driver;
     harness.press(Key::T, Modifiers::COMMAND);
     harness.frame(vec![egui::Event::Paste("EXPLAIN ANALYZE SELECT 1".into())]);
     harness.settle();
     harness.press(Key::Enter, Modifiers::COMMAND);
@@ -909,9 +947,14 @@ fn the_footer_note_is_whole_sentences_or_ends_with_an_ellipsis() {
             for width in [1600.0, 1280.0, 900.0, 760.0, 640.0] {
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
                 // the keys left it room.
@@ -1170,4 +1213,129 @@ fn only_the_lines_in_view_are_built() {
     let (_, _, line, _) = crate::ui::plan_view::heights(&look);
     // A scan has no lines of its own: its details are their padding.
     assert!(next.top() - scan.top() > line + 6.0, "{scan:?} {next:?}");
 }
+
+#[test]
+fn duckdb_s_analyzed_plan_says_its_total_time_and_what_it_read() {
+    for look in Look::ALL {
+        let (mut harness, _tab) = ran_duckdb(look, duckdb_rows("analyzed_plan", DUCKDB_ANALYZE));
+        let said = |text: &str| {
+            if look.terminal {
+                text.to_lowercase()
+            } else {
+                text.to_owned()
+            }
+        };
+        let read = if look.terminal { "read" } else { "Data read" };
+        for text in [
+            said("Total time"),
+            "60 ms".to_owned(),
+            read.to_owned(),
+            "6.0 MB".to_owned(),
+            "Hash Join".to_owned(),
+            "order_items.parquet".to_owned(),
+            "147 ms".to_owned(),
+            "41% of time".to_owned(),
+            said("Time (self)"),
+        ] {
+            let text = if look.terminal && text == "time (self)" {
+                "self time".to_owned()
+            } else {
+                text
+            };
+            assert!(
+                shows(&mut harness, &text),
+                "{text} in {}: {:?}",
+                look.name,
+                labels(&harness.settle())
+            );
+        }
+        assert!(!shows(&mut harness, &said("Planning")), "{}", look.name);
+        assert!(!shows(&mut harness, &said("Buffers")), "{}", look.name);
+        assert!(!harness.has("Row 1"), "{}", look.name);
+    }
+}
+
+#[test]
+fn duckdb_s_estimate_has_its_rows_alone() {
+    for look in Look::ALL {
+        let (mut harness, _tab) = ran_duckdb(look, duckdb_rows("physical_plan", DUCKDB_ESTIMATE));
+        let said = |text: &str| {
+            if look.terminal {
+                text.to_lowercase()
+            } else {
+                text.to_owned()
+            }
+        };
+        for text in [
+            said("Estimated rows"),
+            said("Rows (est.)"),
+            "Read Parquet".to_owned(),
+            "book_id, quantity · (price > 20.00)".to_owned(),
+            "240,976".to_owned(),
+        ] {
+            assert!(
+                shows(&mut harness, &text),
+                "{text} in {}: {:?}",
+                look.name,
+                labels(&harness.settle())
+            );
+        }
+        for text in [
+            "Total cost",
+            "Cost (self)",
+            "Self cost",
+            "Width",
+            "Where the cost goes",
+            "Cost",
+        ] {
+            assert!(!shows(&mut harness, &said(text)), "{text} in {}", look.name);
+        }
+        // Nothing weighed: nothing marked, nothing folded.
+        assert!(
+            !harness
+                .painted
+                .iter()
+                .any(|(painted, _)| painted.contains("% of cost") || painted.contains("inside")),
+            "{}",
+            look.name
+        );
+    }
+}
+
+#[test]
+fn raw_shows_duckdb_s_json_as_it_came() {
+    for look in Look::ALL {
+        let (mut harness, tab) = ran_duckdb(look, duckdb_rows("physical_plan", DUCKDB_ESTIMATE));
+        let id = sql(&harness, tab).id;
+        harness.app.apply(Action::PlanKey {
+            tab,
+            id,
+            key: PlanKey::Raw,
+        });
+        harness.settle();
+        let drawn = harness
+            .painted
+            .iter()
+            .any(|(painted, _)| painted.contains("\"Estimated Cardinality\""));
+        assert!(drawn, "{}", look.name);
+        if !look.terminal {
+            assert!(shows(
+                &mut harness,
+                "The plan as DuckDB wrote it, in JSON. Select to copy part of it."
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
+            Some(DUCKDB_ESTIMATE),
+            "{}",
+            look.name
+        );
+    }
+}
```

- [ ] **Step 2: Run** `CARGO_TARGET_DIR=target ~/.cargo/bin/cargo test -p tabletist --lib plan_view`. Expected: the three DuckDB tests FAIL ("Total time" not drawn; "Width" drawn).

- [ ] **Step 3: Change the view:**

```diff
diff --git i/src/ui/plan_view.rs w/src/ui/plan_view.rs
index f9aa4830..caef86bc 100644
--- i/src/ui/plan_view.rs
+++ w/src/ui/plan_view.rs
@@ -1,12 +1,12 @@
-//! A plan in Results: PostgreSQL's `EXPLAIN` as a tree of its operations,
-//! each with its own time (or cost), the node that takes most of it and
-//! the estimates far off marked, branches folding; or its text as
-//! PostgreSQL wrote it.
+//! A plan in Results: PostgreSQL's or DuckDB's `EXPLAIN` as a tree of its
+//! operations, each with its own time (or cost), the node that takes most
+//! of it and the estimates far off marked, branches folding; or its text
+//! as the engine wrote it.
 
 use crate::plan_view::{PlanKey, PlanView};
 use egui::{Color32, CornerRadius, Rect, Sense, Ui, WidgetInfo, pos2, vec2};
-use tabletist_db::plan::{Node, Plan, Summary};
+use tabletist_db::plan::{Node, Plan, Source, Summary};
 
 use crate::i18n::{Locale, Msgid, fill, gettext, msgid, ngettext, numbers, pgettext, pmsgid};
 use crate::keymap::Command;
 use crate::model::{Action, ConnTabId, TabId};
@@ -99,14 +99,27 @@ struct Columns {
     /// narrow for it.
     bar: Option<(f32, f32)>,
     rows: f32,
     estimate: f32,
+    /// Whether the plan's nodes are weighed: without, the line has its
+    /// rows alone (DuckDB's estimates have no cost).
+    weighed: bool,
 }
 
 impl Columns {
     /// The columns of a line from `left` to `right`.
-    fn of(look: &Look, left: f32, right: f32) -> Self {
+    fn of(look: &Look, left: f32, right: f32, weighed: bool) -> Self {
         let (value_width, bar_width, rows_width, estimate_width) = widths(look);
+        if !weighed {
+            return Self {
+                names: right - rows_width - 8.0,
+                value: right,
+                bar: None,
+                rows: right,
+                estimate: right,
+                weighed,
+            };
+        }
         let estimate = right;
         let rows = estimate - estimate_width;
         let bar_right = rows - rows_width;
         let barred = bar_right - bar_width - 12.0;
@@ -121,12 +134,19 @@ impl Columns {
             value,
             bar,
             rows,
             estimate,
+            weighed,
         }
     }
 }
 
+/// Whether `plan`'s nodes have a weight to show: a time, or a cost. DuckDB
+/// costs nothing before it runs.
+fn weighed(plan: &Plan, analyzed: bool) -> bool {
+    analyzed || plan.source != Source::DuckDb
+}
+
 /// Draws the plan in `rect`: its tree, or its text as PostgreSQL wrote it.
 pub fn show(
     ui: &mut Ui,
     rect: Rect,
@@ -209,8 +229,18 @@ fn percent(locale: Locale, share: f64) -> String {
         &[("{n}", &text.replace('.', &point.to_string()))],
     )
 }
 
+/// Bytes as the export toasts write them: 41.6 MB, 312 KB, 640 bytes.
+fn size(locale: Locale, bytes: u64) -> String {
+    numbers::decimal_size(locale, bytes).unwrap_or_else(|| {
+        fill(
+            &ngettext(locale, "{n} byte", "{n} bytes", bytes),
+            &[("{n}", &numbers::number(locale, bytes))],
+        )
+    })
+}
+
 fn rows_text(locale: Locale, rows: f64) -> String {
     numbers::number(locale, rows.round().max(0.0) as u64)
 }
 
@@ -246,14 +276,21 @@ fn summary(ui: &mut Ui, rect: Rect, plan: &Plan, analyzed: bool, paint: Paint<'_
         value,
         after: None,
     };
     let mut stats: Vec<Stat> = Vec::new();
+    let duckdb = plan.source == Source::DuckDb;
     if analyzed {
         if let Some(execution) = plan
             .execution_ms
             .or_else(|| root.actual.and_then(|actual| actual.total_ms))
         {
-            stats.push(stat(msgid("Execution"), ms(locale, execution)));
+            // DuckDB's is the run's time, its planning in it.
+            let label = if duckdb {
+                msgid("Total time")
+            } else {
+                msgid("Execution")
+            };
+            stats.push(stat(label, ms(locale, execution)));
         }
         if let Some(planning) = plan.planning_ms {
             stats.push(stat(msgid("Planning"), ms(locale, planning)));
         }
@@ -265,8 +302,17 @@ fn summary(ui: &mut Ui, rect: Rect, plan: &Plan, analyzed: bool, paint: Paint<'_
                 msgid("Rows returned")
             };
             stats.push(stat(label, rows_text(locale, actual.rows * actual.loops)));
         }
+        if let Some(bytes) = plan.bytes_read {
+            // The terminal's board says it in one word.
+            let label = if look.terminal {
+                pmsgid("bytes", "Read")
+            } else {
+                msgid("Data read")
+            };
+            stats.push(stat(label, size(locale, bytes)));
+        }
         if let Some(buffers) = root.buffers {
             let all = buffers.shared_hit + buffers.shared_read;
             let disk = if all > 0 {
                 buffers.shared_read as f64 / all as f64
@@ -282,12 +328,14 @@ fn summary(ui: &mut Ui, rect: Rect, plan: &Plan, analyzed: bool, paint: Paint<'_
                 ..stat(msgid("Buffers"), numbers::number(locale, all))
             });
         }
     } else if let Some(estimate) = root.estimate {
-        stats.push(stat(
-            msgid("Total cost"),
-            decimal(locale, estimate.total_cost),
-        ));
+        if !duckdb {
+            stats.push(stat(
+                msgid("Total cost"),
+                decimal(locale, estimate.total_cost),
+            ));
+        }
         stats.push(stat(
             msgid("Estimated rows"),
             rows_text(locale, estimate.rows),
         ));
@@ -370,22 +418,41 @@ fn summary(ui: &mut Ui, rect: Rect, plan: &Plan, analyzed: bool, paint: Paint<'_
     };
     if !analyzed {
         // That nothing ran, and how to run it: cut to leave the bar its
         // least where the first sentence still fits whole.
-        let (first, second) = if look.terminal {
-            (
+        let (first, second) = match (look.terminal, duckdb) {
+            (true, false) => (
                 paint.said(gettext(locale, "Estimates only, nothing ran")),
                 paint.said(gettext(locale, "EXPLAIN ANALYZE measures")),
-            )
-        } else {
-            (
+            ),
+            (false, false) => (
                 gettext(locale, "Estimates only: nothing ran.").into_owned(),
                 gettext(
                     locale,
                     "EXPLAIN ANALYZE runs it and measures time and rows.",
                 )
                 .into_owned(),
-            )
+            ),
+            // DuckDB's also says why nothing is weighed.
+            (true, true) => (
+                paint.said(gettext(
+                    locale,
+                    "Estimates only, nothing ran · DuckDB gives no costs: nothing weighed or marked",
+                )),
+                paint.said(gettext(locale, "Explain analyze measures")),
+            ),
+            (false, true) => (
+                gettext(
+                    locale,
+                    "Estimates only: nothing ran. DuckDB gives no costs, so nothing is weighed or marked.",
+                )
+                .into_owned(),
+                gettext(
+                    locale,
+                    "Explain analyze runs it, measures each operation and rolls it back.",
+                )
+                .into_owned(),
+            ),
         };
         let room = strip.room();
         let room = if width(&first) <= room - strip.gap - bar_least {
             room - strip.gap - bar_least
@@ -417,11 +484,11 @@ fn summary(ui: &mut Ui, rect: Rect, plan: &Plan, analyzed: bool, paint: Paint<'_
             }
         }
     }
     // The bar and its label go together where the bar would be shorter
-    // than its least.
+    // than its least; with nothing weighed, there is none.
     let room = strip.room();
-    if room < bar_least {
+    if room < bar_least || !weighed(plan, analyzed) {
         return;
     }
     let x = strip.take(ui, room);
     let label = lay(&bar_label, palette.secondary);
@@ -513,9 +580,52 @@ impl Strip {
 }
 
 /// The tree's footer words: what its numbers are, and that the light
 /// branches start folded.
-pub(super) fn tree_note(look: &Look, locale: Locale, timed: bool) -> Note {
+pub(super) fn tree_note(look: &Look, locale: Locale, timed: bool, source: Source) -> Note {
+    // The terminal look writes its words in lower case.
+    let said = |text: std::borrow::Cow<'_, str>| {
+        if look.terminal {
+            text.to_lowercase()
+        } else {
+            text.into_owned()
+        }
+    };
+    let joint = if look.terminal { " · " } else { " " };
+    if source == Source::DuckDb {
+        // DuckDB's time is every thread's; before it runs, nothing is
+        // weighed, so nothing folds, and its plan names no file.
+        let first = match (look.terminal, timed) {
+            (true, true) => gettext(
+                locale,
+                "Time is per operation, children excluded, every thread's time added",
+            ),
+            (false, true) => gettext(
+                locale,
+                "Time is per operation, children excluded, every thread's time added.",
+            ),
+            (true, false) => gettext(
+                locale,
+                "DuckDB's plan before it runs names no file: a file is read by Read Csv or Read Parquet, with its columns",
+            ),
+            (false, false) => gettext(
+                locale,
+                "DuckDB's plan before it runs names no file: a file is read by Read Csv or Read Parquet, with its columns.",
+            ),
+        };
+        let second = timed.then(|| {
+            said(if look.terminal {
+                gettext(locale, "Fast branches start folded")
+            } else {
+                gettext(locale, "Fast branches start folded.")
+            })
+        });
+        return Note {
+            first: said(first),
+            second,
+            joint,
+        };
+    }
     // Two sentences on macOS, two parts of one line in the terminal: each
     // look's words are its own msgids, the full stops inside them.
     let (first, second) = match (look.terminal, timed) {
         (true, true) => (
@@ -546,20 +656,12 @@ pub(super) fn tree_note(look: &Look, locale: Locale, timed: bool) -> Note {
             ),
             gettext(locale, "Cheap branches start folded."),
         ),
     };
-    // The terminal look writes its words in lower case.
-    let said = |text: std::borrow::Cow<'_, str>| {
-        if look.terminal {
-            text.to_lowercase()
-        } else {
-            text.into_owned()
-        }
-    };
     Note {
         first: said(first),
         second: Some(said(second)),
-        joint: if look.terminal { " · " } else { " " },
+        joint,
     }
 }
 
 /// A node's colour on the bars: the hottest red, a far-off estimate
@@ -635,9 +737,14 @@ fn tree(
     if !look.terminal {
         ui.painter()
             .rect_filled(header, CornerRadius::ZERO, palette.panel);
     }
-    let columns = Columns::of(look, header.left(), header.right() - side);
+    let columns = Columns::of(
+        look,
+        header.left(),
+        header.right() - side,
+        weighed(plan, analyzed),
+    );
     let center = header.center().y;
     let value_name = match (look.terminal, plan.timed) {
         (true, true) => msgid("Self time"),
         (true, false) => msgid("Self cost"),
@@ -664,15 +771,17 @@ fn tree(
         &ui.painter().with_clip_rect(names.intersect(ui.clip_rect())),
         header.left() + side,
         center,
     );
-    widgets::paint_text_right(ui, columns.value, center, head(value_name));
     widgets::paint_text_right(ui, columns.rows, center, head(rows_name));
-    widgets::paint_text_right(ui, columns.estimate, center, head(estimate_name));
+    if columns.weighed {
+        widgets::paint_text_right(ui, columns.value, center, head(value_name));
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
             .to_owned()
@@ -1063,14 +1172,16 @@ fn draw_line(
         item.self_cost.map(|value| decimal(locale, value))
     };
     let value_role = if hot { paint.strong() } else { paint.body() };
     let value_color = if hot { palette.danger } else { palette.text };
-    widgets::paint_text_right(
-        ui,
-        columns.value,
-        center,
-        paint.text(value_role, value.as_deref().unwrap_or(""), value_color),
-    );
+    if columns.weighed {
+        widgets::paint_text_right(
+            ui,
+            columns.value,
+            center,
+            paint.text(value_role, value.as_deref().unwrap_or(""), value_color),
+        );
+    }
     if let Some((bar_right, bar_width)) = columns.bar {
         let bar = Rect::from_min_max(
             pos2(bar_right - bar_width, center - 4.0),
             pos2(bar_right, center + 4.0),
@@ -1096,18 +1207,20 @@ fn draw_line(
         palette.warning
     } else {
         palette.secondary
     };
-    widgets::paint_text_right(
-        ui,
-        columns.estimate,
-        center,
-        paint.text(
-            paint.mono(),
-            estimate.as_deref().unwrap_or(""),
-            estimate_color,
-        ),
-    );
+    if columns.weighed {
+        widgets::paint_text_right(
+            ui,
+            columns.estimate,
+            center,
+            paint.text(
+                paint.mono(),
+                estimate.as_deref().unwrap_or(""),
+                estimate_color,
+            ),
+        );
+    }
     twisty
 }
 
 /// A line's rows and what the planner guessed: its rows when it ran, or
@@ -1296,14 +1409,20 @@ fn raw(ui: &mut Ui, rect: Rect, shown: &Shown<'_>, paint: Paint<'_>) -> bool {
             text.clicked() || text.drag_started()
         })
         .inner;
     if let Some(footer) = footer {
-        let note = Note {
-            first: gettext(
+        let first = match shown.plan.source {
+            Source::Postgres => gettext(
                 locale,
                 "The plan as PostgreSQL wrote it. Select to copy part of it.",
-            )
-            .into_owned(),
+            ),
+            Source::DuckDb => gettext(
+                locale,
+                "The plan as DuckDB wrote it, in JSON. Select to copy part of it.",
+            ),
+        };
+        let note = Note {
+            first: first.into_owned(),
             second: None,
             joint: "",
         };
         let keys = |command| {
```

- [ ] **Step 4: Run** the same command. Expected: 44 passed.

- [ ] **Step 5: Commit.** `git add src/ui/plan_view.rs src/ui/plan_view_tests.rs && git commit -m "Show DuckDB's plan in its own words: total time, data read, and rows alone before it runs"`

### Task 6: Translations

- [ ] **Step 1:** `bash assets/i18n/update.sh` adds 12 msgids. Fill each in `ru.po` and `pt-BR.po` (the pt-BR test needs every entry), in the words the PostgreSQL entries beside them use: "Только оценки…", "Apenas estimativas…"; "Explain analyze" stays in English, as the button's name does.
- [ ] **Step 2:** `bash assets/i18n/update.sh && bash assets/i18n/update.sh --check`. Expected: "2927 translated messages." twice, no untranslated.
- [ ] **Step 3: Commit.** `git add assets/i18n && git commit -m "Translate the DuckDB plan's words into Russian and Portuguese"`

### Task 7: The guide, checks and the PR

- [ ] **Step 1: The guide:**

```diff
diff --git i/docs/src/content/docs/sql-editor.md w/docs/src/content/docs/sql-editor.md
index a46dad5d..e7ec2e64 100644
--- i/docs/src/content/docs/sql-editor.md
+++ w/docs/src/content/docs/sql-editor.md
@@ -116,5 +116,7 @@ The operation that takes the most is marked in red with its share ("92% of time"
 :look[Use Up and Down to move, Left and Right to fold and open, and Return (Enter on Windows and Linux) to see an operation's details. **Tree** (Ctrl+Cmd+1, Alt+1 on Windows and Linux) and **Raw** (Ctrl+Cmd+2, Alt+2) switch between the tree and the plan as PostgreSQL wrote it, and **Copy plan** (Cmd/Ctrl+C) copies all of it, or only the selected text in Raw. In the Omarchy look, with the keyboard on the results (Ctrl+J; Ctrl+K goes back to the script), the status line says PLAN: `j`/`k` move, `h`/`l` fold and open, `za` folds, `gg` and `G` go to the first and last line, `enter` shows an operation's details, `t` shows the tree, `r` the plan as PostgreSQL wrote it, and `yy` copies the plan.]{all}:look[Use :key[Up] and :key[Down] to move, :key[Left] and :key[Right] to fold and open, and :key[Return] to see an operation's details. **Tree** (:key[Ctrl+Cmd+1]) and **Raw** (:key[Ctrl+Cmd+2]) switch between the tree and the plan as PostgreSQL wrote it, and **Copy plan** (:key[Mod+C]) copies all of it, or only the selected text in Raw.]{mac}:look[Use :key[Up] and :key[Down] to move, :key[Left] and :key[Right] to fold and open, and :key[Enter] to see an operation's details. **Tree** (:key[Alt+1]) and **Raw** (:key[Alt+2]) switch between the tree and the plan as PostgreSQL wrote it, and **Copy plan** (:key[Ctrl+C]) copies all of it, or only the selected text in Raw.]{win linux}:look[With the keyboard on the results (:key[Ctrl+J]; :key[Ctrl+K] goes back to the script), the status line says PLAN. `j`/`k` move, `h`/`l` fold and open, `za` folds, `gg` and `G` go to the first and last line, and `enter` shows an operation's details. `t` shows the tree, `r` the plan as PostgreSQL wrote it, and `yy` copies the plan.]{omarchy}
 
-Text plans and `FORMAT JSON` plans both show as a tree. A text plan longer than the row limit shows as rows, with a note; where **Show all** is offered (a run that only read), it reads the plan as a tree. Only PostgreSQL results are read as plans.
+Text plans and `FORMAT JSON` plans both show as a tree. A text plan longer than the row limit shows as rows, with a note; where **Show all** is offered (a run that only read), it reads the plan as a tree.
+
+On a Files connection, run `EXPLAIN (FORMAT JSON)` or `EXPLAIN (ANALYZE, FORMAT JSON)` and Results shows DuckDB's plan as a tree too, its operations named as DuckDB names them (Hash Join, Table Scan, Read Csv). Analyzed, each line shows the time the operation took itself, every thread's time added, and the summary shows the run's total time, the rows it returned and the data it read. DuckDB gives no costs, so before a plan runs each line shows only the rows DuckDB expects, and nothing is weighed or marked. Its plan before it runs names no file: a file is read by Read Csv or Read Parquet. DuckDB's plain `EXPLAIN` draws its plan in boxes, which show as rows. Only PostgreSQL and DuckDB results are read as plans.
 
 ## Format
```

- [ ] **Step 2: Checks.** `~/.cargo/bin/cargo fmt --all --check`; `CARGO_TARGET_DIR=target ~/.cargo/bin/cargo clippy --locked --all-targets -- -D warnings`; `CARGO_TARGET_DIR=target ~/.cargo/bin/cargo test --locked -p tabletist-db --lib`, `--test files`, and `-p tabletist --lib` (`--no-fail-fast`: the local Redis is Valkey). By eye, in a throwaway `src/shots.rs` scene never committed: both fixtures in both looks against the boards.
- [ ] **Step 3: Commit** the guide and this plan, rebase on `origin/main`, push, and open the PR against main: "Read DuckDB's JSON plans as the plan tree (#477, 1 of 2)", with the departures above and this hand-test list over a Files connection on the Bookshop exports:
  1. `EXPLAIN (FORMAT JSON) SELECT … FROM orders o JOIN returns r ON r.order_id = o.id`: the tree, Operation and Rows (est.) only, no bar; Raw shows the JSON; Copy plan copies all of it.
  2. `EXPLAIN (ANALYZE, FORMAT JSON)` of the same: Total time, Rows returned, Data read; the hottest operator marked; a file's scan names it.
  3. `EXPLAIN SELECT 1`: DuckDB's boxes, as rows.
  4. Both looks, light and dark.

### After review (PR #482)

- `target` takes `Filename(s)` as DuckDB wrote it: a string is one path (several files are one glob, `…/*.csv`), a list a path each, each named by `Path::file_name`. A folder named `Bookshop, 2026` is no longer split.
- Until PR 2 gives Files the button, the estimate's hint names the typed statement: "EXPLAIN (ANALYZE, FORMAT JSON) runs it and measures each operation." (terminal: "EXPLAIN ANALYZE measures").
- The footer says a file is read by "an operation such as Read Csv or Read Parquet": JSON and Excel files have readers of their own.
- The view decides by `match` on `Source`, every variant named, so a new engine does not compile until it is decided for.
