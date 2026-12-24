# Explain plan tree, run 1: a typed EXPLAIN as a tree Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use rubypowers:subagent-driven-development (recommended) or rubypowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** When a statement's result is a PostgreSQL plan (one column named `QUERY PLAN`), Results draws it as a tree in place of the grid, in both looks. The tree shows each node's own time or cost, with the slowest node and far-off estimates marked. Branches fold, the keyboard walks the tree, and a Tree | Raw switch shows PostgreSQL's own text to read and copy.

**Architecture:** A new pure module, `tabletist_db::plan`, reads PostgreSQL's text or JSON plan into one `Plan`: a tree of nodes in pre-order, with the measures the view needs (self time, self cost, the hottest node, how far off an estimate is, which branches start folded). `SqlRun` reads its shown result once, when the run finishes (`SqlRun::plan`). The tab keeps a `PlanView` (Tree or Raw, cursor, folds, open details), changed only through `PlanKey`s. Keys and clicks become `Action::PlanKey`. The new `src/ui/plan_view.rs` draws the summary, the tree and the raw text. `sql_results.rs` hands a plan to it and puts the Tree | Raw switch and Copy plan in its bar.

**Tech Stack:** Rust, egui (headless tests through `src/testing.rs`), serde_json (already a dependency of tabletist-db), gettext catalogs in `assets/i18n/`.

**Spec:** `docs/superpowers/specs/2026-12-07-explain-plan-tree-design.md`, run 1 of its "Runs". Run 2 (the Explain button, its menu, ⌘E / ⌥⌘E, the rolled-back write mode, the ask before a write) gets its own plan.

**Design:** the canvas (https://claude.ai/artifact/4FtP3GnsXevWfpBsotjVb6), page "SQL editor", group "Explain and the plan tree (#341)". This run builds what `MacPlanCost` and `OmarchyPlanCost` draw for a typed `EXPLAIN`, and the tree and raw boards' bodies (`MacPlanTree`, `MacPlanRaw`, `OmarchyPlanTree`, `OmarchyPlanRaw`), whose results bar says "Plan · …" when the plan was typed. The Explain split button drawn in the toolbars is run 2's. Never commit design material or screenshots, and keep them out of tests.

---

## Decided before code

For Igor's yes or no:

| The spec or the boards | This run builds | Why |
|---|---|---|
| "The tree walk uses the JSON tree's commands (`StepInJson`, `FoldJsonNode`)" | The same keys (←→ / `h` `l`, `za`) on commands of the plan's own: `StepInPlan`, `FoldPlanNode`, beside `MoveInPlan`, `OpenPlanDetails`, `ShowPlanTree`, `ShowPlanRaw`, `CopyPlan` | Settings › Keyboard lists and rebinds commands. One command in two places would rebind the inspector's JSON keys from the plan and back. The Structure view has its own commands for the same reason (`MoveInStructure`). |
| The bar's "Copy plan" (macOS) | Copy plan stands where Copy as is, while a plan shows | Copy as picks cells of the grid, and the tree has none. |
| (not drawn) The plan's `Rows` column when a node ran in several loops | Rows per loop, as PostgreSQL writes them, and "× 3" after them in the secondary colour | Rows per loop are what the estimate is compared with. |
| (not drawn) A typed plan cut by the row limit | The grid, as today, with the strip's words "Plan cut at {rows} lines. Show all reads it as a tree." | Half a plan reads wrong as a tree. |
| (not drawn) `TIMING OFF` | Nodes are weighed by cost, as for a plain EXPLAIN. The summary still has Rows returned, and the columns are Cost (self), Rows, Estimate | There are no times to weigh by. |
| Plan view state | Reset by every run that finishes, and Tree is chosen again | A new run is a new plan. |

The canvas's raw boards write `Buffers: shared hit 12212 read 19190`. PostgreSQL writes `hit=12212 read=19190`. The fixtures below use PostgreSQL's form.

## Files

**tabletist-db**
- Create `crates/tabletist-db/src/plan.rs`: the types, the measures, and reading a statement's rows (`read_result`).
- Create `crates/tabletist-db/src/plan/text.rs`: the text reader.
- Create `crates/tabletist-db/src/plan/json.rs`: the JSON reader.
- Create `crates/tabletist-db/fixtures/plans/analyze.txt`, `estimate.txt`, `analyze.json` and `subplans.txt`.
- Modify `crates/tabletist-db/src/lib.rs`: `pub mod plan;`.
- Modify `crates/tabletist-db/tests/postgres.rs`: a real server's plans read.
- Modify `.gitattributes`: the fixtures keep LF.

**tabletist-core**
- Create `crates/tabletist-core/src/plan_view.rs`: `PlanView` and `PlanKey`, the view's state and how a key changes it.
- Modify `crates/tabletist-core/src/lib.rs`: `pub mod plan_view;`.
- Modify `crates/tabletist-core/src/model.rs`:
  - `SqlRun::plan`, computed in `SqlRun::new`.
  - `SqlTab::plan_view`, reset in `finish_run`.
  - `SqlTab::shown_plan` and `SqlTab::plan_cut`.
  - `Action::PlanKey`.
- Modify `crates/tabletist-core/src/keymap.rs`: `When::Plan`, `When::PlanTree`, seven commands, their info and bindings.

**The app**
- Modify `src/app.rs`: handle `Action::PlanKey`.
- Modify `src/ui/keys.rs`:
  - A plan takes the grid's keys.
  - The chords and the letters become `PlanKey`s.
  - Copy plan.
- Create `src/ui/plan_view.rs`: the summary strip, the tree, the details, the raw text and the footer, in both looks.
- Modify `src/ui/sql_results.rs`:
  - Hand a plan to `plan_view`.
  - "Plan · " in the bar.
  - The Tree | Raw switch and Copy plan.
  - The cut plan's words.
- Modify `src/ui/mod.rs`: `pub mod plan_view;` and `#[cfg(test)] mod plan_view_tests;`.
- Create `src/ui/plan_view_tests.rs`: headless tests.
- Modify `assets/i18n/tabletist.pot`, `ru.po`, `pt-BR.po`: the new strings.
- Modify `docs/src/content/docs/sql-editor.md` and `docs/src/content/docs/keyboard-shortcuts.md`.

Build with `~/.cargo/bin/cargo` (the mise shim fails here). Never put a build in `/tmp`.

---

### Task 1: The plan's types, and PostgreSQL's text plan read

**Files:**
- Create: `crates/tabletist-db/fixtures/plans/analyze.txt`
- Create: `crates/tabletist-db/fixtures/plans/estimate.txt`
- Create: `crates/tabletist-db/src/plan.rs`
- Create: `crates/tabletist-db/src/plan/text.rs`
- Create: `crates/tabletist-db/src/plan/json.rs` (an empty reader for now)
- Modify: `crates/tabletist-db/src/lib.rs` (after `mod pg;` at line 29)
- Modify: `.gitattributes`

- [ ] **Step 1: Write the fixtures**

`crates/tabletist-db/fixtures/plans/analyze.txt`. This is `EXPLAIN (ANALYZE, BUFFERS)` of the boards' query, in Bookshop names. Every line keeps its leading spaces, and the file ends with one newline:

```text
Sort  (cost=48210.11..48210.61 rows=200 width=40) (actual time=1284.104..1284.206 rows=412 loops=1)
  Sort Key: (count(*)) DESC
  Sort Method: quicksort  Memory: 49kB
  Buffers: shared hit=12212 read=19190
  ->  HashAggregate  (cost=48200.47..48202.47 rows=200 width=40) (actual time=1280.903..1281.192 rows=412 loops=1)
        Group Key: p.name
        Batches: 1  Memory Usage: 73kB
        Buffers: shared hit=12212 read=19190
        ->  Hash Join  (cost=14.50..48199.87 rows=120 width=32) (actual time=9.281..1260.177 rows=18204 loops=1)
              Hash Cond: (c.publisher_id = p.id)
              Buffers: shared hit=12212 read=19190
              ->  Seq Scan on book_covers c  (cost=0.00..48183.00 rows=17900 width=8) (actual time=0.019..1187.304 rows=18204 loops=1)
                    Filter: ((kind = 'ebook'::text) AND (created_at >= (now() - '90 days'::interval)))
                    Rows Removed by Filter: 2381796
                    Buffers: shared hit=12180 read=19190
              ->  Hash  (cost=9.00..9.00 rows=412 width=40) (actual time=8.712..8.860 rows=412 loops=1)
                    Buckets: 1024  Batches: 1  Memory Usage: 37kB
                    Buffers: shared hit=32
                    ->  Seq Scan on publishers p  (cost=0.00..9.00 rows=412 width=40) (actual time=0.006..0.141 rows=412 loops=1)
                          Buffers: shared hit=32
Planning Time: 3.104 ms
Execution Time: 1284.402 ms
```

`crates/tabletist-db/fixtures/plans/estimate.txt` is the same plan under a plain `EXPLAIN`:

```text
Sort  (cost=48210.11..48210.61 rows=200 width=40)
  Sort Key: (count(*)) DESC
  ->  HashAggregate  (cost=48200.47..48202.47 rows=200 width=40)
        Group Key: p.name
        ->  Hash Join  (cost=14.50..48199.87 rows=120 width=32)
              Hash Cond: (c.publisher_id = p.id)
              ->  Seq Scan on book_covers c  (cost=0.00..48183.00 rows=17900 width=8)
                    Filter: ((kind = 'ebook'::text) AND (created_at >= (now() - '90 days'::interval)))
              ->  Hash  (cost=9.00..9.00 rows=412 width=40)
                    ->  Seq Scan on publishers p  (cost=0.00..9.00 rows=412 width=40)
```

Append to `.gitattributes`:

```gitattributes

# Plans the plan tests read: their columns are their structure, LF on every checkout.
crates/tabletist-db/fixtures/plans/* text eol=lf
```

- [ ] **Step 2: Write the failing test**

Create `crates/tabletist-db/src/plan.rs` with the types and, at its end, the tests. The measures (Task 4) and `read_result` (Task 5) come later; `measure` is only a stub here:

```rust
//! A query plan as PostgreSQL writes it, read from `EXPLAIN`'s text or
//! JSON into one tree, with the numbers the plan view shows: each node's
//! own time or cost, the node that takes most of it, and estimates that
//! are far off.

mod json;
mod text;

/// One plan.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Plan {
    /// Every node in pre-order: the root first, each node before its
    /// children, each child after its elder siblings' whole branches.
    pub nodes: Vec<Node>,
    pub planning_ms: Option<f64>,
    pub execution_ms: Option<f64>,
    /// The plan's lines other than its two times (triggers, JIT, the
    /// planner's buffers), as written.
    pub notes: Vec<Property>,
    /// Whether nodes are weighed by time (`ANALYZE` with timing) or by
    /// cost. Set by `measure`.
    pub timed: bool,
    /// The weights of all nodes together. Set by `measure`.
    pub total: f64,
    /// The node with the largest weight, when any weighs anything. Set by
    /// `measure`.
    pub hottest: Option<usize>,
}

/// One operation of a plan.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Node {
    /// "Seq Scan", "Hash Left Join", "HashAggregate".
    pub operation: String,
    /// What it works on: "on book_covers c", "using covers_kind_idx on
    /// book_covers c". Empty when nothing.
    pub target: String,
    /// The subplan the node heads: "InitPlan 1 (returns $0)", "SubPlan 2",
    /// "CTE recent".
    pub label: Option<String>,
    pub estimate: Option<Estimate>,
    pub actual: Option<Actual>,
    /// Analyzed, and this node never ran.
    pub never_executed: bool,
    pub buffers: Option<Buffers>,
    /// Its other lines in the order written: Filter, Sort Key, Buffers…
    pub properties: Vec<Property>,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    /// 0 for the root.
    pub depth: usize,
    /// Its time over all its loops less its children's, never below 0.
    /// Set by `measure`.
    pub self_ms: Option<f64>,
    /// Its total cost less its children's, never below 0. Set by
    /// `measure`.
    pub self_cost: Option<f64>,
}

/// The planner's numbers for a node.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Estimate {
    pub startup_cost: f64,
    pub total_cost: f64,
    /// Per loop.
    pub rows: f64,
    pub width: u64,
}

/// What a node did when it ran.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Actual {
    /// `None` under `TIMING OFF`.
    pub startup_ms: Option<f64>,
    /// Per loop; `None` under `TIMING OFF`.
    pub total_ms: Option<f64>,
    /// Per loop.
    pub rows: f64,
    pub loops: f64,
}

impl Actual {
    /// Its time over all its loops.
    pub fn spent_ms(self) -> Option<f64> {
        Some(self.total_ms? * self.loops)
    }
}

/// The shared buffers a node (with its children) touched.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Buffers {
    pub shared_hit: u64,
    pub shared_read: u64,
}

impl Buffers {
    /// From a text plan's `Buffers:` line: `shared hit=12212 read=19190,
    /// temp read=10 written=10`. `None` without a shared group.
    pub(crate) fn from_text(value: &str) -> Option<Buffers> {
        let shared = value
            .split(", ")
            .find_map(|group| group.strip_prefix("shared "))?;
        let mut buffers = Buffers::default();
        for (key, count) in shared.split(' ').filter_map(|pair| pair.split_once('=')) {
            let count = count.parse().ok()?;
            match key {
                "hit" => buffers.shared_hit = count,
                "read" => buffers.shared_read = count,
                _ => {}
            }
        }
        Some(buffers)
    }
}

/// One line of a node or of the plan: `Filter: (kind = 'ebook'::text)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Property {
    pub name: String,
    pub value: String,
}

impl Node {
    /// The value of its line `name`, as written.
    pub fn property(&self, name: &str) -> Option<&str> {
        self.properties
            .iter()
            .find(|property| property.name == name)
            .map(|property| property.value.as_str())
    }
}

impl Plan {
    /// Reads a plan `EXPLAIN` wrote as text. `None` when `text` is not one.
    pub fn from_text(text: &str) -> Option<Plan> {
        text::read(text).map(Plan::measure)
    }

    /// Reads a plan `EXPLAIN (FORMAT JSON)` wrote. `None` when `text` is
    /// not one.
    pub fn from_json(text: &str) -> Option<Plan> {
        json::read(text).map(Plan::measure)
    }

    /// Works out the measures the fields above say `measure` sets.
    fn measure(self) -> Plan {
        self
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    pub(super) const ANALYZE: &str = include_str!("../fixtures/plans/analyze.txt");
    pub(super) const ESTIMATE: &str = include_str!("../fixtures/plans/estimate.txt");

    fn names(plan: &Plan) -> Vec<(&str, &str, usize, Option<usize>)> {
        plan.nodes
            .iter()
            .map(|node| {
                let (operation, target) = (node.operation.as_str(), node.target.as_str());
                (operation, target, node.depth, node.parent)
            })
            .collect()
    }

    #[test]
    fn a_text_plan_reads_as_its_tree() {
        let plan = Plan::from_text(ANALYZE).unwrap();
        assert_eq!(
            names(&plan),
            [
                ("Sort", "", 0, None),
                ("HashAggregate", "", 1, Some(0)),
                ("Hash Join", "", 2, Some(1)),
                ("Seq Scan", "on book_covers c", 3, Some(2)),
                ("Hash", "", 3, Some(2)),
                ("Seq Scan", "on publishers p", 4, Some(4)),
            ]
        );
        assert_eq!(plan.nodes[2].children, [3, 4]);
        assert_eq!(
            plan.nodes[3].estimate,
            Some(Estimate {
                startup_cost: 0.0,
                total_cost: 48183.0,
                rows: 17900.0,
                width: 8,
            })
        );
        assert_eq!(
            plan.nodes[3].actual,
            Some(Actual {
                startup_ms: Some(0.019),
                total_ms: Some(1187.304),
                rows: 18204.0,
                loops: 1.0,
            })
        );
        assert_eq!(plan.nodes[3].property("Rows Removed by Filter"), Some("2381796"));
        assert_eq!(
            plan.nodes[0].property("Sort Method"),
            Some("quicksort  Memory: 49kB")
        );
        assert_eq!(
            plan.nodes[0].buffers,
            Some(Buffers {
                shared_hit: 12212,
                shared_read: 19190,
            })
        );
        assert_eq!(plan.planning_ms, Some(3.104));
        assert_eq!(plan.execution_ms, Some(1284.402));
        assert!(plan.notes.is_empty());
    }

    #[test]
    fn an_estimate_has_no_actual_numbers() {
        let plan = Plan::from_text(ESTIMATE).unwrap();
        assert_eq!(plan.nodes.len(), 6);
        assert!(plan.nodes.iter().all(|node| node.actual.is_none()));
        assert_eq!(plan.nodes[0].estimate.unwrap().total_cost, 48210.61);
        assert_eq!(plan.planning_ms, None);
    }
}
```

`crates/tabletist-db/src/plan/json.rs`, until Task 3:

```rust
//! PostgreSQL's JSON plan, as `EXPLAIN (FORMAT JSON)` writes it.

use super::Plan;

pub(super) fn read(_text: &str) -> Option<Plan> {
    None
}
```

In `crates/tabletist-db/src/lib.rs`, after `mod pg;`:

```rust
pub mod plan;
```

- [ ] **Step 3: Run the tests to see them fail**

Run: `~/.cargo/bin/cargo test -p tabletist-db --lib plan::`
Expected: a compile error, because `text` is missing.

- [ ] **Step 4: Write the text reader**

Create `crates/tabletist-db/src/plan/text.rs`:

```rust
//! PostgreSQL's text plan, as `EXPLAIN` writes it without `FORMAT`.
//!
//! The root is the first line, at the left edge. A child is a line
//! `->  Operation  (…)`: its name starts two places after the arrow's
//! spaces, and its lines and its own children start two places after its
//! name. A line that names a subplan (`InitPlan 1 (returns $0)`,
//! `SubPlan 2`, `CTE recent`) heads the child that follows it. Lines at the
//! left edge after the tree are the plan's own: its times, triggers, JIT.

use super::{Actual, Buffers, Estimate, Node, Plan, Property};

/// Reads a text plan. `None` when the text is not one: empty, or another
/// format's (YAML, XML, JSON).
pub(super) fn read(text: &str) -> Option<Plan> {
    let mut plan = Plan::default();
    // The nodes a line can still belong to, the deepest last, each with
    // the column its own lines start at.
    let mut open: Vec<(usize, usize)> = Vec::new();
    let mut label: Option<String> = None;
    let mut in_notes = false;
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        if line.trim().is_empty() {
            continue;
        }
        let indent = line.len() - line.trim_start_matches(' ').len();
        let rest = &line[indent..];
        if plan.nodes.is_empty() {
            if indent != 0 || !looks_like_text(rest) {
                return None;
            }
            plan.nodes.push(node(rest, None, 0, None));
            open.push((0, 2));
            continue;
        }
        if in_notes || indent == 0 {
            in_notes = true;
            note(&mut plan, rest);
            continue;
        }
        while open.last().is_some_and(|&(_, column)| column > indent) {
            open.pop();
        }
        let &(owner, _) = open.last()?;
        if let Some(head) = rest.strip_prefix("->") {
            let name = head.trim_start();
            let name_column = indent + 2 + (head.len() - name.len());
            let depth = plan.nodes[owner].depth + 1;
            let index = plan.nodes.len();
            plan.nodes.push(node(name, Some(owner), depth, label.take()));
            plan.nodes[owner].children.push(index);
            open.push((index, name_column + 2));
        } else if is_subplan(rest) {
            label = Some(rest.to_owned());
        } else {
            property(&mut plan.nodes[owner], rest);
        }
    }
    (!plan.nodes.is_empty()).then_some(plan)
}

/// Whether a first line can start a text plan: not another format's.
fn looks_like_text(first: &str) -> bool {
    !["[", "{", "<", "- "].iter().any(|start| first.starts_with(start))
}

/// A line that names the subplan under it.
fn is_subplan(line: &str) -> bool {
    !line.contains(':')
        && ["InitPlan", "SubPlan", "CTE "]
            .iter()
            .any(|start| line.starts_with(start))
}

fn node(head: &str, parent: Option<usize>, depth: usize, label: Option<String>) -> Node {
    let (name, estimate, actual, never_executed) = head_parts(head);
    let (operation, target) = split_name(name);
    Node {
        operation,
        target,
        label,
        estimate,
        actual,
        never_executed,
        parent,
        depth,
        ..Node::default()
    }
}

/// A node's line: its name, then `(cost=…)`, `(actual …)` or
/// `(never executed)`, each where the options put them.
fn head_parts(head: &str) -> (&str, Option<Estimate>, Option<Actual>, bool) {
    let at = [" (cost=", " (actual ", " (never executed)"]
        .iter()
        .filter_map(|start| head.find(start))
        .min();
    let Some(at) = at else {
        return (head.trim_end(), None, None, false);
    };
    let (mut estimate, mut actual, mut never_executed) = (None, None, false);
    let mut rest = &head[at..];
    while let Some(open) = rest.find('(') {
        let Some(close) = rest[open..].find(')') else {
            break;
        };
        let group = &rest[open + 1..open + close];
        rest = &rest[open + close + 1..];
        let fields: Vec<(&str, &str)> = group
            .split(' ')
            .filter_map(|word| word.split_once('='))
            .collect();
        if group == "never executed" {
            never_executed = true;
        } else if group.starts_with("cost=") {
            estimate = estimate_of(&fields);
        } else if group.starts_with("actual") {
            actual = actual_of(&fields);
        }
    }
    (head[..at].trim_end(), estimate, actual, never_executed)
}

fn field<'a>(fields: &[(&str, &'a str)], key: &str) -> Option<&'a str> {
    fields
        .iter()
        .find(|(name, _)| *name == key)
        .map(|(_, value)| *value)
}

/// `0.019..1187.304`.
fn range(value: &str) -> Option<(f64, f64)> {
    let (first, last) = value.split_once("..")?;
    Some((first.parse().ok()?, last.parse().ok()?))
}

fn estimate_of(fields: &[(&str, &str)]) -> Option<Estimate> {
    let (startup_cost, total_cost) = range(field(fields, "cost")?)?;
    Some(Estimate {
        startup_cost,
        total_cost,
        rows: field(fields, "rows")?.parse().ok()?,
        width: field(fields, "width")?.parse().ok()?,
    })
}

/// `actual time=0.019..1187.304 rows=18204 loops=1`, or without `time=`
/// under `TIMING OFF`. PostgreSQL 18 writes rows with two decimals.
fn actual_of(fields: &[(&str, &str)]) -> Option<Actual> {
    let time = field(fields, "time").and_then(range);
    Some(Actual {
        startup_ms: time.map(|(first, _)| first),
        total_ms: time.map(|(_, last)| last),
        rows: field(fields, "rows")?.parse().ok()?,
        loops: field(fields, "loops")?.parse().ok()?,
    })
}

/// "Seq Scan on book_covers c" as its operation and its target.
fn split_name(name: &str) -> (String, String) {
    let at = [" using ", " on "]
        .iter()
        .filter_map(|word| name.find(word))
        .min();
    match at {
        Some(at) => (name[..at].to_owned(), name[at + 1..].to_owned()),
        None => (name.to_owned(), String::new()),
    }
}

/// `Name: value`, or a line without a colon as its name alone.
fn split_line(line: &str) -> Property {
    let (name, value) = match line.split_once(": ") {
        Some((name, value)) => (name, value),
        None => (line.strip_suffix(':').unwrap_or(line), ""),
    };
    Property {
        name: name.to_owned(),
        value: value.to_owned(),
    }
}

fn property(node: &mut Node, line: &str) {
    let property = split_line(line);
    if property.name == "Buffers" {
        node.buffers = Buffers::from_text(&property.value);
    }
    node.properties.push(property);
}

/// A line of the plan's own. Before PostgreSQL 10 the times were
/// "Planning time" and "Total runtime".
fn note(plan: &mut Plan, line: &str) {
    let property = split_line(line);
    let ms = || property.value.strip_suffix(" ms")?.parse::<f64>().ok();
    match property.name.as_str() {
        "Planning Time" | "Planning time" => plan.planning_ms = ms(),
        "Execution Time" | "Total runtime" => plan.execution_ms = ms(),
        _ => plan.notes.push(property),
    }
}
```

- [ ] **Step 5: Run the tests to see them pass**

Run: `~/.cargo/bin/cargo test -p tabletist-db --lib plan::`
Expected: PASS, 2 tests.

- [ ] **Step 6: Commit**

```bash
git add .gitattributes crates/tabletist-db/fixtures/plans crates/tabletist-db/src/plan.rs crates/tabletist-db/src/plan crates/tabletist-db/src/lib.rs
git commit -m "Read PostgreSQL's text plan into a tree"
```

---

### Task 2: Subplans, loops, workers, `COSTS OFF`, `TIMING OFF`, and texts that are no plan

**Files:**
- Create: `crates/tabletist-db/fixtures/plans/subplans.txt`
- Modify: `crates/tabletist-db/src/plan.rs` (tests)

- [ ] **Step 1: Write the fixture**

`crates/tabletist-db/fixtures/plans/subplans.txt`:

```text
Gather  (cost=1000.00..20541.10 rows=3 width=44) (actual time=2.310..41.902 rows=3 loops=1)
  Workers Planned: 2
  Workers Launched: 2
  InitPlan 1 (returns $0)
    ->  Result  (cost=0.00..0.01 rows=1 width=8) (actual time=0.002..0.002 rows=1 loops=1)
  ->  Parallel Seq Scan on orders o  (cost=0.00..19540.80 rows=1 width=44) (actual time=24.115..36.207 rows=1 loops=3)
        Filter: ((total > $0) AND (customer_id = 42))
        Rows Removed by Filter: 333333
        Worker 0:  actual time=30.101..30.101 rows=0 loops=1
        SubPlan 2
          ->  Index Scan using customers_pkey on customers c  (cost=0.42..8.44 rows=1 width=4) (never executed)
                Index Cond: (id = o.customer_id)
Planning Time: 0.210 ms
Trigger for constraint orders_customer_fk: time=0.412 calls=1
JIT:
  Functions: 4
  Options: Inlining false, Optimization false, Expressions true, Deforming true
Execution Time: 42.007 ms
```

- [ ] **Step 2: Write the failing tests**

Add to `mod tests` in `crates/tabletist-db/src/plan.rs`:

```rust
    pub(super) const SUBPLANS: &str = include_str!("../fixtures/plans/subplans.txt");

    #[test]
    fn subplans_head_their_nodes_and_the_plans_lines_are_notes() {
        let plan = Plan::from_text(SUBPLANS).unwrap();
        assert_eq!(
            names(&plan),
            [
                ("Gather", "", 0, None),
                ("Result", "", 1, Some(0)),
                ("Parallel Seq Scan", "on orders o", 1, Some(0)),
                ("Index Scan", "using customers_pkey on customers c", 2, Some(2)),
            ]
        );
        assert_eq!(plan.nodes[1].label.as_deref(), Some("InitPlan 1 (returns $0)"));
        assert_eq!(plan.nodes[3].label.as_deref(), Some("SubPlan 2"));
        assert_eq!(plan.nodes[2].label, None);
        assert!(plan.nodes[3].never_executed);
        assert_eq!(plan.nodes[3].actual, None);
        assert_eq!(plan.nodes[3].property("Index Cond"), Some("(id = o.customer_id)"));
        assert_eq!(plan.nodes[2].actual.unwrap().loops, 3.0);
        assert_eq!(
            plan.nodes[2].property("Worker 0"),
            Some(" actual time=30.101..30.101 rows=0 loops=1")
        );
        assert_eq!(plan.nodes[0].property("Workers Launched"), Some("2"));
        assert_eq!(plan.planning_ms, Some(0.21));
        assert_eq!(plan.execution_ms, Some(42.007));
        let notes: Vec<&str> = plan.notes.iter().map(|note| note.name.as_str()).collect();
        assert_eq!(
            notes,
            ["Trigger for constraint orders_customer_fk", "JIT", "Functions", "Options"]
        );
    }

    #[test]
    fn costs_off_and_timing_off_leave_their_numbers_out() {
        let text = "Sort (actual rows=412 loops=1)\n  Sort Key: (count(*)) DESC\n  ->  HashAggregate (actual rows=412 loops=1)\n        Group Key: p.name\n";
        let plan = Plan::from_text(text).unwrap();
        assert_eq!(plan.nodes.len(), 2);
        assert_eq!(plan.nodes[0].operation, "Sort");
        assert_eq!(plan.nodes[0].estimate, None);
        assert_eq!(
            plan.nodes[1].actual,
            Some(Actual {
                startup_ms: None,
                total_ms: None,
                rows: 412.0,
                loops: 1.0,
            })
        );
        assert_eq!(plan.nodes[1].property("Group Key"), Some("p.name"));
    }

    #[test]
    fn rows_with_decimals_read() {
        // PostgreSQL 18 writes a node's actual rows with two decimals.
        let text = "Seq Scan on book_covers c  (cost=0.00..48183.00 rows=17900 width=8) (actual time=0.019..1187.304 rows=18204.00 loops=1)\n";
        let plan = Plan::from_text(text).unwrap();
        assert_eq!(plan.nodes[0].actual.unwrap().rows, 18204.0);
    }

    #[test]
    fn a_line_ending_in_a_carriage_return_reads_as_one_without() {
        let plan = Plan::from_text(&ANALYZE.replace('\n', "\r\n")).unwrap();
        assert_eq!(plan, Plan::from_text(ANALYZE).unwrap());
    }

    #[test]
    fn other_formats_are_no_text_plan() {
        for text in [
            "",
            "   ",
            "- Plan: \n    Node Type: \"Sort\"",
            "<explain xmlns=\"http://www.postgresql.org/2009/explain\">",
            "[\n  {\n    \"Plan\": {}\n  }\n]",
            "  ->  Hash  (cost=9.00..9.00 rows=412 width=40)",
        ] {
            assert_eq!(Plan::from_text(text), None, "{text:?}");
        }
    }
```

- [ ] **Step 3: Run the tests**

Run: `~/.cargo/bin/cargo test -p tabletist-db --lib plan::`
Expected: PASS for all 7. Task 1's reader already handles these cases; the tests pin them down. If one fails, fix the reader and keep the test as it is: the fixture is PostgreSQL's own layout.

- [ ] **Step 4: Commit**

```bash
git add crates/tabletist-db/fixtures/plans/subplans.txt crates/tabletist-db/src/plan.rs
git commit -m "Pin down subplans, loops and option variants of text plans"
```

---

### Task 3: PostgreSQL's JSON plan read into the same tree

**Files:**
- Create: `crates/tabletist-db/fixtures/plans/analyze.json`
- Modify: `crates/tabletist-db/src/plan/json.rs`
- Modify: `crates/tabletist-db/src/plan.rs` (tests)

- [ ] **Step 1: Write the fixture**

`crates/tabletist-db/fixtures/plans/analyze.json` is `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)` of the same query as `analyze.txt`, with the same numbers:

```json
[
  {
    "Plan": {
      "Node Type": "Sort",
      "Parallel Aware": false,
      "Async Capable": false,
      "Startup Cost": 48210.11,
      "Total Cost": 48210.61,
      "Plan Rows": 200,
      "Plan Width": 40,
      "Actual Startup Time": 1284.104,
      "Actual Total Time": 1284.206,
      "Actual Rows": 412,
      "Actual Loops": 1,
      "Sort Key": [
        "(count(*)) DESC"
      ],
      "Sort Method": "quicksort",
      "Sort Space Used": 49,
      "Sort Space Type": "Memory",
      "Shared Hit Blocks": 12212,
      "Shared Read Blocks": 19190,
      "Shared Dirtied Blocks": 0,
      "Shared Written Blocks": 0,
      "Local Hit Blocks": 0,
      "Local Read Blocks": 0,
      "Local Dirtied Blocks": 0,
      "Local Written Blocks": 0,
      "Temp Read Blocks": 0,
      "Temp Written Blocks": 0,
      "Plans": [
        {
          "Node Type": "Aggregate",
          "Parent Relationship": "Outer",
          "Parallel Aware": false,
          "Async Capable": false,
          "Strategy": "Hashed",
          "Partial Mode": "Simple",
          "Startup Cost": 48200.47,
          "Total Cost": 48202.47,
          "Plan Rows": 200,
          "Plan Width": 40,
          "Actual Startup Time": 1280.903,
          "Actual Total Time": 1281.192,
          "Actual Rows": 412,
          "Actual Loops": 1,
          "Group Key": [
            "p.name"
          ],
          "Planned Partitions": 0,
          "HashAgg Batches": 1,
          "Peak Memory Usage": 73,
          "Disk Usage": 0,
          "Shared Hit Blocks": 12212,
          "Shared Read Blocks": 19190,
          "Shared Dirtied Blocks": 0,
          "Shared Written Blocks": 0,
          "Local Hit Blocks": 0,
          "Local Read Blocks": 0,
          "Local Dirtied Blocks": 0,
          "Local Written Blocks": 0,
          "Temp Read Blocks": 0,
          "Temp Written Blocks": 0,
          "Plans": [
            {
              "Node Type": "Hash Join",
              "Parent Relationship": "Outer",
              "Parallel Aware": false,
              "Async Capable": false,
              "Join Type": "Inner",
              "Startup Cost": 14.5,
              "Total Cost": 48199.87,
              "Plan Rows": 120,
              "Plan Width": 32,
              "Actual Startup Time": 9.281,
              "Actual Total Time": 1260.177,
              "Actual Rows": 18204,
              "Actual Loops": 1,
              "Inner Unique": true,
              "Hash Cond": "(c.publisher_id = p.id)",
              "Shared Hit Blocks": 12212,
              "Shared Read Blocks": 19190,
              "Shared Dirtied Blocks": 0,
              "Shared Written Blocks": 0,
              "Local Hit Blocks": 0,
              "Local Read Blocks": 0,
              "Local Dirtied Blocks": 0,
              "Local Written Blocks": 0,
              "Temp Read Blocks": 0,
              "Temp Written Blocks": 0,
              "Plans": [
                {
                  "Node Type": "Seq Scan",
                  "Parent Relationship": "Outer",
                  "Parallel Aware": false,
                  "Async Capable": false,
                  "Relation Name": "book_covers",
                  "Alias": "c",
                  "Startup Cost": 0.0,
                  "Total Cost": 48183.0,
                  "Plan Rows": 17900,
                  "Plan Width": 8,
                  "Actual Startup Time": 0.019,
                  "Actual Total Time": 1187.304,
                  "Actual Rows": 18204,
                  "Actual Loops": 1,
                  "Filter": "((kind = 'ebook'::text) AND (created_at >= (now() - '90 days'::interval)))",
                  "Rows Removed by Filter": 2381796,
                  "Shared Hit Blocks": 12180,
                  "Shared Read Blocks": 19190,
                  "Shared Dirtied Blocks": 0,
                  "Shared Written Blocks": 0,
                  "Local Hit Blocks": 0,
                  "Local Read Blocks": 0,
                  "Local Dirtied Blocks": 0,
                  "Local Written Blocks": 0,
                  "Temp Read Blocks": 0,
                  "Temp Written Blocks": 0
                },
                {
                  "Node Type": "Hash",
                  "Parent Relationship": "Inner",
                  "Parallel Aware": false,
                  "Async Capable": false,
                  "Startup Cost": 9.0,
                  "Total Cost": 9.0,
                  "Plan Rows": 412,
                  "Plan Width": 40,
                  "Actual Startup Time": 8.712,
                  "Actual Total Time": 8.86,
                  "Actual Rows": 412,
                  "Actual Loops": 1,
                  "Hash Buckets": 1024,
                  "Original Hash Buckets": 1024,
                  "Hash Batches": 1,
                  "Original Hash Batches": 1,
                  "Peak Memory Usage": 37,
                  "Shared Hit Blocks": 32,
                  "Shared Read Blocks": 0,
                  "Shared Dirtied Blocks": 0,
                  "Shared Written Blocks": 0,
                  "Local Hit Blocks": 0,
                  "Local Read Blocks": 0,
                  "Local Dirtied Blocks": 0,
                  "Local Written Blocks": 0,
                  "Temp Read Blocks": 0,
                  "Temp Written Blocks": 0,
                  "Plans": [
                    {
                      "Node Type": "Seq Scan",
                      "Parent Relationship": "Outer",
                      "Parallel Aware": false,
                      "Async Capable": false,
                      "Relation Name": "publishers",
                      "Alias": "p",
                      "Startup Cost": 0.0,
                      "Total Cost": 9.0,
                      "Plan Rows": 412,
                      "Plan Width": 40,
                      "Actual Startup Time": 0.006,
                      "Actual Total Time": 0.141,
                      "Actual Rows": 412,
                      "Actual Loops": 1,
                      "Shared Hit Blocks": 32,
                      "Shared Read Blocks": 0,
                      "Shared Dirtied Blocks": 0,
                      "Shared Written Blocks": 0,
                      "Local Hit Blocks": 0,
                      "Local Read Blocks": 0,
                      "Local Dirtied Blocks": 0,
                      "Local Written Blocks": 0,
                      "Temp Read Blocks": 0,
                      "Temp Written Blocks": 0
                    }
                  ]
                }
              ]
            }
          ]
        }
      ]
    },
    "Planning": {
      "Shared Hit Blocks": 12,
      "Shared Read Blocks": 0,
      "Shared Dirtied Blocks": 0,
      "Shared Written Blocks": 0,
      "Local Hit Blocks": 0,
      "Local Read Blocks": 0,
      "Local Dirtied Blocks": 0,
      "Local Written Blocks": 0,
      "Temp Read Blocks": 0,
      "Temp Written Blocks": 0
    },
    "Planning Time": 3.104,
    "Triggers": [],
    "Execution Time": 1284.402
  }
]
```

- [ ] **Step 2: Write the failing tests**

Add to `mod tests` in `plan.rs`:

```rust
    pub(super) const ANALYZE_JSON: &str = include_str!("../fixtures/plans/analyze.json");

    /// What both readers agree on: everything but the lines' wording.
    fn shape(plan: &Plan) -> Vec<String> {
        plan.nodes
            .iter()
            .map(|node| {
                format!(
                    "{} | {} | {:?} | {:?} | {:?} | {:?} | {:?} | {:?}",
                    node.operation,
                    node.target,
                    node.label,
                    node.estimate,
                    node.actual,
                    node.buffers,
                    node.parent,
                    node.children,
                )
            })
            .collect()
    }

    #[test]
    fn a_json_plan_reads_as_the_text_plan_does() {
        let json = Plan::from_json(ANALYZE_JSON).unwrap();
        let text = Plan::from_text(ANALYZE).unwrap();
        assert_eq!(shape(&json), shape(&text));
        assert_eq!(json.planning_ms, text.planning_ms);
        assert_eq!(json.execution_ms, text.execution_ms);
        assert_eq!(json.nodes[2].property("Hash Cond"), Some("(c.publisher_id = p.id)"));
        assert_eq!(json.nodes[1].property("Group Key"), Some("p.name"));
        assert_eq!(json.nodes[0].property("Sort Key"), Some("(count(*)) DESC"));
        assert_eq!(
            json.nodes[0].property("Buffers"),
            Some("shared hit=12212 read=19190")
        );
        assert_eq!(json.nodes[3].property("Rows Removed by Filter"), Some("2381796"));
        // Lines PostgreSQL writes first come first, as in the text.
        let lines: Vec<&str> = json.nodes[3]
            .properties
            .iter()
            .map(|property| property.name.as_str())
            .collect();
        assert_eq!(&lines[..3], ["Filter", "Rows Removed by Filter", "Buffers"]);
    }

    #[test]
    fn json_names_operations_as_the_text_does() {
        let node = |fields: &str| {
            let text = format!(
                "[{{\"Plan\": {{{fields}, \"Startup Cost\": 0, \"Total Cost\": 1, \"Plan Rows\": 1, \"Plan Width\": 4}}}}]"
            );
            let plan = Plan::from_json(&text).unwrap();
            let root = &plan.nodes[0];
            format!("{} | {}", root.operation, root.target)
        };
        assert_eq!(
            node(r#""Node Type": "Aggregate", "Strategy": "Sorted", "Partial Mode": "Finalize""#),
            "Finalize GroupAggregate | "
        );
        assert_eq!(
            node(r#""Node Type": "Hash Join", "Join Type": "Left""#),
            "Hash Left Join | "
        );
        assert_eq!(
            node(r#""Node Type": "Nested Loop", "Join Type": "Anti""#),
            "Nested Loop Anti Join | "
        );
        assert_eq!(
            node(r#""Node Type": "Seq Scan", "Parallel Aware": true, "Relation Name": "orders", "Alias": "orders""#),
            "Parallel Seq Scan | on orders"
        );
        assert_eq!(
            node(r#""Node Type": "Index Only Scan", "Scan Direction": "Backward", "Index Name": "orders_pkey", "Relation Name": "orders", "Alias": "o""#),
            "Index Only Scan Backward | using orders_pkey on orders o"
        );
        assert_eq!(
            node(r#""Node Type": "ModifyTable", "Operation": "Update", "Relation Name": "orders", "Alias": "orders""#),
            "Update | on orders"
        );
        assert_eq!(
            node(r#""Node Type": "Subquery Scan", "Alias": "recent""#),
            "Subquery Scan | on recent"
        );
        assert_eq!(
            node(r#""Node Type": "CTE Scan", "CTE Name": "recent", "Alias": "r""#),
            "CTE Scan | on recent r"
        );
    }

    #[test]
    fn a_json_node_that_never_ran_has_no_actual_numbers() {
        let text = r#"[{"Plan": {"Node Type": "Result", "Startup Cost": 0, "Total Cost": 1, "Plan Rows": 1, "Plan Width": 4, "Actual Startup Time": 0.0, "Actual Total Time": 0.0, "Actual Rows": 0, "Actual Loops": 0, "Subplan Name": "SubPlan 1"}}]"#;
        let plan = Plan::from_json(text).unwrap();
        assert!(plan.nodes[0].never_executed);
        assert_eq!(plan.nodes[0].actual, None);
        assert_eq!(plan.nodes[0].label.as_deref(), Some("SubPlan 1"));
    }

    #[test]
    fn json_that_is_no_plan_reads_as_none() {
        for text in ["", "[]", "[{}]", "{\"Plan\": 3}", "not json"] {
            assert_eq!(Plan::from_json(text), None, "{text:?}");
        }
    }
```

- [ ] **Step 3: Run the tests to see them fail**

Run: `~/.cargo/bin/cargo test -p tabletist-db --lib plan::`
Expected: the four new tests FAIL (the reader returns `None`).

- [ ] **Step 4: Write the JSON reader**

Replace `crates/tabletist-db/src/plan/json.rs`:

```rust
//! PostgreSQL's JSON plan, as `EXPLAIN (FORMAT JSON)` writes it, read into
//! the tree the text reader makes: the same operation names and targets,
//! and the buffers as the text's `Buffers:` line.

use serde_json::{Map, Value};

use super::{Actual, Buffers, Estimate, Node, Plan, Property};

/// The keys that make a node's name, numbers and children: not lines.
const READ: &[&str] = &[
    "Node Type",
    "Strategy",
    "Partial Mode",
    "Operation",
    "Join Type",
    "Parallel Aware",
    "Async Capable",
    "Scan Direction",
    "Relation Name",
    "Alias",
    "Schema",
    "Index Name",
    "CTE Name",
    "Function Name",
    "Subplan Name",
    "Parent Relationship",
    "Startup Cost",
    "Total Cost",
    "Plan Rows",
    "Plan Width",
    "Actual Startup Time",
    "Actual Total Time",
    "Actual Rows",
    "Actual Loops",
    "Plans",
    "Shared Hit Blocks",
    "Shared Read Blocks",
    "Shared Dirtied Blocks",
    "Shared Written Blocks",
    "Local Hit Blocks",
    "Local Read Blocks",
    "Local Dirtied Blocks",
    "Local Written Blocks",
    "Temp Read Blocks",
    "Temp Written Blocks",
];

/// Lines in the order the text writes them. serde_json sorts an object's
/// keys, so the rest follow in that order.
const FIRST: &[&str] = &[
    "Output",
    "Sort Key",
    "Presorted Key",
    "Group Key",
    "Index Cond",
    "Recheck Cond",
    "Hash Cond",
    "Merge Cond",
    "Join Filter",
    "Rows Removed by Join Filter",
    "Filter",
    "Rows Removed by Filter",
    "Rows Removed by Index Recheck",
    "Sort Method",
    "Heap Fetches",
    "Workers Planned",
    "Workers Launched",
];

pub(super) fn read(text: &str) -> Option<Plan> {
    let value: Value = serde_json::from_str(text).ok()?;
    let top = match &value {
        Value::Array(items) => items.first()?.as_object()?,
        Value::Object(object) => object,
        _ => return None,
    };
    let root = top.get("Plan")?.as_object()?;
    let mut plan = Plan::default();
    add(&mut plan, root, None, 0);
    let ms = |key: &str| top.get(key).and_then(Value::as_f64);
    plan.planning_ms = ms("Planning Time");
    plan.execution_ms = ms("Execution Time").or_else(|| ms("Total Runtime"));
    for (name, value) in top {
        let read = ["Plan", "Planning Time", "Execution Time", "Total Runtime"];
        if read.contains(&name.as_str()) || value.as_array().is_some_and(Vec::is_empty) {
            continue;
        }
        plan.notes.push(Property {
            name: name.clone(),
            value: shown(value),
        });
    }
    Some(plan)
}

/// Adds `object` and its children, in pre-order.
fn add(plan: &mut Plan, object: &Map<String, Value>, parent: Option<usize>, depth: usize) {
    let index = plan.nodes.len();
    plan.nodes.push(node(object, parent, depth));
    if let Some(parent) = parent {
        plan.nodes[parent].children.push(index);
    }
    let children = object.get("Plans").and_then(Value::as_array);
    for child in children.into_iter().flatten().filter_map(Value::as_object) {
        add(plan, child, Some(index), depth + 1);
    }
}

fn node(object: &Map<String, Value>, parent: Option<usize>, depth: usize) -> Node {
    let number = |key: &str| object.get(key).and_then(Value::as_f64);
    let estimate = (|| {
        Some(Estimate {
            startup_cost: number("Startup Cost")?,
            total_cost: number("Total Cost")?,
            rows: number("Plan Rows")?,
            width: object.get("Plan Width")?.as_u64()?,
        })
    })();
    let loops = number("Actual Loops");
    let never_executed = loops == Some(0.0);
    let actual = loops.filter(|_| !never_executed).and_then(|loops| {
        Some(Actual {
            startup_ms: number("Actual Startup Time"),
            total_ms: number("Actual Total Time"),
            rows: number("Actual Rows")?,
            loops,
        })
    });
    let mut properties = lines(object);
    let buffers = buffers_line(object).map(|line| {
        let at = properties
            .iter()
            .position(|property| !FIRST.contains(&property.name.as_str()))
            .unwrap_or(properties.len());
        properties.insert(
            at,
            Property {
                name: "Buffers".to_owned(),
                value: line.clone(),
            },
        );
        Buffers::from_text(&line).unwrap_or_default()
    });
    Node {
        operation: operation(object),
        target: target(object),
        label: object
            .get("Subplan Name")
            .and_then(Value::as_str)
            .map(str::to_owned),
        estimate,
        actual,
        never_executed,
        buffers,
        properties,
        parent,
        depth,
        ..Node::default()
    }
}

fn text<'a>(object: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    object.get(key).and_then(Value::as_str)
}

/// The name the text gives the node: `HashAggregate` for a hashed
/// Aggregate, `Hash Left Join`, `Parallel Seq Scan`, `Index Scan Backward`.
fn operation(object: &Map<String, Value>) -> String {
    let node_type = text(object, "Node Type").unwrap_or("Unknown");
    let mut name = match node_type {
        "Aggregate" => match text(object, "Strategy") {
            Some("Sorted") => "GroupAggregate",
            Some("Hashed") => "HashAggregate",
            Some("Mixed") => "MixedAggregate",
            _ => "Aggregate",
        }
        .to_owned(),
        "SetOp" => match text(object, "Strategy") {
            Some("Hashed") => "HashSetOp",
            _ => "SetOp",
        }
        .to_owned(),
        "ModifyTable" => text(object, "Operation").unwrap_or(node_type).to_owned(),
        other => other.to_owned(),
    };
    if let Some(partial) = text(object, "Partial Mode").filter(|mode| *mode != "Simple") {
        name = format!("{partial} {name}");
    }
    if let Some(join) = text(object, "Join Type").filter(|join| *join != "Inner") {
        name = match name.strip_suffix(" Join") {
            Some(stem) => format!("{stem} {join} Join"),
            None => format!("{name} {join} Join"),
        };
    }
    if object.get("Parallel Aware") == Some(&Value::Bool(true)) {
        name = format!("Parallel {name}");
    }
    if object.get("Async Capable") == Some(&Value::Bool(true)) {
        name = format!("Async {name}");
    }
    if text(object, "Scan Direction") == Some("Backward") {
        name.push_str(" Backward");
    }
    name
}

/// "using orders_pkey on orders o", as the text writes what a node reads.
fn target(object: &Map<String, Value>) -> String {
    let index = text(object, "Index Name").map(|index| format!("using {index}"));
    let alias = text(object, "Alias");
    let named = text(object, "Relation Name")
        .or_else(|| text(object, "CTE Name"))
        .or_else(|| text(object, "Function Name"));
    let on = match (named, alias) {
        (Some(named), Some(alias)) if alias != named => Some(format!("on {named} {alias}")),
        (Some(named), _) => Some(format!("on {named}")),
        (None, Some(alias)) => Some(format!("on {alias}")),
        (None, None) => None,
    };
    [index, on].into_iter().flatten().collect::<Vec<_>>().join(" ")
}

/// The node's other keys as lines: those the text writes first in its
/// order, then the rest.
fn lines(object: &Map<String, Value>) -> Vec<Property> {
    let line = |name: &str, value: &Value| Property {
        name: name.to_owned(),
        value: shown(value),
    };
    let first = FIRST
        .iter()
        .filter_map(|name| Some(line(name, object.get(*name)?)));
    let rest = object
        .iter()
        .filter(|(name, _)| !READ.contains(&name.as_str()) && !FIRST.contains(&name.as_str()))
        .map(|(name, value)| line(name, value));
    first.chain(rest).collect()
}

/// A value as a line shows it: a list as its items with commas.
fn shown(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Array(items) => items.iter().map(shown).collect::<Vec<_>>().join(", "),
        other => other.to_string(),
    }
}

/// The text's `Buffers:` line: each group with the counts that are not 0.
fn buffers_line(object: &Map<String, Value>) -> Option<String> {
    let groups = [
        ("shared", ["Shared Hit Blocks", "Shared Read Blocks", "Shared Dirtied Blocks", "Shared Written Blocks"]),
        ("local", ["Local Hit Blocks", "Local Read Blocks", "Local Dirtied Blocks", "Local Written Blocks"]),
    ];
    let mut written: Vec<String> = Vec::new();
    for (group, keys) in groups {
        let counts = ["hit", "read", "dirtied", "written"].iter().zip(keys);
        let words: Vec<String> = counts
            .filter_map(|(word, key)| {
                let count = object.get(key)?.as_u64()?;
                (count > 0).then(|| format!("{word}={count}"))
            })
            .collect();
        if !words.is_empty() {
            written.push(format!("{group} {}", words.join(" ")));
        }
    }
    let temp: Vec<String> = [("read", "Temp Read Blocks"), ("written", "Temp Written Blocks")]
        .iter()
        .filter_map(|(word, key)| {
            let count = object.get(*key)?.as_u64()?;
            (count > 0).then(|| format!("{word}={count}"))
        })
        .collect();
    if !temp.is_empty() {
        written.push(format!("temp {}", temp.join(" ")));
    }
    (!written.is_empty()).then(|| written.join(", "))
}
```

Read it against the fixture. The text plan writes `Buffers:` after the filter lines, which is why `node` puts the built line after the `FIRST` lines. `a_json_plan_reads_as_the_text_plan_does` checks that order.

- [ ] **Step 5: Run the tests to see them pass**

Run: `~/.cargo/bin/cargo test -p tabletist-db --lib plan::`
Expected: PASS for all 11.

- [ ] **Step 6: Commit**

```bash
git add crates/tabletist-db/fixtures/plans/analyze.json crates/tabletist-db/src/plan
git commit -m "Read PostgreSQL's JSON plan into the same tree"
```

---

### Task 4: The measures: self time and cost, the hottest node, estimates far off, folds

**Files:**
- Modify: `crates/tabletist-db/src/plan.rs`

- [ ] **Step 1: Write the failing tests**

Add to `mod tests`:

```rust
    fn close(left: f64, right: f64) -> bool {
        (left - right).abs() < 0.001
    }

    #[test]
    fn each_node_has_its_own_time_less_its_childrens() {
        let plan = Plan::from_text(ANALYZE).unwrap();
        assert!(plan.timed);
        let own: Vec<f64> = plan.nodes.iter().map(|node| node.self_ms.unwrap()).collect();
        for (got, want) in own.iter().zip([3.014, 21.015, 64.013, 1187.304, 8.719, 0.141]) {
            assert!(close(*got, want), "{own:?}");
        }
        assert!(close(plan.total, 1284.206), "{}", plan.total);
        assert_eq!(plan.hottest, Some(3));
        assert!(close(plan.share(3), 1187.304 / 1284.206));
    }

    #[test]
    fn without_times_nodes_are_weighed_by_cost() {
        let plan = Plan::from_text(ESTIMATE).unwrap();
        assert!(!plan.timed);
        let own: Vec<f64> = plan.nodes.iter().map(|node| node.self_cost.unwrap()).collect();
        for (got, want) in own.iter().zip([8.14, 2.60, 7.87, 48183.0, 0.0, 9.0]) {
            assert!(close(*got, want), "{own:?}");
        }
        assert_eq!(plan.hottest, Some(3));
        assert!(close(plan.weight(3), 48183.0));
    }

    #[test]
    fn a_node_s_time_counts_its_loops_and_never_goes_below_zero() {
        let plan = Plan::from_text(SUBPLANS).unwrap();
        // Three loops of 36.207 ms, less a child that never ran.
        assert!(close(plan.nodes[2].self_ms.unwrap(), 108.621));
        // The workers' loops overlap the Gather's time: none of it left.
        assert_eq!(plan.nodes[0].self_ms, Some(0.0));
        assert_eq!(plan.nodes[3].self_ms, Some(0.0));
    }

    #[test]
    fn an_estimate_is_far_off_ten_times_either_way() {
        let plan = Plan::from_text(ANALYZE).unwrap();
        let hash_join = plan.misestimate(2).unwrap();
        assert!(close(hash_join, 18204.0 / 120.0), "{hash_join}");
        assert!(plan.far_off(2));
        assert!(close(plan.misestimate(0).unwrap(), 412.0 / 200.0));
        assert!(!plan.far_off(0));
        assert!(!plan.far_off(3));
        // No actual rows, nothing to compare.
        assert_eq!(Plan::from_text(ESTIMATE).unwrap().misestimate(2), None);
    }

    #[test]
    fn a_light_branch_with_nothing_marked_starts_folded() {
        for text in [ANALYZE, ESTIMATE] {
            let plan = Plan::from_text(text).unwrap();
            let folded: Vec<bool> = (0..plan.nodes.len()).map(|node| plan.starts_folded(node)).collect();
            // The root never, the branch with the hottest node not, a leaf
            // not: only the Hash, under 2% with nothing marked.
            assert_eq!(folded, [false, false, false, false, true, false], "{text}");
        }
        assert_eq!(Plan::from_text(ANALYZE).unwrap().descendants(4), 1);
        assert_eq!(Plan::from_text(ANALYZE).unwrap().descendants(0), 5);
    }

    #[test]
    fn a_node_s_summary_is_its_target_or_its_key() {
        let plan = Plan::from_text(ANALYZE).unwrap();
        let summaries: Vec<String> = (0..plan.nodes.len()).map(|node| plan.summary(node)).collect();
        assert_eq!(
            summaries,
            [
                "(count(*)) DESC",
                "by p.name",
                "c.publisher_id = p.id",
                "on book_covers c",
                "",
                "on publishers p",
            ]
        );
    }
```

- [ ] **Step 2: Run the tests to see them fail**

Run: `~/.cargo/bin/cargo test -p tabletist-db --lib plan::`
Expected: compile errors for `share`, `weight`, `misestimate`, `far_off`, `starts_folded`, `descendants` and `summary`.

- [ ] **Step 3: Write the measures**

In `plan.rs`, put two constants under the module's `mod` lines:

```rust
/// How far off an estimate must be, either way, to be marked.
pub const FAR_OFF: f64 = 10.0;

/// A branch under this share of the plan's weight starts folded.
const FOLD_BELOW: f64 = 0.02;
```

Replace the stub `measure` and add the methods to `impl Plan`:

```rust
    /// Works out the measures the fields above say `measure` sets.
    fn measure(mut self) -> Plan {
        let spent = |node: &Node| node.actual.and_then(Actual::spent_ms);
        let cost = |node: &Node| node.estimate.map(|estimate| estimate.total_cost);
        let measures: Vec<(Option<f64>, Option<f64>)> = self
            .nodes
            .iter()
            .map(|node| {
                let children = node.children.iter().map(|&child| &self.nodes[child]);
                let less = |own: Option<f64>, of: &dyn Fn(&Node) -> Option<f64>| {
                    let below: f64 = children.clone().filter_map(of).sum();
                    own.map(|own| (own - below).max(0.0))
                };
                let self_ms = if node.never_executed {
                    Some(0.0)
                } else {
                    less(spent(node), &spent)
                };
                (self_ms, less(cost(node), &cost))
            })
            .collect();
        for (node, (self_ms, self_cost)) in self.nodes.iter_mut().zip(measures) {
            node.self_ms = self_ms;
            node.self_cost = self_cost;
        }
        self.timed = self.nodes.iter().any(|node| spent(node).is_some());
        self.total = (0..self.nodes.len()).map(|node| self.weight(node)).sum();
        self.hottest = (0..self.nodes.len())
            .filter(|&node| self.weight(node) > 0.0)
            .max_by(|&left, &right| self.weight(left).total_cmp(&self.weight(right)));
        self
    }

    /// Whether the plan ran (`ANALYZE`): its rows are found, not guessed.
    pub fn analyzed(&self) -> bool {
        self.nodes
            .iter()
            .any(|node| node.actual.is_some() || node.never_executed)
    }

    /// What `node` is weighed by: its own time when the plan has times,
    /// else its own cost.
    pub fn weight(&self, node: usize) -> f64 {
        let node = &self.nodes[node];
        if self.timed { node.self_ms } else { node.self_cost }.unwrap_or(0.0)
    }

    /// `node`'s share of the plan's weight, 0 to 1.
    pub fn share(&self, node: usize) -> f64 {
        if self.total > 0.0 {
            self.weight(node) / self.total
        } else {
            0.0
        }
    }

    /// How many times off the row estimate was, either way: 151.7 for 120
    /// guessed and 18,204 found. Both per loop. `None` until a node ran.
    pub fn misestimate(&self, node: usize) -> Option<f64> {
        let node = &self.nodes[node];
        let (estimate, actual) = (node.estimate?, node.actual?);
        if actual.loops <= 0.0 {
            return None;
        }
        let (found, guessed) = (actual.rows.max(1.0), estimate.rows.max(1.0));
        Some((found / guessed).max(guessed / found))
    }

    /// Whether `node`'s estimate is marked: [`FAR_OFF`] times or more.
    pub fn far_off(&self, node: usize) -> bool {
        self.misestimate(node).is_some_and(|times| times >= FAR_OFF)
    }

    /// The nodes under `node`, at any depth.
    pub fn descendants(&self, node: usize) -> usize {
        self.nodes[node]
            .children
            .iter()
            .map(|&child| 1 + self.descendants(child))
            .sum()
    }

    /// Whether `node`'s branch starts folded: a branch, not the root,
    /// under [`FOLD_BELOW`] of the plan's weight all together, with no
    /// node in it marked (the hottest, or an estimate far off).
    pub fn starts_folded(&self, node: usize) -> bool {
        let first = &self.nodes[node];
        if first.parent.is_none() || first.children.is_empty() || self.total <= 0.0 {
            return false;
        }
        let mut branch = vec![node];
        let mut weight = 0.0;
        while let Some(at) = branch.pop() {
            if Some(at) == self.hottest || self.far_off(at) {
                return false;
            }
            weight += self.weight(at);
            branch.extend(&self.nodes[at].children);
        }
        weight / self.total < FOLD_BELOW
    }

    /// The words after a node's operation: what it reads, else its key or
    /// condition. Empty when it has none.
    pub fn summary(&self, node: usize) -> String {
        let node = &self.nodes[node];
        if !node.target.is_empty() {
            return node.target.clone();
        }
        let keys = ["Hash Cond", "Merge Cond", "Join Filter", "Index Cond", "Sort Key", "Group Key"];
        keys.iter()
            .find_map(|&name| {
                let value = node.property(name)?;
                Some(match name {
                    "Group Key" => format!("by {value}"),
                    _ => unwrapped(value).to_owned(),
                })
            })
            .unwrap_or_default()
    }
```

and, outside the `impl`:

```rust
/// `value` without one pair of parentheses round all of it:
/// `(c.publisher_id = p.id)`, but not `(count(*)) DESC`.
fn unwrapped(value: &str) -> &str {
    let Some(inner) = value.strip_prefix('(').and_then(|rest| rest.strip_suffix(')')) else {
        return value;
    };
    let mut depth = 0_i32;
    for character in inner.chars() {
        depth += match character {
            '(' => 1,
            ')' => -1,
            _ => 0,
        };
        if depth < 0 {
            return value;
        }
    }
    inner
}
```

- [ ] **Step 4: Run the tests to see them pass**

Run: `~/.cargo/bin/cargo test -p tabletist-db --lib plan::`
Expected: PASS for all 17.

- [ ] **Step 5: Commit**

```bash
git add crates/tabletist-db/src/plan.rs
git commit -m "Measure a plan: own time and cost, the hottest node, far-off estimates, folds"
```

---

### Task 5: A statement's rows read as a plan, against a real PostgreSQL

**Files:**
- Modify: `crates/tabletist-db/src/plan.rs`
- Modify: `crates/tabletist-db/tests/postgres.rs`

- [ ] **Step 1: Write the failing unit tests**

Add to `mod tests` in `plan.rs`:

```rust
    use crate::{ColumnMeta, Dialect, Value, ValueKind};

    fn plan_rows(text: &str) -> (Vec<ColumnMeta>, Vec<Vec<Value>>) {
        let column = ColumnMeta {
            name: "QUERY PLAN".to_owned(),
            type_name: "text".to_owned(),
            kind: ValueKind::Text,
        };
        let rows = text.lines().map(|line| vec![Value::Text(line.into())]).collect();
        (vec![column], rows)
    }

    #[test]
    fn rows_in_one_query_plan_column_are_a_plan() {
        let (columns, rows) = plan_rows(ANALYZE);
        let ResultPlan::Plan { plan, text } = read_result(Dialect::Postgres, &columns, &rows, false) else {
            panic!("no plan");
        };
        assert_eq!(plan.nodes.len(), 6);
        assert_eq!(text, ANALYZE.trim_end());
        // FORMAT JSON: one cell.
        let json = vec![vec![Value::Text(ANALYZE_JSON.into())]];
        let ResultPlan::Plan { plan, .. } = read_result(Dialect::Postgres, &columns, &json, false) else {
            panic!("no plan");
        };
        assert_eq!(plan.nodes.len(), 6);
    }

    #[test]
    fn a_cut_plan_and_other_rows_are_not_read() {
        let (columns, rows) = plan_rows(ANALYZE);
        assert_eq!(read_result(Dialect::Postgres, &columns, &rows, true), ResultPlan::Cut);
        let mut other = columns.clone();
        other[0].name = "plan".to_owned();
        assert_eq!(read_result(Dialect::Postgres, &other, &rows, false), ResultPlan::None);
        let two = [columns.clone(), columns.clone()].concat();
        assert_eq!(read_result(Dialect::Postgres, &two, &rows, false), ResultPlan::None);
        assert_eq!(read_result(Dialect::Postgres, &columns, &[], false), ResultPlan::None);
        let yaml = plan_rows("- Plan: \n    Node Type: \"Sort\"").1;
        assert_eq!(read_result(Dialect::Postgres, &columns, &yaml, false), ResultPlan::None);
        let null = vec![vec![Value::Null]];
        assert_eq!(read_result(Dialect::Postgres, &columns, &null, false), ResultPlan::None);
    }
```

- [ ] **Step 2: Run them to see them fail**

Run: `~/.cargo/bin/cargo test -p tabletist-db --lib plan::`
Expected: compile errors for `ResultPlan` and `read_result`.

- [ ] **Step 3: Write `read_result`**

In `plan.rs`, add `use crate::{ColumnMeta, Dialect, Value};` under the `mod` lines (the test module's own `use` stays), and:

```rust
/// What a statement's rows are to Results.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum ResultPlan {
    /// Not a plan: the grid shows them.
    #[default]
    None,
    /// A plan, and its text as PostgreSQL wrote it (the JSON as it came).
    Plan { plan: Plan, text: String },
    /// A text plan the row limit cut: the grid shows it, and says so.
    Cut,
}

/// Reads a statement's rows, from a database of `dialect`, as a plan.
/// PostgreSQL answers `EXPLAIN` in one column named `QUERY PLAN`: a row
/// per line of text, or one cell of JSON. Other engines' plans are not
/// read, even under a column of that name.
pub fn read_result(
    dialect: Dialect,
    columns: &[ColumnMeta],
    rows: &[Vec<Value>],
    truncated: bool,
) -> ResultPlan {
    match dialect {
        Dialect::Postgres => {}
        Dialect::MySql | Dialect::Sqlite | Dialect::BigQuery | Dialect::DuckDb => {
            return ResultPlan::None;
        }
    }
    let [column] = columns else {
        return ResultPlan::None;
    };
    if column.name != "QUERY PLAN" || rows.is_empty() {
        return ResultPlan::None;
    }
    if truncated {
        return ResultPlan::Cut;
    }
    let mut lines = Vec::with_capacity(rows.len());
    for row in rows {
        match row.first() {
            Some(Value::Text(line)) => lines.push(&**line),
            _ => return ResultPlan::None,
        }
    }
    let text = lines.join("\n");
    let plan = if text.trim_start().starts_with('[') {
        Plan::from_json(&text)
    } else {
        Plan::from_text(&text)
    };
    match plan {
        Some(plan) => ResultPlan::Plan { plan, text },
        None => ResultPlan::None,
    }
}
```

- [ ] **Step 4: Run the unit tests to see them pass**

Run: `~/.cargo/bin/cargo test -p tabletist-db --lib plan::`
Expected: PASS for all 19.

- [ ] **Step 5: Write the server test**

Add to `crates/tabletist-db/tests/postgres.rs`, after `a_writable_session_keeps_the_servers_default_and_a_script_still_runs_read_only`. It uses that file's `connect`, `run`, `StatementOutcome` and `Value` imports; add `use tabletist_db::plan::{ResultPlan, read_result};` to the file's imports:

```rust
#[tokio::test]
async fn a_typed_explain_reads_as_a_plan_in_text_and_in_json() {
    let Some(connection) = connect().await else {
        return;
    };
    let query = "SELECT bucket, count(*) FROM big GROUP BY bucket ORDER BY 2 DESC";
    for (options, analyzed) in [
        ("", false),
        ("(ANALYZE, BUFFERS) ", true),
        ("(ANALYZE, BUFFERS, FORMAT JSON) ", true),
        ("(ANALYZE, COSTS OFF, TIMING OFF) ", true),
    ] {
        let text = format!("EXPLAIN {options}{query}");
        let outcome = run(&connection, &text, 1000).await.unwrap();
        let StatementOutcome::Rows { columns, rows, truncated } = &outcome.results[0].outcome else {
            panic!("{text}: {:?}", outcome.results[0].outcome);
        };
        let ResultPlan::Plan { plan, .. } = read_result(tabletist_db::Dialect::Postgres, columns, rows, *truncated) else {
            panic!("{text}: no plan in {rows:?}");
        };
        assert_eq!(plan.analyzed(), analyzed, "{text}");
        assert_eq!(plan.nodes[0].parent, None, "{text}");
        assert!(plan.nodes.len() >= 2, "{text}: {:?}", plan.nodes);
        if analyzed {
            assert!(plan.execution_ms.is_some(), "{text}");
        }
        if options.contains("BUFFERS") {
            assert!(plan.nodes.iter().any(|node| node.buffers.is_some()), "{text}");
        }
    }
}
```

CI already lists `--test postgres` (`.github/workflows/ci.yml:152`), so the workflow needs no change.

- [ ] **Step 6: Run it against the test server when there is one**

Check: `ss -ltn | grep 55432`. If the test PostgreSQL is up, run:
`TABLETIST_TEST_PG_URL=postgres://postgres:postgres@localhost:55432/postgres ~/.cargo/bin/cargo test -p tabletist-db --test postgres a_typed_explain_reads`
(take the user, password and database from `compose.yaml`'s postgres service).
Expected: PASS. If the server is not up, the test prints "skipped". Say so in the task's report; CI runs it.

- [ ] **Step 7: Commit**

```bash
git add crates/tabletist-db/src/plan.rs crates/tabletist-db/tests/postgres.rs
git commit -m "Read a statement's QUERY PLAN rows as a plan"
```

---

### Task 6: The run's plan, the tab's plan view, and `Action::PlanKey`

**Files:**
- Create: `crates/tabletist-core/src/plan_view.rs`
- Modify: `crates/tabletist-core/src/lib.rs`
- Modify: `crates/tabletist-core/src/model.rs` (`SqlRun` at 6290, `SqlRun::new` at 6310, `SqlTab` at 6622, `finish_run` at 6803, `shown_rows` at 6905, the `Action` enum near `MoveStructureCursor` at 672)
- Modify: `src/app.rs` (the `Action` match near `MoveStructureCursor` at 2113)

- [ ] **Step 1: Write the failing tests for the view**

Create `crates/tabletist-core/src/plan_view.rs`, with the tests first:

```rust
//! What the plan view of a SQL editor tab shows: the tree or the raw
//! text, the node under the cursor, the branches folded or opened, and the
//! node whose details are open. Pure: keys and clicks come in as
//! [`PlanKey`]s.

use std::collections::BTreeSet;

use tabletist_db::plan::Plan;

/// What a key or a click asks of the plan view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanKey {
    Up,
    Down,
    First,
    Last,
    /// Opens a folded branch, else goes to its first child.
    Right,
    /// Folds an open branch, else goes to the parent.
    Left,
    /// Folds or opens the cursor's branch.
    Fold,
    /// Opens or closes the cursor's details.
    Details,
    Tree,
    Raw,
    /// A click on a node's line.
    At(usize),
    /// A click on a node's twisty: folds or opens it, the cursor on it.
    Twisty(usize),
}

/// The plan view's state. A run that finishes starts it again.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlanView {
    pub raw: bool,
    /// The node under the cursor.
    pub cursor: usize,
    /// Branches folded or opened against how they start.
    pub flipped: BTreeSet<usize>,
    /// The node whose details are open under it.
    pub details: Option<usize>,
}

impl PlanView {
    pub fn is_folded(&self, plan: &Plan, node: usize) -> bool {
        plan.starts_folded(node) != self.flipped.contains(&node)
    }

    /// The nodes the tree shows, in order: those under no folded branch.
    pub fn visible(&self, plan: &Plan) -> Vec<usize> {
        let mut shown = Vec::with_capacity(plan.nodes.len());
        let mut hidden_under: Option<usize> = None;
        for (index, node) in plan.nodes.iter().enumerate() {
            if let Some(depth) = hidden_under {
                if node.depth > depth {
                    continue;
                }
                hidden_under = None;
            }
            shown.push(index);
            if !node.children.is_empty() && self.is_folded(plan, index) {
                hidden_under = Some(node.depth);
            }
        }
        shown
    }

    pub fn apply(&mut self, plan: &Plan, key: PlanKey) {
        let shown = self.visible(plan);
        let (Some(&first), Some(&last)) = (shown.first(), shown.last()) else {
            return;
        };
        let at = shown.iter().position(|&node| node == self.cursor).unwrap_or(0);
        let node = plan.nodes.get(self.cursor);
        let branch = node.is_some_and(|node| !node.children.is_empty());
        match key {
            PlanKey::Up => self.cursor = shown[at.saturating_sub(1)],
            PlanKey::Down => self.cursor = shown.get(at + 1).copied().unwrap_or(last),
            PlanKey::First => self.cursor = first,
            PlanKey::Last => self.cursor = last,
            PlanKey::Right if branch && self.is_folded(plan, self.cursor) => self.flip(self.cursor),
            PlanKey::Right => {
                if let Some(&child) = node.and_then(|node| node.children.first()) {
                    self.cursor = child;
                }
            }
            PlanKey::Left if branch && !self.is_folded(plan, self.cursor) => self.flip(self.cursor),
            PlanKey::Left => {
                if let Some(parent) = node.and_then(|node| node.parent) {
                    self.cursor = parent;
                }
            }
            PlanKey::Fold if branch => self.flip(self.cursor),
            PlanKey::Fold => {}
            PlanKey::Details => {
                self.details = (self.details != Some(self.cursor)).then_some(self.cursor);
            }
            PlanKey::Tree => self.raw = false,
            PlanKey::Raw => self.raw = true,
            PlanKey::At(node) if node < plan.nodes.len() => self.cursor = node,
            PlanKey::Twisty(node)
                if plan.nodes.get(node).is_some_and(|node| !node.children.is_empty()) =>
            {
                self.cursor = node;
                self.flip(node);
            }
            PlanKey::At(_) | PlanKey::Twisty(_) => {}
        }
    }

    fn flip(&mut self, node: usize) {
        if !self.flipped.remove(&node) {
            self.flipped.insert(node);
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const ANALYZE: &str = include_str!("../../tabletist-db/fixtures/plans/analyze.txt");

    fn plan() -> Plan {
        Plan::from_text(ANALYZE).unwrap()
    }

    #[test]
    fn a_light_branch_starts_folded_and_its_children_are_hidden() {
        let view = PlanView::default();
        assert_eq!(view.visible(&plan()), [0, 1, 2, 3, 4]);
        assert!(view.is_folded(&plan(), 4));
    }

    #[test]
    fn the_arrows_walk_the_lines_shown() {
        let plan = plan();
        let mut view = PlanView::default();
        view.apply(&plan, PlanKey::Up);
        assert_eq!(view.cursor, 0);
        for _ in 0..10 {
            view.apply(&plan, PlanKey::Down);
        }
        assert_eq!(view.cursor, 4, "the folded Hash's child is not shown");
        view.apply(&plan, PlanKey::First);
        assert_eq!(view.cursor, 0);
        view.apply(&plan, PlanKey::Last);
        assert_eq!(view.cursor, 4);
    }

    #[test]
    fn right_opens_then_goes_in_and_left_folds_then_goes_up() {
        let plan = plan();
        let mut view = PlanView {
            cursor: 4,
            ..PlanView::default()
        };
        view.apply(&plan, PlanKey::Right);
        assert!(!view.is_folded(&plan, 4));
        assert_eq!(view.visible(&plan), [0, 1, 2, 3, 4, 5]);
        view.apply(&plan, PlanKey::Right);
        assert_eq!(view.cursor, 5);
        view.apply(&plan, PlanKey::Left);
        assert_eq!(view.cursor, 4, "a leaf goes up");
        view.apply(&plan, PlanKey::Left);
        assert!(view.is_folded(&plan, 4));
        view.apply(&plan, PlanKey::Left);
        assert_eq!(view.cursor, 2);
        view.apply(&plan, PlanKey::Fold);
        assert_eq!(view.visible(&plan), [0, 1, 2]);
    }

    #[test]
    fn enter_opens_and_closes_the_cursor_s_details() {
        let plan = plan();
        let mut view = PlanView {
            cursor: 3,
            ..PlanView::default()
        };
        view.apply(&plan, PlanKey::Details);
        assert_eq!(view.details, Some(3));
        view.apply(&plan, PlanKey::Details);
        assert_eq!(view.details, None);
    }

    #[test]
    fn clicks_move_the_cursor_and_fold() {
        let plan = plan();
        let mut view = PlanView::default();
        view.apply(&plan, PlanKey::At(3));
        assert_eq!(view.cursor, 3);
        view.apply(&plan, PlanKey::Twisty(4));
        assert_eq!(view.cursor, 4);
        assert!(!view.is_folded(&plan, 4));
        view.apply(&plan, PlanKey::Twisty(3));
        assert_eq!(view.cursor, 4, "a leaf has no twisty");
        view.apply(&plan, PlanKey::At(99));
        assert_eq!(view.cursor, 4);
        view.apply(&plan, PlanKey::Raw);
        assert!(view.raw);
        view.apply(&plan, PlanKey::Tree);
        assert!(!view.raw);
    }
}
```

In `crates/tabletist-core/src/lib.rs`, add `pub mod plan_view;` in its alphabetical place among the `pub mod` lines.

- [ ] **Step 2: Run the tests**

Run: `~/.cargo/bin/cargo test -p tabletist-core --lib plan_view::`
Expected: PASS, 5 tests. The view is written with its tests. Check that each test fails when its arm of `apply` is broken on purpose, then put the arm back.

- [ ] **Step 3: Write the failing model test**

Add to the tests of `crates/tabletist-core/src/model.rs`, next to other `SqlTab` run tests (search `fn finish_run` uses in its `mod tests`). Use the helpers those tests use to start and finish a run, and these assertions:

```rust
    #[test]
    fn a_finished_run_reads_its_shown_result_as_a_plan_once() {
        let mut sql = SqlTab::new(TabId(1), 1);
        let request = RequestId(7);
        sql.start_run(request, "EXPLAIN SELECT 1");
        sql.plan_view.raw = true;
        sql.plan_view.cursor = 3;
        let text = include_str!("../../tabletist-db/fixtures/plans/estimate.txt");
        let column = tabletist_db::ColumnMeta {
            name: "QUERY PLAN".to_owned(),
            type_name: "text".to_owned(),
            kind: tabletist_db::ValueKind::Text,
        };
        let rows = text.lines().map(|line| vec![tabletist_db::Value::Text(line.into())]).collect();
        let outcome = crate::fixtures::script_outcome(vec![tabletist_db::StatementOutcome::Rows {
            columns: vec![column],
            rows,
            truncated: false,
        }]);
        assert!(sql.finish_run(request, Ok(outcome), None, tabletist_db::Dialect::Postgres));
        let (plan, shown) = sql.shown_plan().unwrap();
        assert_eq!(plan.nodes.len(), 6);
        assert_eq!(shown, text.trim_end());
        assert!(!sql.plan_cut());
        assert_eq!(sql.plan_view, crate::plan_view::PlanView::default());
    }
```

If `SqlTab::new` or `start_run` takes other arguments, copy the calls from the nearest existing run test; the assertions stay.

- [ ] **Step 4: Run it to see it fail**

Run: `~/.cargo/bin/cargo test -p tabletist-core --lib a_finished_run_reads`
Expected: compile errors for `plan_view`, `shown_plan` and `plan_cut`.

- [ ] **Step 5: Add the plan to the run and the view to the tab**

In `SqlRun` (model.rs:6290), after `pub on: Option<RanOn>,`:

```rust
    /// The shown result (the last that returned rows) read as a plan,
    /// once, since views ask every frame.
    pub plan: tabletist_db::plan::ResultPlan,
```

`SqlRun::new` takes the run's `dialect: tabletist_db::Dialect` as its last argument: only a PostgreSQL result is read as a plan. In `SqlRun::new`, before `Self {`:

```rust
        let plan = outcome
            .results
            .iter()
            .rev()
            .find_map(|result| match &result.outcome {
                tabletist_db::StatementOutcome::Rows {
                    columns,
                    rows,
                    truncated,
                } => Some(tabletist_db::plan::read_result(dialect, columns, rows, *truncated)),
                _ => None,
            })
            .unwrap_or_default();
```

and add `plan,` to the fields. If other code builds `SqlRun { … }` by its fields, add `plan: Default::default()` there; the compiler lists them.

In `SqlTab` (6622), after `pub pane: ResultPane,`:

```rust
    /// The plan view of the last run's plan, when its shown result is one.
    pub plan_view: crate::plan_view::PlanView,
```

Initialise it with `PlanView::default()` wherever `SqlTab` is built (its constructor; the compiler lists the rest).

`finish_run` (6803) takes the run's dialect too, as its last argument (`dialect: tabletist_db::Dialect`), and hands it to `SqlRun::new(ran, outcome, cancel, dialect)`. The app's call (app.rs:5937) passes the `dialect` it already has there (`workspace.driver.dialect()`); `fixtures.rs` and the model's tests pass `tabletist_db::Dialect::Postgres`. After `let in_flight = self.in_flight.take();`:

```rust
        self.plan_view = crate::plan_view::PlanView::default();
```

After `shown_rows` (6905), add:

```rust
    /// The shown result as a plan, with its text as PostgreSQL wrote it.
    pub fn shown_plan(&self) -> Option<(&tabletist_db::plan::Plan, &str)> {
        match &self.last_run()?.plan {
            tabletist_db::plan::ResultPlan::Plan { plan, text } => Some((plan, text)),
            _ => None,
        }
    }

    /// Whether the shown result is a text plan the row limit cut.
    pub fn plan_cut(&self) -> bool {
        self.last_run()
            .is_some_and(|run| run.plan == tabletist_db::plan::ResultPlan::Cut)
    }
```

In the `Action` enum, after `MoveStructureCursor { … },`:

```rust
    /// A key or a click in the plan view of a SQL editor tab.
    PlanKey {
        tab: ConnTabId,
        id: TabId,
        key: crate::plan_view::PlanKey,
    },
```

- [ ] **Step 6: Handle the action**

In `src/app.rs`, in the `Action` match after the `MoveStructureCursor` arm (2113):

```rust
            Action::PlanKey { tab, id, key } => {
                if let Some(sql) = self.sql_tab_mut(tab, id)
                    && let Some(run) = sql.run.value.as_ref()
                    && let tabletist_db::plan::ResultPlan::Plan { plan, .. } = &run.plan
                {
                    sql.plan_view.apply(plan, key);
                }
            }
```

`sql.run` and `sql.plan_view` are separate fields, so the borrows do not clash.

- [ ] **Step 7: Run the tests to see them pass**

Run: `~/.cargo/bin/cargo test -p tabletist-core --lib a_finished_run_reads`
Then: `~/.cargo/bin/cargo test -p tabletist-core --lib plan_view::`
Then: `~/.cargo/bin/cargo build`
Expected: PASS, and the app builds.

- [ ] **Step 8: Commit**

```bash
git add crates/tabletist-core/src/plan_view.rs crates/tabletist-core/src/lib.rs crates/tabletist-core/src/model.rs src/app.rs
git commit -m "Keep a run's plan and its view on the SQL editor tab"
```

---

### Task 7: The plan's commands and keys

**Files:**
- Modify: `crates/tabletist-core/src/keymap.rs`:
  - the `When` enum at 202, beside `Structure` at 272;
  - the `Command` enum near `MoveInStructure`;
  - the command info at 1231;
  - the bindings beside `MoveInStructure` at 2513;
  - its tests' list of titles at 5404 and `chords_as_written` near 5617.

- [ ] **Step 1: Write the failing test**

Add to the keymap's tests, after the assertions at 5617–5665 (in the same test or a new one using the same `mac`, `omarchy` and `windows` closures):

```rust
    #[test]
    fn a_plan_s_keys_are_written_as_the_boards_have_them() {
        let keymap = Keymap::default();
        let mac = |command| keymap.label(Layout::Mac, command);
        let omarchy = |command| keymap.label(Layout::Omarchy, command);
        let windows = |command| keymap.label(Layout::Windows, command);
        assert_eq!(mac(Command::ShowPlanTree), "⌃⌘1");
        assert_eq!(mac(Command::ShowPlanRaw), "⌃⌘2");
        assert_eq!(windows(Command::ShowPlanTree), "Alt+1");
        assert_eq!(windows(Command::ShowPlanRaw), "Alt+2");
        assert_eq!(omarchy(Command::ShowPlanTree), "t");
        assert_eq!(omarchy(Command::ShowPlanRaw), "r");
        assert_eq!(mac(Command::CopyPlan), "⌘C");
        assert_eq!(omarchy(Command::CopyPlan), "yy");
        assert_eq!(omarchy(Command::MoveInPlan), "j/k");
        assert_eq!(omarchy(Command::StepInPlan), "h/l");
        assert_eq!(omarchy(Command::FoldPlanNode), "za");
        assert_eq!(mac(Command::OpenPlanDetails), "↩");
    }
```

Check the shown forms (`"⌃⌘1"`, `"Alt+1"`, `"↩"`) against the existing assertions for `ShowRows` and `OpenInspector`. If those write them differently, use their form.

- [ ] **Step 2: Run it to see it fail**

Run: `~/.cargo/bin/cargo test -p tabletist-core --lib keymap::`
Expected: compile errors for the new commands.

- [ ] **Step 3: Add the conditions, commands and bindings**

In `When`, after `Structure,`:

```rust
    /// A plan shows in Results, as its tree or its text: its keys come
    /// before the rows'.
    Plan,
    /// A plan's tree shows in Results and has the keys.
    PlanTree,
```

In `Command`, after `MoveInStructure = "move_in_structure",` (keep the enum's naming):

```rust
    MoveInPlan = "move_in_plan",
    StepInPlan = "step_in_plan",
    FoldPlanNode = "fold_plan_node",
    OpenPlanDetails = "open_plan_details",
    ShowPlanTree = "show_plan_tree",
    ShowPlanRaw = "show_plan_raw",
    CopyPlan = "copy_plan",
```

In the info match, beside `C::MoveInStructure` (1231), in the categories their neighbours use:

```rust
            C::MoveInPlan => info(msgid("Move in a plan"), "", Editing),
            C::StepInPlan => info(msgid("Fold, or go in or up, in a plan"), "", Editing),
            C::FoldPlanNode => info(msgid("Fold the plan's branch"), "", Editing),
            C::OpenPlanDetails => info(msgid("Open a plan node's details"), "", Editing),
            C::ShowPlanTree => info(msgid("Show the plan as a tree"), "", Navigation),
            C::ShowPlanRaw => info(msgid("Show the plan's text"), "", Navigation),
            C::CopyPlan => info(msgid("Copy the plan"), "", Editing),
```

In the bindings, after the Structure view's block (after 2554). Copy the `.any()` and `.windows(…)` form from `C::ShowRows` at 2559 for the two view keys:

```rust
        // A plan in Results, which shows its tree or its text in the
        // rows' place. The tree's keys are the JSON tree's and the
        // Structure view's, on commands of its own.
        bind(
            C::MoveInPlan,
            RESULTS,
            keys(&[k("up"), k("down")]),
            keys(&[k("j"), k("k"), k("up"), k("down"), k("gg"), k("G")]).shown("j/k"),
        )
        .when(When::PlanTree),
        bind(
            C::StepInPlan,
            RESULTS,
            keys(&[k("left"), k("right")]),
            keys(&[k("h"), k("l"), k("left"), k("right")]).shown("h/l"),
        )
        .when(When::PlanTree),
        bind(C::FoldPlanNode, RESULTS, NONE, keys(&[k("za")])).when(When::PlanTree),
        bind(C::OpenPlanDetails, RESULTS, keys(&[k("enter")]), keys(&[k("enter")]))
            .when(When::PlanTree),
        bind(
            C::ShowPlanTree,
            RESULTS,
            keys(&[k("ctrl+cmd+1")]).any(),
            keys(&[k("t")]),
        )
        .windows(keys(&[k("alt+1")]).any())
        .when(When::Plan),
        bind(
            C::ShowPlanRaw,
            RESULTS,
            keys(&[k("ctrl+cmd+2")]).any(),
            keys(&[k("r")]),
        )
        .windows(keys(&[k("alt+2")]).any())
        .when(When::Plan),
        bind(C::CopyPlan, RESULTS, keys(&[k("cmd+c")]), keys(&[k("yy")])).when(When::Plan),
```

Add the seven titles to the test list at 5404, in the order the test expects (it reads the info table's order; put them where `MoveInStructure`'s neighbours are).

- [ ] **Step 4: Run the keymap's tests**

Run: `~/.cargo/bin/cargo test -p tabletist-core --lib keymap::`
Expected: PASS. If a conflict test fails on `cmd+c`, `enter`, `t` or `r` in Results, read its message. A `When` binding over an `Always` one is the Structure view's pattern (`MoveInStructure` over the grid's moves), and the conflict check allows it. If it does not, add `When::Plan` / `When::PlanTree` where that test lists the conditions it treats as exclusive. Look for `When::Structure` in the test module.

- [ ] **Step 5: Commit**

```bash
git add crates/tabletist-core/src/keymap.rs
git commit -m "Bind the plan view's keys"
```

---

### Task 8: The plan view drawn: the tree, the summary, the details, the raw text

**Files:**
- Create: `src/ui/plan_view.rs`
- Create: `src/ui/plan_view_tests.rs`
- Modify: `src/ui/mod.rs`
- Modify: `src/ui/sql_results.rs`:
  - `results` at 2081, after the `let … else` that ends at 2138;
  - `head` at 340;
  - `header` at 445;
  - `bar_buttons` at 484;
  - the strip's words at 2293.

- [ ] **Step 1: Write the failing UI tests**

Create `src/ui/plan_view_tests.rs`:

```rust
//! The plan view in Results: a typed EXPLAIN's plan as a tree.

use egui::accesskit::Role;
use egui::{Key, Modifiers};
use tabletist_db::{ColumnMeta, StatementOutcome, Value, ValueKind};

use crate::model::{Action, ConnTabId, SqlTab};
use crate::plan_view::PlanKey;
use crate::testing::{Harness, labels, node, script_outcome};
use crate::theme::Look;

const ANALYZE: &str = include_str!("../../crates/tabletist-db/fixtures/plans/analyze.txt");
const ESTIMATE: &str = include_str!("../../crates/tabletist-db/fixtures/plans/estimate.txt");

fn plan_rows(text: &str, truncated: bool) -> StatementOutcome {
    StatementOutcome::Rows {
        columns: vec![ColumnMeta {
            name: "QUERY PLAN".to_owned(),
            type_name: "text".to_owned(),
            kind: ValueKind::Text,
        }],
        rows: text.lines().map(|line| vec![Value::Text(line.into())]).collect(),
        truncated,
    }
}

/// A SQL editor in `look` that ran a typed EXPLAIN and got `plan`, with
/// Results holding the keys.
fn ran(look: Look, plan: StatementOutcome) -> (Harness, ConnTabId) {
    let mut harness = Harness::new();
    harness.set_look(look);
    let tab = harness.connect_fake();
    harness.press(Key::T, Modifiers::COMMAND);
    harness.frame(vec![egui::Event::Paste("EXPLAIN ANALYZE SELECT 1".into())]);
    harness.settle();
    harness.press(Key::Enter, Modifiers::COMMAND);
    harness.answer_sql(Ok(script_outcome(vec![plan])), None);
    harness.app.apply(Action::GridKeys(tab));
    harness.settle();
    (harness, tab)
}

fn sql(harness: &Harness, tab: ConnTabId) -> &SqlTab {
    harness.app.workspace(tab).unwrap().active_sql_tab().unwrap()
}

/// Whether `text` is drawn: painted as one run of text, or a label node.
fn shows(harness: &mut Harness, text: &str) -> bool {
    let tree = harness.settle();
    let painted = harness.painted.iter().any(|(painted, _)| painted == text);
    painted || node(&tree, text, Role::Label).is_some()
}

/// Types `text` as the terminal look's letters, one frame for each.
fn type_text(harness: &mut Harness, text: &str) {
    for character in text.chars() {
        harness.frame(vec![egui::Event::Text(character.to_string())]);
    }
    harness.settle();
}

#[test]
fn a_plan_draws_as_a_tree_in_place_of_the_grid() {
    for look in Look::ALL {
        let (mut harness, _tab) = ran(look.clone(), plan_rows(ANALYZE, false));
        let said = |text: &str| if look.terminal { text.to_lowercase() } else { text.to_owned() };
        for text in [
            "Seq Scan".to_owned(),
            "on book_covers c".to_owned(),
            "Hash Join".to_owned(),
            said("Plan · Statement at line 1 · 14 ms"),
            "92% of time".to_owned(),
            "152× off".to_owned(),
            "1,187 ms".to_owned(),
            said("1 fast operation inside"),
        ] {
            assert!(shows(&mut harness, &text), "{text} in {}: {:?}", look.name, labels(&harness.settle()));
        }
        // The folded Hash's child is not drawn; no grid row is.
        assert!(!shows(&mut harness, "on publishers p"), "{}", look.name);
        assert!(!shows(&mut harness, "Row 1"), "{}", look.name);
    }
}

#[test]
fn a_plain_explain_is_weighed_by_cost() {
    for look in Look::ALL {
        let (mut harness, _tab) = ran(look.clone(), plan_rows(ESTIMATE, false));
        let said = |text: &str| if look.terminal { text.to_lowercase() } else { text.to_owned() };
        for text in [
            said("Total cost"),
            said("Estimates only: nothing ran."),
            "99.9% of cost".to_owned(),
            said("1 cheap operation inside"),
        ] {
            assert!(shows(&mut harness, &text), "{text} in {}", look.name);
        }
    }
}

#[test]
fn the_keys_walk_fold_and_open_the_tree() {
    let (mut harness, tab) = ran(Look::macos(), plan_rows(ANALYZE, false));
    for _ in 0..4 {
        harness.press(Key::ArrowDown, Modifiers::NONE);
    }
    assert_eq!(sql(&harness, tab).plan_view.cursor, 4);
    harness.press(Key::ArrowRight, Modifiers::NONE);
    assert!(shows(&mut harness, "on publishers p"), "→ opens the Hash");
    harness.press(Key::ArrowLeft, Modifiers::NONE);
    assert!(!shows(&mut harness, "on publishers p"), "← folds it");
    harness.press(Key::ArrowUp, Modifiers::NONE);
    harness.press(Key::Enter, Modifiers::NONE);
    assert_eq!(sql(&harness, tab).plan_view.details, Some(3));
    assert!(shows(&mut harness, "Rows Removed by Filter"));
}

#[test]
fn the_omarchy_letters_walk_the_tree() {
    let (mut harness, tab) = ran(Look::omarchy(), plan_rows(ANALYZE, false));
    type_text(&mut harness, "G");
    assert_eq!(sql(&harness, tab).plan_view.cursor, 4);
    type_text(&mut harness, "l");
    assert!(shows(&mut harness, "on publishers p"));
    type_text(&mut harness, "gg");
    assert_eq!(sql(&harness, tab).plan_view.cursor, 0);
    type_text(&mut harness, "jjj");
    assert_eq!(sql(&harness, tab).plan_view.cursor, 3);
    type_text(&mut harness, "r");
    assert!(sql(&harness, tab).plan_view.raw);
    type_text(&mut harness, "t");
    assert!(!sql(&harness, tab).plan_view.raw);
}

#[test]
fn raw_shows_postgres_s_text_and_copy_takes_all_of_it() {
    for look in Look::ALL {
        let (mut harness, tab) = ran(look.clone(), plan_rows(ANALYZE, false));
        let id = sql(&harness, tab).id;
        harness.app.apply(Action::PlanKey { tab, id, key: PlanKey::Raw });
        harness.settle();
        let drawn = harness.painted.iter().any(|(painted, _)| painted.contains("Planning Time: 3.104 ms"));
        assert!(drawn, "{}", look.name);
        harness.copied = None;
        if look.terminal {
            type_text(&mut harness, "yy");
        } else {
            // ⌘C comes as the window's copy event.
            harness.copy(false);
        }
        assert_eq!(harness.copied.as_deref(), Some(ANALYZE.trim_end()), "{}", look.name);
    }
}

#[test]
fn a_cut_plan_shows_its_rows_and_says_why() {
    let (mut harness, _tab) = ran(Look::macos(), plan_rows(ANALYZE, true));
    assert!(shows(&mut harness, "Row 1"));
    assert!(harness.has("Plan cut at 22 lines. Show all reads it as a tree."), "{:?}", labels(&harness.settle()));
}
```

Check the helpers against `src/testing.rs`:
- `harness.copy(shift)` (247) sends the window's copy event, as ⌘C arrives;
- `harness.has` (431) matches a label exactly;
- `harness.painted` holds each run of painted text;
- `Look::macos()` and `Look::omarchy()` (`theme.rs`:504).

If `label_tests.rs` types the terminal look's letters in another way than `type_text` (search it for `Event::Text`), use its way. Register the file in `src/ui/mod.rs` next to the other `_tests` modules:

```rust
#[cfg(test)]
mod plan_view_tests;
```

and add `pub mod plan_view;` with the other view modules.

- [ ] **Step 2: Run them to see them fail**

Run: `~/.cargo/bin/cargo test --lib plan_view_tests`
Expected: FAIL. `plan_view` does not exist yet; after Step 3 the asserts fail until Steps 4–6 are done.

- [ ] **Step 3: Write the view**

Create `src/ui/plan_view.rs`:

```rust
//! A plan in Results: PostgreSQL's `EXPLAIN` as a tree of its operations,
//! each with its own time (or cost), the node that takes most of it and
//! the estimates far off marked, branches folding; or its text as
//! PostgreSQL wrote it.

use egui::{Color32, CornerRadius, Rect, Sense, Ui, pos2, vec2};
use tabletist_db::plan::Plan;

use crate::i18n::{Locale, Msgid, fill, gettext, msgid, ngettext, numbers};
use crate::keymap::Command;
use crate::model::{Action, ConnTabId, TabId};
use crate::plan_view::{PlanKey, PlanView};
use crate::theme::{Look, Palette};
use crate::typography::{Text, TextRole};
use crate::ui::widgets;

/// The plan to draw and where it belongs.
pub struct Shown<'a> {
    pub tab: ConnTabId,
    pub id: TabId,
    pub plan: &'a Plan,
    pub text: &'a str,
    pub view: &'a PlanView,
}

/// How to draw it.
#[derive(Clone, Copy)]
pub struct Paint<'a> {
    pub look: &'a Look,
    pub palette: &'a Palette,
    pub locale: Locale,
}

impl Paint<'_> {
    /// The terminal look writes its words in lower case.
    fn said(&self, text: impl Into<String>) -> String {
        let text = text.into();
        if self.look.terminal { text.to_lowercase() } else { text }
    }

    fn body(&self) -> TextRole {
        widgets::body(self.look)
    }

    fn secondary(&self) -> TextRole {
        widgets::secondary(self.look)
    }

    fn strong(&self) -> TextRole {
        TextRole::pick(self.look, TextRole::UiBodyStrong, TextRole::OBody)
    }

    fn mono(&self) -> TextRole {
        TextRole::pick(self.look, TextRole::Code, TextRole::OBody)
    }

    fn text(&self, role: TextRole, text: &str, color: Color32) -> Text {
        Text::one(self.look, role, text, color)
    }
}

/// The heights of the view's parts: (summary, header, line, footer).
fn heights(look: &Look) -> (f32, f32, f32, f32) {
    if look.terminal {
        (36.0, 28.0, 28.0, 26.0)
    } else {
        (56.0, 30.0, 36.0, 32.0)
    }
}

/// The widths of the number columns: (value, bar, rows, estimate).
fn columns(look: &Look) -> (f32, f32, f32, f32) {
    if look.terminal {
        (100.0, 140.0, 90.0, 90.0)
    } else {
        (84.0, 120.0, 72.0, 72.0)
    }
}

pub fn show(ui: &mut Ui, rect: Rect, shown: &Shown<'_>, paint: Paint<'_>, actions: &mut Vec<Action>) {
    if shown.view.raw {
        raw(ui, rect, shown, paint);
    } else {
        tree(ui, rect, shown, paint, actions);
    }
}

/// Milliseconds as the view writes them: 1,187 ms, 8.7 ms, 0.14 ms.
pub fn ms(locale: Locale, value: f64) -> String {
    format!("{} ms", decimal(locale, value))
}

/// 1,187; 8.7; 0.14; 0.
fn decimal(locale: Locale, value: f64) -> String {
    let text = if value >= 10.0 {
        format!("{value:.0}")
    } else if value >= 1.0 {
        let text = format!("{value:.1}");
        text.strip_suffix(".0").map(str::to_owned).unwrap_or(text)
    } else if value > 0.0 {
        format!("{value:.2}")
    } else {
        "0".to_owned()
    };
    numbers::group_number(locale, &text).into_owned()
}

/// 92%, 99.9%, 0.7%.
fn percent(share: f64) -> String {
    let value = share * 100.0;
    if (1.0..99.0).contains(&value) {
        format!("{value:.0}%")
    } else {
        let text = format!("{value:.1}");
        format!("{}%", text.strip_suffix(".0").unwrap_or(&text))
    }
}

fn rows_text(locale: Locale, rows: f64) -> String {
    numbers::number(locale, rows.round().max(0.0) as u64)
}

fn summary(ui: &mut Ui, rect: Rect, plan: &Plan, paint: Paint<'_>) {
    let Paint { look, palette, locale } = paint;
    ui.painter().rect_filled(rect, CornerRadius::ZERO, palette.panel);
    widgets::hline(ui, rect.x_range(), rect.bottom() - 0.5, palette.outline);
    let root = &plan.nodes[0];
    let mut stats: Vec<(String, String)> = Vec::new();
    if plan.analyzed() {
        if let Some(execution) = plan.execution_ms.or_else(|| root.actual.and_then(|a| a.total_ms)) {
            stats.push((gettext(locale, "Execution").to_string(), ms(locale, execution)));
        }
        if let Some(planning) = plan.planning_ms {
            stats.push((gettext(locale, "Planning").to_string(), ms(locale, planning)));
        }
        if let Some(actual) = root.actual {
            stats.push((gettext(locale, "Rows returned").to_string(), rows_text(locale, actual.rows * actual.loops)));
        }
        if let Some(buffers) = root.buffers {
            let all = buffers.shared_hit + buffers.shared_read;
            let disk = if all > 0 { buffers.shared_read as f64 / all as f64 } else { 0.0 };
            let from_disk = fill(&gettext(locale, "{percent} from disk"), &[("{percent}", &percent(disk))]);
            stats.push((gettext(locale, "Buffers").to_string(), format!("{} · {from_disk}", numbers::number(locale, all))));
        }
    } else if let Some(estimate) = root.estimate {
        stats.push((gettext(locale, "Total cost").to_string(), decimal(locale, estimate.total_cost)));
        stats.push((gettext(locale, "Estimated rows").to_string(), rows_text(locale, estimate.rows)));
    }
    let side = if look.terminal { 16.0 } else { 16.0 };
    let mut x = rect.left() + side;
    let center = rect.center().y;
    for (label, value) in &stats {
        if look.terminal {
            x += widgets::paint_text(ui, x, center, paint.text(paint.secondary(), &paint.said(label.as_str()), palette.secondary)) + 6.0;
            x += widgets::paint_text(ui, x, center, paint.text(paint.strong(), value, palette.text)) + 24.0;
        } else {
            widgets::paint_text(ui, x, center - 9.0, paint.text(paint.secondary(), label, palette.secondary));
            let width = widgets::paint_text(ui, x, center + 9.0, paint.text(paint.strong(), value, palette.text));
            let label_width = paint.secondary().width(ui.ctx(), look.faces, label);
            x += width.max(label_width) + 32.0;
        }
    }
    if !plan.analyzed() {
        let note = gettext(locale, "Estimates only: nothing ran.").to_string();
        x += widgets::paint_text(ui, x, center, paint.text(paint.secondary(), &paint.said(note), palette.secondary)) + 24.0;
    }
    // Where the time (or the cost) goes: each node a part of one bar, the
    // heaviest first.
    let label = if plan.timed { gettext(locale, "Where the time goes") } else { gettext(locale, "Where the cost goes") };
    x += widgets::paint_text(ui, x, center, paint.text(paint.secondary(), &paint.said(label.to_string()), palette.secondary)) + 12.0;
    let bar = Rect::from_min_max(pos2(x, center - 5.0), pos2(rect.right() - side, center + 5.0));
    if bar.width() <= 0.0 {
        return;
    }
    ui.painter().rect_filled(bar, CornerRadius::same(if look.terminal { 0 } else { 5 }), palette.outline);
    let mut order: Vec<usize> = (0..plan.nodes.len()).filter(|&node| plan.weight(node) > 0.0).collect();
    order.sort_by(|&left, &right| plan.weight(right).total_cmp(&plan.weight(left)));
    let mut left = bar.left();
    for node in order {
        let width = (plan.share(node) as f32) * bar.width();
        let color = mark_color(plan, node, palette);
        let part = Rect::from_min_max(pos2(left, bar.top()), pos2((left + width).min(bar.right()), bar.bottom()));
        ui.painter().rect_filled(part, CornerRadius::ZERO, color);
        left += width;
    }
}

/// A node's colour on the bars: the hottest red, a far-off estimate
/// yellow, the rest faint.
fn mark_color(plan: &Plan, node: usize, palette: &Palette) -> Color32 {
    if plan.hottest == Some(node) {
        palette.danger
    } else if plan.far_off(node) {
        palette.warning
    } else {
        palette.faint
    }
}

fn tree(ui: &mut Ui, rect: Rect, shown: &Shown<'_>, paint: Paint<'_>, actions: &mut Vec<Action>) {
    let Paint { look, palette, locale } = paint;
    let Shown { tab, id, plan, view, .. } = *shown;
    let (summary_height, header_height, line_height, footer_height) = heights(look);
    let (value_width, bar_width, rows_width, estimate_width) = columns(look);
    let side = 16.0;
    summary(ui, Rect::from_min_size(rect.min, vec2(rect.width(), summary_height)), plan, paint);
    // The header.
    let header = Rect::from_min_size(pos2(rect.left(), rect.top() + summary_height), vec2(rect.width(), header_height));
    let right = header.right() - side;
    let estimate_right = right;
    let rows_right = estimate_right - estimate_width;
    let bar_right = rows_right - rows_width;
    let value_right = bar_right - bar_width - 12.0;
    let center = header.center().y;
    let (value_name, rows_name, estimate_name) = match (plan.timed, plan.analyzed()) {
        (true, _) => (msgid("Time (self)"), msgid("Rows"), msgid("Estimate")),
        (false, true) => (msgid("Cost (self)"), msgid("Rows"), msgid("Estimate")),
        (false, false) => (msgid("Cost (self)"), msgid("Rows (est.)"), msgid("Width")),
    };
    // A word picked at run time is marked with `msgid` where it is
    // written, so `assets/i18n/update.sh` extracts it.
    let head = |text: Msgid| paint.text(paint.secondary(), &paint.said(text.say(locale).to_string()), palette.secondary);
    widgets::paint_text(ui, header.left() + side, center, head(msgid("Operation")));
    widgets::paint_text_right(ui, value_right, center, head(value_name));
    widgets::paint_text_right(ui, rows_right, center, head(rows_name));
    widgets::paint_text_right(ui, estimate_right, center, head(estimate_name));
    widgets::hline(ui, header.x_range(), header.bottom() - 0.5, palette.outline);
    // The footer.
    let footer = Rect::from_min_max(pos2(rect.left(), rect.bottom() - footer_height), rect.max);
    widgets::hline(ui, footer.x_range(), footer.top() + 0.5, palette.outline);
    let foot = if plan.timed {
        gettext(locale, "Time is per operation, children excluded, loops counted. Fast branches start folded.")
    } else {
        gettext(locale, "Cost is the planner's estimate in its own units, children excluded. Cheap branches start folded.")
    };
    widgets::paint_text(ui, footer.left() + side, footer.center().y, paint.text(paint.secondary(), &paint.said(foot.to_string()), palette.secondary));
    let hints = [
        (Command::MoveInPlan, msgid("move")),
        (Command::StepInPlan, msgid("fold, open")),
        (Command::OpenPlanDetails, msgid("details")),
        (Command::CopyPlan, msgid("copy plan")),
        (Command::ShowPlanRaw, msgid("raw")),
    ];
    let mut x = footer.right() - side;
    for (command, word) in hints.iter().rev() {
        let keys = crate::ui::keys::written(ui.ctx(), look, *command);
        let word = paint.said(word.say(locale).to_string());
        x -= widgets::paint_text_right(ui, x, footer.center().y, paint.text(paint.secondary(), &word, palette.secondary)) + 4.0;
        x -= widgets::paint_text_right(ui, x, footer.center().y, paint.text(paint.body(), keys.as_str(), palette.text)) + 16.0;
    }
    // The lines, in a scroll area between the header and the footer.
    let body = Rect::from_min_max(pos2(rect.left(), header.bottom()), pos2(rect.right(), footer.top()));
    let mut child = ui.new_child(egui::UiBuilder::new().id_salt("plan-tree").max_rect(body));
    child.set_clip_rect(body.intersect(ui.clip_rect()));
    let cursor_moved = {
        let memory = egui::Id::new(("plan-cursor", tab.0, id.0));
        let before = child.ctx().data(|data| data.get_temp::<usize>(memory));
        child.ctx().data_mut(|data| data.insert_temp(memory, view.cursor));
        before != Some(view.cursor)
    };
    egui::ScrollArea::vertical()
        .id_salt(("plan-lines", tab.0, id.0))
        .auto_shrink([false, false])
        .show(&mut child, |ui| {
            for node in view.visible(plan) {
                let details = view.details == Some(node);
                let height = line_height + if details { detail_height(plan, node, look) } else { 0.0 };
                let (line, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
                let row = Rect::from_min_size(line.min, vec2(line.width(), line_height));
                let selected = view.cursor == node;
                if selected {
                    ui.painter().rect_filled(line, CornerRadius::ZERO, palette.selection);
                    let edge = Rect::from_min_size(line.min, vec2(if look.terminal { 2.0 } else { 3.0 }, line.height()));
                    ui.painter().rect_filled(edge, CornerRadius::ZERO, palette.accent);
                    if cursor_moved {
                        ui.scroll_to_rect(line, None);
                    }
                }
                let twisty = draw_line(ui, row, plan, node, view, paint, (value_right, bar_right, bar_width, rows_right, estimate_right));
                if details {
                    draw_details(ui, Rect::from_min_max(pos2(line.left(), row.bottom()), line.max), plan, node, paint);
                }
                if response.clicked() {
                    let on_twisty = response.interact_pointer_pos().is_some_and(|at| twisty.contains(at));
                    let key = if on_twisty { PlanKey::Twisty(node) } else { PlanKey::At(node) };
                    actions.push(Action::PlanKey { tab, id, key });
                    // A click gives Results the keys, as a click in the
                    // DDL view does (ddl.rs:422): the arrows walk the tree.
                    actions.push(Action::GridKeys(tab));
                }
                if !look.terminal {
                    widgets::hline(ui, line.x_range(), line.bottom() - 0.5, palette.outline);
                }
            }
        });
}

/// Draws one node's line. Returns its twisty's rect, for a click.
#[allow(clippy::too_many_arguments)]
fn draw_line(
    ui: &mut Ui,
    row: Rect,
    plan: &Plan,
    node: usize,
    view: &PlanView,
    paint: Paint<'_>,
    (value_right, bar_right, bar_width, rows_right, estimate_right): (f32, f32, f32, f32, f32),
) -> Rect {
    let Paint { look, palette, locale } = paint;
    let item = &plan.nodes[node];
    let center = row.center().y;
    let indent = if look.terminal { 20.0 } else { 18.0 };
    let mut x = row.left() + 16.0 + item.depth as f32 * indent;
    let folded = view.is_folded(plan, node);
    let twisty_text = match (item.children.is_empty(), folded) {
        (true, _) => if look.terminal { "·" } else { "" },
        (false, true) => "▸",
        (false, false) => "▾",
    };
    let twisty = Rect::from_min_size(pos2(x - 2.0, row.top()), vec2(16.0, row.height()));
    widgets::paint_text(ui, x, center, paint.text(paint.secondary(), twisty_text, palette.secondary));
    x += 16.0;
    if let Some(label) = &item.label {
        x += widgets::paint_text(ui, x, center, paint.text(paint.secondary(), label, palette.secondary)) + 6.0;
    }
    x += widgets::paint_text(ui, x, center, paint.text(paint.strong(), &item.operation, palette.text)) + 6.0;
    let sub = if folded && !item.children.is_empty() {
        let count = plan.descendants(node);
        // Each pair written in its own ngettext call, so both are extracted.
        let inside = if plan.timed {
            ngettext(locale, "{count} fast operation inside", "{count} fast operations inside", count)
        } else {
            ngettext(locale, "{count} cheap operation inside", "{count} cheap operations inside", count)
        };
        paint.said(fill(&inside, &[("{count}", &numbers::number(locale, count))]))
    } else {
        plan.summary(node)
    };
    let clip = Rect::from_min_max(row.min, pos2(value_right - 120.0, row.max.y));
    let painter = ui.painter().with_clip_rect(clip);
    let laid = paint.text(paint.secondary(), &sub, palette.secondary).layout(ui.ctx());
    let sub_width = laid.paint_left(&painter, x, center);
    x += sub_width + 8.0;
    // The marks.
    let mut marks: Vec<(String, Color32)> = Vec::new();
    if plan.hottest == Some(node) {
        let of = if plan.timed { msgid("{percent} of time") } else { msgid("{percent} of cost") };
        marks.push((fill(&of.say(locale), &[("{percent}", &percent(plan.share(node)))]), palette.danger));
    }
    if plan.far_off(node)
        && let Some(times) = plan.misestimate(node)
    {
        let off = fill(&gettext(locale, "{times}× off"), &[("{times}", &numbers::number(locale, times.round() as u64))]);
        marks.push((off, palette.warning));
    }
    for (mark, color) in marks {
        let text = if look.terminal { format!("[{mark}]") } else { mark };
        let laid = paint.text(paint.secondary(), &text, color).layout(ui.ctx());
        if !look.terminal {
            let chip = Rect::from_center_size(pos2(x + laid.width() / 2.0, center), vec2(laid.width() + 12.0, 18.0));
            ui.painter().rect_filled(chip.translate(vec2(6.0, 0.0)), CornerRadius::same(8), color.gamma_multiply(0.15));
            x += 6.0;
        }
        x += laid.paint_left(&painter, x, center) + if look.terminal { 8.0 } else { 14.0 };
    }
    // The numbers.
    let hot = plan.hottest == Some(node);
    let value = if plan.timed {
        item.self_ms.map(|value| ms(locale, value))
    } else {
        item.self_cost.map(|value| decimal(locale, value))
    };
    let value_role = if hot { paint.strong() } else { paint.body() };
    let value_color = if hot { palette.danger } else { palette.text };
    widgets::paint_text_right(ui, value_right, center, paint.text(value_role, value.as_deref().unwrap_or(""), value_color));
    let bar = Rect::from_min_max(pos2(bar_right - bar_width, center - 4.0), pos2(bar_right, center + 4.0));
    let round = CornerRadius::same(if look.terminal { 0 } else { 4 });
    ui.painter().rect_filled(bar, round, palette.outline);
    let share = plan.share(node) as f32;
    if share > 0.0 {
        let fill_rect = Rect::from_min_size(bar.min, vec2((bar.width() * share).max(2.0), bar.height()));
        ui.painter().rect_filled(fill_rect, round, mark_color(plan, node, palette));
    }
    let (rows, estimate) = match (item.actual, item.estimate) {
        (Some(actual), estimate) => {
            let mut rows = rows_text(locale, actual.rows);
            if actual.loops > 1.0 {
                rows = format!("{rows} × {}", numbers::number(locale, actual.loops as u64));
            }
            (rows, estimate.map(|estimate| rows_text(locale, estimate.rows)))
        }
        (None, Some(estimate)) if !plan.analyzed() => (
            rows_text(locale, estimate.rows),
            Some(numbers::number(locale, estimate.width)),
        ),
        (None, estimate) => (String::new(), estimate.map(|estimate| rows_text(locale, estimate.rows))),
    };
    widgets::paint_text_right(ui, rows_right, center, paint.text(paint.mono(), &rows, palette.text));
    let estimate_color = if plan.far_off(node) { palette.warning } else { palette.secondary };
    widgets::paint_text_right(ui, estimate_right, center, paint.text(paint.mono(), estimate.as_deref().unwrap_or(""), estimate_color));
    widgets::announce(ui, row, &item.operation);
    twisty
}

/// How tall a node's details are: a line for each of its lines.
fn detail_height(plan: &Plan, node: usize, look: &Look) -> f32 {
    let line = if look.terminal { 20.0 } else { 18.0 };
    plan.nodes[node].properties.len() as f32 * line + 12.0
}

fn draw_details(ui: &mut Ui, rect: Rect, plan: &Plan, node: usize, paint: Paint<'_>) {
    let Paint { look, palette, .. } = paint;
    let item = &plan.nodes[node];
    let line = if look.terminal { 20.0 } else { 18.0 };
    let left = rect.left() + 16.0 + item.depth as f32 * if look.terminal { 20.0 } else { 18.0 } + 36.0;
    let painter = ui.painter().with_clip_rect(rect);
    for (index, property) in item.properties.iter().enumerate() {
        let center = rect.top() + 6.0 + line * (index as f32 + 0.5);
        let name = paint.text(paint.secondary(), &property.name, palette.secondary).layout(ui.ctx());
        name.paint_left(&painter, left, center);
        let value = paint.text(paint.mono(), &property.value, palette.text).layout(ui.ctx());
        value.paint_left(&painter, left + 200.0, center);
        widgets::announce(ui, Rect::from_center_size(pos2(left + 100.0, center), vec2(200.0, line)), &property.name);
    }
}

fn raw(ui: &mut Ui, rect: Rect, shown: &Shown<'_>, paint: Paint<'_>) {
    let Paint { look, palette, locale } = paint;
    let (_, _, _, footer_height) = heights(look);
    let footer = Rect::from_min_max(pos2(rect.left(), rect.bottom() - footer_height), rect.max);
    let body = Rect::from_min_max(rect.min, pos2(rect.right(), footer.top()));
    let mut child = ui.new_child(egui::UiBuilder::new().id_salt("plan-raw").max_rect(body.shrink2(vec2(16.0, 10.0))));
    child.set_clip_rect(body.intersect(ui.clip_rect()));
    egui::ScrollArea::both()
        .id_salt(("plan-raw", shown.tab.0, shown.id.0))
        .auto_shrink([false, false])
        .show(&mut child, |ui| {
            let text = paint.text(paint.mono(), shown.text, palette.text);
            ui.add(egui::Label::new(text.rich()).selectable(true).extend());
        });
    widgets::hline(ui, footer.x_range(), footer.top() + 0.5, palette.outline);
    let note = gettext(locale, "The plan as PostgreSQL wrote it. Select to copy part of it.");
    widgets::paint_text(ui, footer.left() + 16.0, footer.center().y, paint.text(paint.secondary(), &paint.said(note.to_string()), palette.secondary));
}
```

Notes for the code above. Check each against the code it calls and fix the call, not the behaviour:
- `Text` may have no `rich()`. For the selectable label, use what `json_view.rs` or `ddl.rs` uses to show monospace text that can be selected. The DDL view shows a table's DDL: search `ddl.rs` for `selectable`. Use its widget with the look's mono font.
- `paint.secondary().width(ui.ctx(), look.faces, label)` is `TextRole::width` (typography.rs:406).
- `laid.paint_left(&painter, x, y)` is the `Laid` API that `widgets::paint_text` calls (widgets.rs:852). If it takes `&egui::Painter` by another name, follow `paint_text`.
- `widgets::announce` names painted text for the tests and for screen readers. The raw view's label carries its text itself.
- `crate::i18n::numbers` may be reached as `crate::i18n::numbers` or `tabletist_core::i18n::numbers`. Follow `format.rs:934`.

- [ ] **Step 4: Hand the plan to the view in Results**

In `src/ui/sql_results.rs`, `results` (2081), right after the `let Some((columns, rows, truncated)) = sql.shown_rows() else { … };` block that ends at 2138:

```rust
    if let Some((plan, text)) = sql.shown_plan() {
        let shown = crate::ui::plan_view::Shown {
            tab,
            id: sql.id,
            plan,
            text,
            view: &sql.plan_view,
        };
        let paint = crate::ui::plan_view::Paint {
            look,
            palette,
            locale,
        };
        crate::ui::plan_view::show(ui, rect, &shown, paint, actions);
        return;
    }
```

In `head` (340), put "Plan · " before the statement's line when the shown result is a plan:

```rust
        info: result.map(|(statement, result)| {
            env.said(|words| {
                let line = format!(
                    "{} · {}",
                    words.fill(
                        msgid("Statement at line {line}"),
                        &[("{line}", &statement.first_line.to_string())],
                    ),
                    format::elapsed(words.locale, result.elapsed)
                );
                match sql.shown_plan() {
                    Some(_) => format!("{} · {line}", words.fill(msgid("Plan"), &[])),
                    None => line,
                }
            })
        }),
```

Keep the existing `info` as it is and wrap it as above. If `Words` has a plain `say(msgid)`, use it in place of `fill(…, &[])`.

In the strip's words (2293), when the cut rows are a plan. Show all reads it as a tree only where the strip offers Show all (`place.links.show_all`: a run that only read, of the text the editor still holds, on this connection); elsewhere, a run sent to write among them, the words do not promise it:

```rust
        let said = env.said(|words| {
            if sql.plan_cut() && place.links.show_all {
                words.fill(
                    msgid("Plan cut at {rows} lines. Show all reads it as a tree."),
                    &[("{rows}", &rows.len().to_string())],
                )
            } else if sql.plan_cut() {
                words.fill(
                    msgid("Plan cut at {rows} lines."),
                    &[("{rows}", &rows.len().to_string())],
                )
            } else {
                words.fill(
                    msgid("Limited to {rows}"),
                    &[("{rows}", &rows_text(rows.len() as u64, words))],
                )
            }
        });
```

- [ ] **Step 5: The Tree | Raw switch and Copy plan in the bar**

In `bar_buttons` (484): while a plan shows, Copy plan takes Copy as's place, and a Tree | Raw segmented control stands left of it.

```rust
    let plan = sql.shown_plan().filter(|_| sql.pane == ResultPane::Results);
    let copy_label = match plan {
        Some(_) => gettext(locale, "Copy plan"),
        None => gettext(locale, "Copy as"),
    };
    let copy_command = match plan {
        Some(_) => crate::keymap::Command::CopyPlan,
        None => crate::keymap::Command::CopyAs,
    };
    let copy_keys = crate::ui::keys::written(ui.ctx(), look, copy_command);
```

Replace the existing `copy_label` and `copy_keys` lines with these. `copy_off` is `None` when a plan shows:

```rust
    let copy_off = (plan.is_none() && !picked).then(|| gettext(locale, "Pick a cell of the rows first"));
```

and in the copy button's click:

```rust
    if copy.show_at(ui, at, look, palette).clicked() {
        match plan {
            Some((_, text)) => ui.ctx().copy_text(text.to_owned()),
            None if picked => actions.push(Action::OpenCopyAs {
                tab: place.tab,
                pick: crate::model::CopyPick::Selection,
            }),
            None => {}
        }
    }
```

Then, before `left - 12.0` is returned, the switch:

```rust
    let mut left = left;
    if plan.is_some() {
        let tree = gettext(locale, "Tree");
        let raw = gettext(locale, "Raw");
        let segments = [widgets::Segment::Text(&tree), widgets::Segment::Text(&raw)];
        let size = vec2(56.0, 24.0);
        let width = size.x * 2.0 + 4.0;
        let at = Rect::from_min_size(pos2(left - 12.0 - width, center - size.y / 2.0), vec2(width, size.y));
        let name = gettext(locale, "Plan view");
        let group = widgets::Group { name: &name, description: None };
        let chosen = usize::from(sql.plan_view.raw);
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(at));
        if let Some(index) = widgets::segmented(&mut child, &segments, chosen, size, Some(group), look, palette) {
            let key = if index == 0 { PlanKey::Tree } else { PlanKey::Raw };
            actions.push(Action::PlanKey { tab: place.tab, id: sql.id, key });
        }
        left = at.left();
    }
    left - 12.0
```

`segmented` sizes its segments itself in the terminal look ("Terminal text segments fit their words"). If it takes more width than `at`, measure it as `export.rs:505` does (`widest + 24.0`).

In `header` (445), the terminal look has no buttons (`look.terminal => right`). There, when a plan shows, draw the same control with lower-cased words, plus the hint `t tree · r raw · yy copy plan` written from the keymap. Move `right` left past both:

```rust
    let right = match look.terminal {
        true if sql.shown_plan().is_some() && sql.pane == ResultPane::Results => {
            plan_switch_terminal(ui, (start + words, right, center), place, env, actions)
        }
        true => right,
        false => bar_buttons(ui, (start + words, right, center), head, place, env, actions),
    };
```

with:

```rust
/// The terminal look's Tree | Raw and its keys, at the bar's right.
/// Returns where the bar's words must end.
fn plan_switch_terminal(
    ui: &mut Ui,
    (_start, right, center): (f32, f32, f32),
    place: &Place<'_>,
    env: &Env<'_>,
    actions: &mut Vec<Action>,
) -> f32 {
    let Env { look, palette, locale, .. } = *env;
    let sql = place.sql;
    let keys = |command| crate::ui::keys::written(ui.ctx(), look, command);
    let hint = format!(
        "{} {} · {} {} · {} {}",
        keys(crate::keymap::Command::ShowPlanTree).as_str(),
        gettext(locale, "tree").to_lowercase(),
        keys(crate::keymap::Command::ShowPlanRaw).as_str(),
        gettext(locale, "raw").to_lowercase(),
        keys(crate::keymap::Command::CopyPlan).as_str(),
        gettext(locale, "copy plan").to_lowercase(),
    );
    let role = widgets::secondary(look);
    let width = widgets::paint_text_right(ui, right, center, Text::one(look, role, &hint, palette.secondary));
    let tree = gettext(locale, "Tree").to_lowercase();
    let raw = gettext(locale, "Raw").to_lowercase();
    let segments = [widgets::Segment::Text(&tree), widgets::Segment::Text(&raw)];
    let size = vec2(48.0, 20.0);
    let at = Rect::from_min_size(pos2(right - width - 16.0 - size.x * 2.0, center - size.y / 2.0), vec2(size.x * 2.0, size.y));
    let name = gettext(locale, "Plan view");
    let group = widgets::Group { name: &name, description: None };
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(at));
    let chosen = usize::from(sql.plan_view.raw);
    if let Some(index) = widgets::segmented(&mut child, &segments, chosen, size, Some(group), look, palette) {
        let key = if index == 0 { PlanKey::Tree } else { PlanKey::Raw };
        actions.push(Action::PlanKey { tab: place.tab, id: sql.id, key });
    }
    at.left() - 16.0
}
```

Add `use crate::plan_view::PlanKey;` to `sql_results.rs`'s imports.

The terminal look's segmented control writes the words as given. `"Tree"` and `"tree"` are one msgid each way; use `gettext(locale, "Tree")` lower-cased rather than a second msgid.

- [ ] **Step 6: Run the UI tests**

Run: `~/.cargo/bin/cargo test --lib plan_view_tests`
Expected: `a_plan_draws_as_a_tree_in_place_of_the_grid`, `a_plain_explain_is_weighed_by_cost` and `a_cut_plan_shows_its_rows_and_says_why` PASS. The key tests still FAIL until Task 9.

- [ ] **Step 7: Commit**

```bash
git add src/ui/plan_view.rs src/ui/plan_view_tests.rs src/ui/mod.rs src/ui/sql_results.rs
git commit -m "Draw a plan in Results as a tree, or as its text"
```

---

### Task 9: The keys reach the plan

**Files:**
- Modify: `src/ui/keys.rs`:
  - `shows_grid` at 2596;
  - the views' keys near `on_structure` at 568 and 1072;
  - the copy block at 1440–1470;
  - `letters`' `holds` at 3238;
  - its command arms near `MoveInStructure` at 3774.

- [ ] **Step 1: The plan is no grid for the keys**

`shows_grid` (2596):

```rust
/// Whether `sql` shows a result grid for the keys to move in: its last
/// run's rows, unless the Messages pane covers them or a plan's view
/// stands in their place.
pub(crate) fn shows_grid(sql: &crate::model::SqlTab) -> bool {
    sql.pane == crate::model::ResultPane::Results
        && sql.dims().0 > 0
        && sql.shown_plan().is_none()
}

/// The SQL editor tab whose Results show a plan, and whether its tree
/// (not its text) shows.
pub(crate) fn shows_plan(sql: &crate::model::SqlTab) -> Option<bool> {
    (sql.pane == crate::model::ResultPane::Results)
        .then(|| sql.shown_plan())
        .flatten()
        .map(|_| !sql.plan_view.raw)
}
```

- [ ] **Step 2: The chords**

Near `on_structure` (568), work out the tab whose plan has the keys. Use the conditions the SQL grid's moves use at 1233 (`!editing && !tree_arrows && !focused`, Results holding the keys), with `shows_plan` in place of `shows_grid`:

```rust
    // A plan in Results has the keys where its rows would: its view's own
    // keys, by the same rule as the grid's.
    let on_plan = sql.filter(|_| !editing && !tree_arrows && !focused && app.dialog.is_none())
        .and_then(|(tab, id)| {
            let workspace = app.workspace(tab)?;
            let results_keys = workspace.pane == crate::model::Pane::Grid;
            let tree = shows_plan(workspace.sql_tab(id)?)?;
            results_keys.then_some((tab, id, tree))
        });
```

`sql` here is the `Option<(ConnTabId, TabId)>` of the active SQL editor tab, as `in_editor` uses it at 578. Check what `Pane::Grid` means for a SQL tab against `sql_grid`'s use at 1233, and use the same.

Then, after the Structure view's block (1072–1083):

```rust
        // The plan's view: the tree's cursor, folds and details by their
        // chords, and the view's switch and copy on either view.
        if let Some((tab, id, tree)) = on_plan {
            let scope = Scope::Results;
            let mut push = |key| actions.push(Action::PlanKey { tab, id, key });
            if tree {
                for keys in keymap.chords_now(layout, Command::MoveInPlan, scope, normal) {
                    let key = match keys {
                        "up" => PlanKey::Up,
                        "down" => PlanKey::Down,
                        _ => continue,
                    };
                    for _ in 0..presses(input, layout, keys).count {
                        push(key);
                    }
                }
                for keys in keymap.chords_now(layout, Command::StepInPlan, scope, normal) {
                    let key = match keys {
                        "left" => PlanKey::Left,
                        "right" => PlanKey::Right,
                        _ => continue,
                    };
                    for _ in 0..presses(input, layout, keys).count {
                        push(key);
                    }
                }
                if on(input, Command::OpenPlanDetails, scope).fresh {
                    push(PlanKey::Details);
                }
            }
            if on(input, Command::ShowPlanTree, scope).fresh {
                push(PlanKey::Tree);
            }
            if on(input, Command::ShowPlanRaw, scope).fresh {
                push(PlanKey::Raw);
            }
        }
```

Add `use crate::plan_view::PlanKey;` to keys.rs's imports. The When conditions of these bindings hold here because `on_plan` is checked first. If `on(…)` reads the binding's `When` through a `holds` closure as `letters` does, pass one that answers `When::Plan` with `on_plan.is_some()` and `When::PlanTree` with `on_plan.is_some_and(|(_, _, tree)| tree)`. Copy how `on(input, Command::UseAsLabel, scope)` gets `When::Structure` to hold.

`OpenInspector` is also `enter` in Results (keymap.rs:2074). With a plan shown the grid's keys are off (`shows_grid` is false), so the inspector's Enter is not read. Check this with the test in Step 5.

- [ ] **Step 3: Copy plan**

Before the copy block (1440–1470), beside it. ⌘C comes as the window's copy event (`egui::Event::Copy`), which `asked` reads as the grid's block does:

```rust
    // A plan's copy: all of its text, from either view.
    if let Some((tab, id, _)) = on_plan {
        let asked_copy = ctx.input_mut(|input| {
            asked(input, &app.keymap, layout, Command::CopyPlan, Scope::Results, normal).count > 0
        });
        let text = app
            .workspace(tab)
            .and_then(|workspace| workspace.sql_tab(id))
            .and_then(|sql| sql.shown_plan())
            .map(|(_, text)| text.to_owned());
        if asked_copy && let Some(text) = text {
            ctx.copy_text(text);
        }
    }
```

This does not also run `CopyCells` on the same press: the grid's copy is under `any_grid`, which `shows_grid` now keeps false.

- [ ] **Step 4: The Omarchy letters**

In `letters`' `holds` (3238), add:

```rust
        crate::keymap::When::Plan => plan_shows.is_some(),
        crate::keymap::When::PlanTree => plan_shows == Some(true),
```

with, before it:

```rust
    let plan_shows = sql_tab.and_then(crate::ui::keys::shows_plan);
```

Name `sql_tab` after the `&SqlTab` that `letters` already has for the active SQL editor tab; look for where `rows = if on_sql {Scope::Results}` (3097) gets its tab. Add `Scope::Results` to the scopes `letters` reads while a plan shows, as it does for `on_sql`.

Add a helper at the end of `keys.rs`, beside the other small helpers:

```rust
/// The plan view's letter `command` as the key it is to the view.
/// `character` is the letter that ended the command (`g` for `gg`).
fn plan_letter(command: Command, character: char) -> Option<PlanKey> {
    Some(match command {
        Command::MoveInPlan => match character {
            'k' => PlanKey::Up,
            'g' => PlanKey::First,
            'G' => PlanKey::Last,
            _ => PlanKey::Down,
        },
        Command::StepInPlan if character == 'h' => PlanKey::Left,
        Command::StepInPlan => PlanKey::Right,
        Command::FoldPlanNode => PlanKey::Fold,
        Command::ShowPlanTree => PlanKey::Tree,
        Command::ShowPlanRaw => PlanKey::Raw,
        _ => return None,
    })
}
```

In `letters`, where a typed command is matched (the `match` whose arms include `(Some(Command::MoveInStructure), Some(id))` at 3774), handle the plan's commands first. Match guards cannot hold `if let`, so do it before the `match`:

```rust
        // A plan's letters, while its view shows: before the rows'.
        if let (Some(id), Some(command)) = (plan_tab, command) {
            if command == Command::CopyPlan {
                if let Some(text) = plan_text.clone() {
                    ctx.copy_text(text);
                }
                continue;
            }
            if let Some(key) = plan_letter(command, char) {
                actions.push(Action::PlanKey { tab, id, key });
                continue;
            }
        }
```

`plan_tab: Option<TabId>` is the SQL tab's id while its plan shows; `plan_text: Option<String>` is its `shown_plan()` text. Fill both where `plan_shows` is filled.

Use the names the surrounding code has for the typed command and its last character (`command`, `char` here). Use the way it leaves a handled command: `continue` in a loop over typed commands, `return` from a function. Make sure a handled letter does not also reach the arms below.

- [ ] **Step 5: Run the tests**

Run: `~/.cargo/bin/cargo test --lib plan_view_tests`
Expected: all six PASS.

Add one more test to `plan_view_tests.rs`, for the Enter that would open the inspector, and run it:

```rust
#[test]
fn enter_opens_details_and_not_the_row_panel() {
    let (mut harness, tab) = ran(Look::macos(), plan_rows(ANALYZE, false));
    harness.press(Key::Enter, Modifiers::NONE);
    assert_eq!(sql(&harness, tab).plan_view.details, Some(0));
    let tree = harness.settle();
    assert!(node(&tree, "Row panel", Role::Group).is_none(), "{:?}", labels(&tree));
}
```

If the row panel's accessible name is not "Row panel", find it in `row_panel.rs` and use that name.

Then run the whole UI suite, since `shows_grid` changed: `~/.cargo/bin/cargo test --lib`
Expected: PASS.

- [ ] **Step 6: Commit**

```bash
git add src/ui/keys.rs src/ui/plan_view_tests.rs
git commit -m "Walk, fold and copy a plan from the keyboard"
```

---

### Task 10: The strings in Russian and Brazilian Portuguese

**Files:**
- Modify: `assets/i18n/tabletist.pot`, `assets/i18n/ru.po`, `assets/i18n/pt-BR.po`

- [ ] **Step 1: Regenerate the template**

Run: `assets/i18n/update.sh`
Expected: `tabletist.pot` gains the new msgids. `ru.po` and `pt-BR.po` gain them with empty `msgstr`.

- [ ] **Step 2: See the tests fail**

Run: `~/.cargo/bin/cargo test -p tabletist-core --lib i18n::`
Expected: `every_russian_entry_is_translated` and `every_brazilian_portuguese_entry_is_translated` FAIL and name the new entries.

- [ ] **Step 3: Translate**

Fill each new `msgstr` in `ru.po` and `pt-BR.po`:
- Keep every placeholder (`{percent}`, `{times}`, `{count}`, `{rows}`).
- No em dash, no fuzzy flag.
- The plural forms (`{count} fast operation inside`) need `msgstr[0]`, `msgstr[1]` and, in Russian, `msgstr[2]`.
- Keep PostgreSQL's words as they are: `EXPLAIN`, `ANALYZE`, `PostgreSQL`.

The entries:
- **Bar:** "Plan", "Tree", "Raw", "Plan view", "Copy plan".
- **Summary:** "Execution", "Planning", "Rows returned", "Buffers", "{percent} from disk", "Total cost", "Estimated rows", "Estimates only: nothing ran.", "Where the time goes", "Where the cost goes".
- **Columns:** "Operation", "Time (self)", "Cost (self)", "Rows", "Estimate", "Rows (est.)", "Width".
- **Marks:** "{percent} of time", "{percent} of cost", "{times}× off".
- **Folded branches:** "{count} fast operation inside" / "{count} fast operations inside", "{count} cheap operation inside" / "{count} cheap operations inside".
- **Footers:** "Time is per operation, children excluded, loops counted. Fast branches start folded.", "Cost is the planner's estimate in its own units, children excluded. Cheap branches start folded.", "The plan as PostgreSQL wrote it. Select to copy part of it.".
- **Key hints:** "move", "fold, open", "details", "copy plan", "raw", "tree".
- **Cut plan:** "Plan cut at {rows} lines. Show all reads it as a tree.", and without Show all "Plan cut at {rows} lines."
- **The seven command names from Task 7.**

Some may already exist ("Rows", "Width", "Estimate"). Then the template keeps one entry and nothing is added.

- [ ] **Step 4: Run the checks**

Run: `~/.cargo/bin/cargo test -p tabletist-core --lib i18n:: && assets/i18n/update.sh --check`
Expected: PASS, and the check reports nothing to update.

- [ ] **Step 5: Commit**

```bash
git add assets/i18n
git commit -m "Translate the plan view's words"
```

The pt-BR entries want a native speaker's review, as the earlier pt-BR runs did. Say so in the PR.

---

### Task 11: The docs

**Files:**
- Modify: `docs/src/content/docs/sql-editor.md`
- Modify: `docs/src/content/docs/keyboard-shortcuts.md` ("## SQL editor" at 237, "### The SQL editor" at 601)

- [ ] **Step 1: The SQL editor page**

Add a section after the one on results, following the page's `:look[…]{…}` and `:key[…]` forms:

```markdown
## Plans

Run an `EXPLAIN` on PostgreSQL and Results shows the plan as a tree in place of its rows. Each line is one operation, with the time it took itself, its children's left out and its loops counted. With plain `EXPLAIN`, nothing runs, and each line shows its cost instead.

The operation that takes the most is marked in red with its share ("92% of time"). An estimate that is ten times off or more, either way, is marked in yellow ("152× off"). Branches that take little start folded.

:look[Use :key[↑] and :key[↓] to move, :key[←] and :key[→] to fold and open, and :key[Return] to see an operation's details. **Raw** (:key[⌃⌘2]) shows the plan as PostgreSQL wrote it, and **Copy plan** (:key[⌘C]) copies all of it.]{mac}:look[Use :key[↑] and :key[↓] to move, :key[←] and :key[→] to fold and open, and :key[Enter] to see an operation's details. **Raw** (:key[Alt+2]) shows the plan as PostgreSQL wrote it, and **Copy plan** (:key[Ctrl+C]) copies all of it.]{win linux}:look[`j`/`k` move, `h`/`l` fold and open, `enter` shows an operation's details, `r` shows the plan as PostgreSQL wrote it and `t` the tree again, and `yy` copies the plan.]{omarchy}

Text plans and `FORMAT JSON` plans both show as a tree. A text plan longer than the row limit shows as rows; where **Show all** is offered (a run in Read-only), it reads the plan as a tree.
```

Check the Windows and Linux chords against `keymap.label(Layout::Windows, …)` from Task 7's test. Copy the page's own form for `{win linux}` blocks from a neighbouring section.

- [ ] **Step 2: The keyboard shortcuts page**

Add rows for Tree, Raw, Copy plan and Details in "## SQL editor"'s table, and the Omarchy keys (j/k, h/l, za, enter, gg/G, t, r, yy) in "### The SQL editor". Follow the tables' existing columns.

- [ ] **Step 3: Build the docs if the site builds here**

Run: `cd docs && npm run build` (only if `docs/node_modules` exists; otherwise skip and say so).
Expected: the build passes.

- [ ] **Step 4: Commit**

```bash
git add docs/src/content/docs/sql-editor.md docs/src/content/docs/keyboard-shortcuts.md
git commit -m "Document plans in Results"
```

---

### Task 12: Check the whole run

- [ ] **Step 1: Format, lint, test**

Run, one after another:
- `~/.cargo/bin/cargo fmt --all -- --check`
- `~/.cargo/bin/cargo clippy --workspace --all-targets --locked -- -D warnings`
- `~/.cargo/bin/cargo test --workspace --locked`

Expected: all pass. Fix what fails; never loosen a test.

- [ ] **Step 2: The server test**

If `ss -ltn | grep 55432` shows the test PostgreSQL, run Task 5's server test with its URL. Say whether it ran or was skipped.

- [ ] **Step 3: Windows and macOS**

`plan_view.rs` and the keys use nothing platform-specific. If any `cfg(target_os)` code was touched, type-check it in a scratch crate, as the project does for other platforms (the workspace does not cross-compile here).

- [ ] **Step 4: A by-eye look, both looks**

Render a throwaway headless scene of the plan tree, the cost tree and the raw text in the macOS and Omarchy looks, and compare it with the boards `MacPlanTree`, `MacPlanCost`, `MacPlanRaw`, `OmarchyPlanTree`, `OmarchyPlanCost` and `OmarchyPlanRaw`. Shots render on the GPU here without a display. Use the website screenshots' recipe for the scene (a test over the Bookshop scenes), with `analyze.txt` as the answer.
- Look at the screenshots and fix what reads wrong: overlaps, clipping, columns out of line.
- Delete the scene and the pictures. Commit neither, and push no screenshot.
- This is a check by eye, never a test.

If the test PostgreSQL is up and the app can reach the Bookshop demo database, also run `EXPLAIN ANALYZE` on a real query there by hand. Note what it shows.

- [ ] **Step 5: Report**

Say what passed, what was skipped (the server test without a server, the docs build), and what differs from the boards on purpose, as "Decided before code" lists. Stop here: run 2 (the Explain button) is its own plan.
