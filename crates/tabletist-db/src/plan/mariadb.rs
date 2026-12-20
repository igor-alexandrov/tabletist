//! MariaDB's plan, as `EXPLAIN FORMAT=JSON` and `ANALYZE FORMAT=JSON`
//! write it: a `query_block` whose steps nest as objects (`filesort`,
//! `temporary_table`, `nested_loop`, `table`, `union_result`), read into
//! the tree the other readers make.
//!
//! MariaDB names a table's access (`ALL`, `eq_ref`); the tree says it in
//! MySQL's words (Table scan, Single-row index lookup) so the two read
//! alike. Joined tables hang under one Nested loop step, in join order;
//! a query's subqueries under its top step.
//!
//! MariaDB times and costs a table or a sort by itself, children
//! excluded. The tree's measures take a step's numbers to hold its
//! children's, as PostgreSQL's do: each step's are added up here.

use serde_json::{Map, Value};

use super::{Actual, Buffers, CONDITION, Engine, Estimate, Node, Plan, Property};

/// A table's ways in, as `access_type` names them, in MySQL's words.
const ACCESS: &[(&str, &str)] = &[
    ("ALL", "Table scan"),
    ("index", "Index scan"),
    ("range", "Index range scan"),
    ("ref", "Index lookup"),
    ("ref_or_null", "Index lookup"),
    ("eq_ref", "Single-row index lookup"),
    ("const", "Constant row"),
    ("system", "Constant row"),
    ("index_merge", "Index merge"),
    ("fulltext", "Full-text index search"),
    ("unique_subquery", "Single-row index lookup"),
    ("index_subquery", "Index lookup"),
    ("hash_ALL", "Hash join scan"),
    ("hash_index", "Hash join scan"),
    ("hash_range", "Hash join scan"),
];

/// The details a table's step keeps, besides [`CONDITION`]: its
/// conditions and keys as MariaDB wrote them, and its numbers as plain
/// decimals for the view to write in the reader's language.
pub const INDEX_CONDITION: &str = "Index condition";
pub const POSSIBLE_KEYS: &str = "Possible keys";
/// Rows MariaDB guessed it reads per loop (`rows`).
pub const ROWS_EXAMINED: &str = "Rows examined";
/// The share of them it guessed the condition keeps, in percent
/// (`filtered`).
pub const FILTERED: &str = "Filtered";
/// Rows it read over all its loops (`r_rows` × `r_loops`).
pub const ROWS_READ: &str = "Rows read";
/// The share of them the condition kept, in percent (`r_filtered`).
pub const KEPT: &str = "Kept";
/// A query's HAVING, on its top step.
pub const HAVING: &str = "Having";

/// Reads a plan MariaDB wrote. `None` when `text` is no `query_block`.
pub(super) fn read(text: &str) -> Option<Plan> {
    let Value::Object(top) = serde_json::from_str::<Value>(text).ok()? else {
        return None;
    };
    let block = top.get("query_block")?.as_object()?;
    let mut plan = Plan {
        engine: Engine::MariaDb,
        ..Plan::default()
    };
    let mut own = Own::default();
    query_block(&mut plan, &mut own, block, None, None)?;
    plan.execution_ms = number(block, "r_total_time_ms");
    plan.planning_ms = top
        .get("query_optimization")
        .and_then(Value::as_object)
        .and_then(|optimization| number(optimization, "r_total_time_ms"));
    own.add_up(&mut plan);
    Some(plan)
}

/// Each step's own time and cost, children excluded, as MariaDB gives
/// them: added up into the steps' numbers once the tree is read.
#[derive(Default)]
struct Own {
    ms: Vec<Option<f64>>,
    cost: Vec<Option<f64>>,
}

impl Own {
    /// Sets each step's time and cost to its own and its children's, the
    /// way `measure` takes them apart again. A step that ran has a time
    /// and a step with an estimate a cost, its children's when it has
    /// none of its own. `measure` looks past a child with neither, as
    /// the sums here do.
    fn add_up(&self, plan: &mut Plan) {
        let count = plan.nodes.len();
        let mut ms = vec![None::<f64>; count];
        let mut cost = vec![None::<f64>; count];
        // Children come after their parent: from the last node back.
        for at in (0..count).rev() {
            let node = &plan.nodes[at];
            if node.actual.is_some() {
                let below = below(plan, at, &ms, |child| {
                    child.actual.is_none() && !child.never_executed
                });
                ms[at] = Some(self.ms[at].unwrap_or(0.0) + below);
            }
            if node.estimate.is_some() {
                let below = below(plan, at, &cost, |child| child.estimate.is_none());
                cost[at] = Some(self.cost[at].unwrap_or(0.0) + below);
            }
        }
        for (at, node) in plan.nodes.iter_mut().enumerate() {
            if let (Some(actual), Some(total)) = (node.actual.as_mut(), ms[at]) {
                actual.total_ms = Some(total / actual.loops.max(1.0));
            }
            if let (Some(estimate), Some(total)) = (node.estimate.as_mut(), cost[at]) {
                estimate.total_cost = total;
            }
        }
    }
}

/// What `measure` takes off a step: its children's sums, looking through
/// each child without one that `passes` lets it look through.
fn below(plan: &Plan, at: usize, sums: &[Option<f64>], passes: impl Fn(&Node) -> bool) -> f64 {
    let mut sum = 0.0;
    let mut waiting: Vec<usize> = plan.nodes[at].children.clone();
    while let Some(child) = waiting.pop() {
        match sums[child] {
            Some(child_sum) => sum += child_sum,
            None if passes(&plan.nodes[child]) => waiting.extend(&plan.nodes[child].children),
            None => {}
        }
    }
    sum
}

fn number(object: &Map<String, Value>, key: &str) -> Option<f64> {
    object.get(key).and_then(Value::as_f64)
}

fn text(object: &Map<String, Value>, key: &str) -> Option<String> {
    match object.get(key)? {
        Value::String(text) => Some(text.clone()),
        Value::Array(items) => Some(
            items
                .iter()
                .map(|item| {
                    item.as_str()
                        .map_or_else(|| item.to_string(), str::to_owned)
                })
                .collect::<Vec<_>>()
                .join(", "),
        ),
        other => Some(other.to_string()),
    }
}

/// Adds a step under `parent`. Returns its index.
fn push(
    plan: &mut Plan,
    own: &mut Own,
    parent: Option<usize>,
    operation: &str,
    target: String,
) -> usize {
    let index = plan.nodes.len();
    let depth = parent.map_or(0, |parent| plan.nodes[parent].depth + 1);
    plan.nodes.push(Node {
        operation: operation.to_owned(),
        target,
        parent,
        depth,
        ..Node::default()
    });
    own.ms.push(None);
    own.cost.push(None);
    if let Some(parent) = parent {
        plan.nodes[parent].children.push(index);
    }
    index
}

fn property(plan: &mut Plan, at: usize, name: &str, value: String) {
    plan.nodes[at].properties.push(Property {
        name: name.to_owned(),
        value,
    });
}

/// How often a step ran: its `r_loops`, or once for a step that counted
/// what it did without them (an UPDATE's or DELETE's table). `None` for
/// an estimate.
fn loops(object: &Map<String, Value>) -> Option<f64> {
    number(object, "r_loops").or_else(|| {
        [
            "r_rows",
            "r_table_time_ms",
            "r_other_time_ms",
            "r_total_time_ms",
        ]
        .iter()
        .any(|key| object.contains_key(*key))
        .then_some(1.0)
    })
}

/// What a step did, from its [`loops`]: none when it holds none (an
/// estimate), never executed at 0.
fn ran(plan: &mut Plan, at: usize, object: &Map<String, Value>, rows: f64) {
    let Some(loops) = loops(object) else {
        return;
    };
    if loops <= 0.0 {
        plan.nodes[at].never_executed = true;
        return;
    }
    plan.nodes[at].actual = Some(Actual {
        startup_ms: None,
        total_ms: None,
        rows,
        loops,
    });
}

/// A query: its steps, then its subqueries under its top step. Returns
/// its top step.
fn query_block(
    plan: &mut Plan,
    own: &mut Own,
    block: &Map<String, Value>,
    parent: Option<usize>,
    label: Option<String>,
) -> Option<usize> {
    let top = steps(plan, own, block, parent)?;
    if label.is_some() {
        plan.nodes[top].label = label;
    }
    if let Some(having) = text(block, "having_condition") {
        property(plan, top, HAVING, having);
    }
    for subquery in block
        .get("subqueries")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_object)
    {
        // A subquery's result may be cached: the block is inside the cache.
        let inner = subquery
            .get("subquery_cache")
            .or_else(|| subquery.get("expression_cache"))
            .and_then(Value::as_object)
            .unwrap_or(subquery);
        let Some(child) = inner.get("query_block").and_then(Value::as_object) else {
            continue;
        };
        let select = number(child, "select_id").map_or_else(String::new, |id| format!(" {id}"));
        query_block(
            plan,
            own,
            child,
            Some(top),
            Some(format!("Subquery{select}")),
        );
    }
    Some(top)
}

/// The step an object holds (a sort, a temporary table, a join, a table,
/// a union), with what it holds under it. `None` when it holds none.
fn steps(
    plan: &mut Plan,
    own: &mut Own,
    object: &Map<String, Value>,
    parent: Option<usize>,
) -> Option<usize> {
    if let Some(sort) = object.get("filesort").and_then(Value::as_object) {
        let at = push(
            plan,
            own,
            parent,
            "Sort",
            text(sort, "sort_key").unwrap_or_default(),
        );
        // A sort with a limit may count more rows than it gives: the rows
        // read back from it are what it gave, or else no more than the
        // limit.
        let limit = number(sort, "r_limit");
        let rows = number(object, "r_rows").unwrap_or_else(|| {
            let output = number(sort, "r_output_rows").unwrap_or(0.0);
            limit.map_or(output, |limit| output.min(limit))
        });
        ran(plan, at, sort, rows);
        own.ms[at] = number(sort, "r_total_time_ms");
        if let Some(limit) = limit {
            property(plan, at, "Limit", format!("{limit}"));
        }
        steps(plan, own, sort, Some(at));
        return Some(at);
    }
    if let Some(sorted) = object.get("read_sorted_file").and_then(Value::as_object) {
        return steps(plan, own, sorted, parent);
    }
    if let Some(window) = object
        .get("window_functions_computation")
        .and_then(Value::as_object)
    {
        let at = push(plan, own, parent, "Window functions", String::new());
        for sort in window
            .get("sorts")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_object)
        {
            steps(plan, own, sort, Some(at));
        }
        steps(plan, own, window, Some(at));
        return Some(at);
    }
    if let Some(temporary) = object.get("temporary_table").and_then(Value::as_object) {
        let at = push(plan, own, parent, "Temporary table", String::new());
        steps(plan, own, temporary, Some(at));
        return Some(at);
    }
    if let Some(union) = object.get("union_result").and_then(Value::as_object) {
        let at = push(plan, own, parent, "Union", String::new());
        let rows = number(union, "r_rows").unwrap_or(0.0);
        ran(plan, at, union, rows);
        for part in union
            .get("query_specifications")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_object)
            .filter_map(|part| part.get("query_block")?.as_object())
        {
            query_block(plan, own, part, Some(at), None);
        }
        return Some(at);
    }
    if let Some(Value::Array(joined)) = object.get("nested_loop") {
        let joined: Vec<&Map<String, Value>> = joined.iter().filter_map(Value::as_object).collect();
        // One table needs no join step.
        let under = match joined.len() {
            1 => parent,
            count => Some(push(
                plan,
                own,
                parent,
                "Nested loop",
                format!("{count} tables"),
            )),
        };
        let mut first = None;
        for item in joined {
            let at = joined_item(plan, own, item, under);
            first = first.or(at);
        }
        return under.filter(|_| under != parent).or(first);
    }
    if let Some(table) = object.get("table").and_then(Value::as_object) {
        return Some(table_step(plan, own, table, parent));
    }
    None
}

/// One item of a join: a table, or tables whose duplicates are removed.
fn joined_item(
    plan: &mut Plan,
    own: &mut Own,
    item: &Map<String, Value>,
    parent: Option<usize>,
) -> Option<usize> {
    if let Some(Value::Array(tables)) = item.get("duplicates_removal") {
        let at = push(plan, own, parent, "Duplicates removal", String::new());
        for table in tables.iter().filter_map(Value::as_object) {
            joined_item(plan, own, table, Some(at));
        }
        return Some(at);
    }
    // A join through a buffer: its condition is checked as the buffered
    // rows meet each batch of the rows before them.
    if let Some(join) = item.get("block-nl-join").and_then(Value::as_object) {
        let at = steps(plan, own, join, parent)?;
        block_join(plan, own, at, join);
        return Some(at);
    }
    // A table whose index is chosen again for each row before it.
    if let Some(checked) = item
        .get("range-checked-for-each-record")
        .and_then(Value::as_object)
    {
        let at = steps(plan, own, checked, parent)?;
        let node = &mut plan.nodes[at];
        node.operation = "Index range scan".to_owned();
        node.target = format!("{} (re-planned for each iteration)", node.target);
        return Some(at);
    }
    steps(plan, own, item, parent)
}

/// A buffered join's numbers on its table's step `at`: its condition
/// with the table's, its time with the table's, and the rows it kept
/// as the rows the table gave.
fn block_join(plan: &mut Plan, own: &mut Own, at: usize, join: &Map<String, Value>) {
    if let Some(condition) = text(join, "attached_condition") {
        let properties = &mut plan.nodes[at].properties;
        match properties
            .iter_mut()
            .find(|property| property.name == CONDITION)
        {
            Some(property) => property.value = format!("({}) and ({condition})", property.value),
            None => properties.push(Property {
                name: CONDITION.to_owned(),
                value: condition,
            }),
        }
    }
    let spent = ["r_unpack_time_ms", "r_other_time_ms"]
        .iter()
        .filter_map(|key| number(join, key))
        .reduce(|left, right| left + right);
    if let Some(spent) = spent {
        own.ms[at] = Some(own.ms[at].unwrap_or(0.0) + spent);
    }
    // The join met each buffered row once per batch of the rows before.
    let (Some(batches), Some(kept)) = (number(join, "r_loops"), number(join, "r_filtered")) else {
        return;
    };
    let node = &mut plan.nodes[at];
    let Some(actual) = node.actual.as_mut() else {
        return;
    };
    let given = actual.rows * actual.loops * batches * kept / 100.0;
    actual.rows = given / actual.loops.max(1.0);
    let read: Option<f64> = node
        .properties
        .iter()
        .find(|property| property.name == ROWS_READ)
        .and_then(|property| property.value.parse().ok());
    if let (Some(read), Some(property)) = (
        read.filter(|read| *read > 0.0),
        node.properties
            .iter_mut()
            .find(|property| property.name == KEPT),
    ) {
        property.value = format!("{}", given / read * 100.0);
    }
}

/// A table's step: how it is read, from `access_type`; what MariaDB
/// guessed and found; a derived table's query under it. A table that
/// stands for a message (`Impossible WHERE`) is that message alone. An
/// UPDATE's or DELETE's table is a step of its own above its read.
fn table_step(
    plan: &mut Plan,
    own: &mut Own,
    table: &Map<String, Value>,
    parent: Option<usize>,
) -> usize {
    if let Some(message) = text(table, "message") {
        return push(plan, own, parent, &message, String::new());
    }
    let name = text(table, "table_name").unwrap_or_default();
    let parent = match ["update", "delete"]
        .into_iter()
        .find(|write| table.contains_key(*write))
    {
        Some("update") => Some(push(plan, own, parent, "Update", format!("on {name}"))),
        Some(_) => Some(push(plan, own, parent, "Delete", format!("from {name}"))),
        None => parent,
    };
    let access = text(table, "access_type").unwrap_or_default();
    let operation = ACCESS
        .iter()
        .find(|(written, _)| *written == access)
        .map_or(access.as_str(), |(_, words)| words);
    let target = match text(table, "key") {
        Some(key) => format!("on {name} using {key}"),
        None => format!("on {name}"),
    };
    let at = push(plan, own, parent, operation, target);
    let filtered = number(table, "filtered").unwrap_or(100.0);
    if let Some(rows) = number(table, "rows") {
        plan.nodes[at].estimate = Some(Estimate {
            startup_cost: 0.0,
            total_cost: number(table, "cost").unwrap_or(0.0),
            rows: rows * filtered / 100.0,
            width: 0,
        });
        own.cost[at] = number(table, "cost");
    }
    let read = number(table, "r_rows").unwrap_or(0.0);
    let kept = number(table, "r_filtered").unwrap_or(100.0);
    ran(plan, at, table, read * kept / 100.0);
    own.ms[at] = match (
        number(table, "r_table_time_ms"),
        number(table, "r_other_time_ms"),
    ) {
        (None, None) => number(table, "r_total_time_ms"),
        (table, other) => Some(table.unwrap_or(0.0) + other.unwrap_or(0.0)),
    };
    if let Some(stats) = table.get("r_engine_stats").and_then(Value::as_object) {
        let accessed = number(stats, "pages_accessed").unwrap_or(0.0) as u64;
        let read = number(stats, "pages_read_count").unwrap_or(0.0) as u64;
        plan.nodes[at].buffers = Some(Buffers {
            shared_hit: accessed.saturating_sub(read),
            shared_read: read,
        });
    }
    for (key, name) in [
        ("attached_condition", CONDITION),
        ("index_condition", INDEX_CONDITION),
        ("possible_keys", POSSIBLE_KEYS),
    ] {
        if let Some(value) = text(table, key) {
            property(plan, at, name, value);
        }
    }
    if let Some(rows) = number(table, "rows") {
        property(plan, at, ROWS_EXAMINED, format!("{rows}"));
        property(plan, at, FILTERED, format!("{filtered}"));
    }
    if let (Some(read), Some(loops)) = (number(table, "r_rows"), loops(table)) {
        property(plan, at, ROWS_READ, format!("{}", read * loops));
        property(plan, at, KEPT, format!("{kept}"));
    }
    if let Some(block) = table
        .get("materialized")
        .and_then(Value::as_object)
        .and_then(|materialized| materialized.get("query_block")?.as_object())
    {
        query_block(plan, own, block, Some(at), Some(format!("Derived {name}")));
    }
    at
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
pub(super) mod tests {
    use super::*;

    pub(in super::super) const ANALYZE: &str =
        include_str!("../../fixtures/plans/mariadb_analyze.json");
    pub(in super::super) const EXPLAIN: &str =
        include_str!("../../fixtures/plans/mariadb_explain.json");
    const SUBQUERY: &str = include_str!("../../fixtures/plans/mariadb_subquery.json");
    const SEMIJOIN: &str = include_str!("../../fixtures/plans/mariadb_semijoin.json");
    const DERIVED: &str = include_str!("../../fixtures/plans/mariadb_derived.json");
    const BLOCK_JOIN: &str = include_str!("../../fixtures/plans/mariadb_block_join.json");
    const RANGE_CHECKED: &str = include_str!("../../fixtures/plans/mariadb_range_checked.json");
    const UNION: &str = include_str!("../../fixtures/plans/mariadb_union.json");
    const WINDOW: &str = include_str!("../../fixtures/plans/mariadb_window.json");
    const UPDATE: &str = include_str!("../../fixtures/plans/mariadb_update.json");
    const IMPOSSIBLE: &str = include_str!("../../fixtures/plans/mariadb_impossible.json");

    fn shape(plan: &Plan) -> Vec<(usize, String)> {
        plan.nodes
            .iter()
            .map(|node| {
                let mut line = node.operation.clone();
                if !node.target.is_empty() {
                    line = format!("{line} {}", node.target);
                }
                if let Some(label) = &node.label {
                    line = format!("{label}: {line}");
                }
                (node.depth, line)
            })
            .collect()
    }

    fn lines(text: &str) -> Vec<(usize, String)> {
        shape(&read(text).unwrap().measure())
    }

    fn own(pairs: &[(usize, &str)]) -> Vec<(usize, String)> {
        pairs
            .iter()
            .map(|(depth, line)| (*depth, (*line).to_owned()))
            .collect()
    }

    #[test]
    fn a_join_reads_as_a_sort_over_a_nested_loop() {
        assert_eq!(
            lines(ANALYZE),
            own(&[
                (0, "Sort count(0) desc"),
                (1, "Temporary table"),
                (2, "Nested loop 2 tables"),
                (3, "Index range scan on c using kind_created"),
                (3, "Single-row index lookup on p using PRIMARY"),
            ])
        );
        assert_eq!(lines(EXPLAIN), lines(ANALYZE));
    }

    #[test]
    fn analyze_gives_each_step_its_own_time_and_rows() {
        let plan = read(ANALYZE).unwrap().measure();
        assert_eq!(plan.engine, Engine::MariaDb);
        assert!(plan.analyzed() && plan.timed);
        assert_eq!(plan.execution_ms, Some(1.504620124));
        assert_eq!(plan.planning_ms, Some(0.077957356));
        let close = |left: f64, right: f64| (left - right).abs() < 1e-9;
        // r_table_time_ms + r_other_time_ms, children excluded.
        assert!(close(
            plan.nodes[3].self_ms.unwrap(),
            0.684778461 + 0.039304797
        ));
        assert!(close(
            plan.nodes[4].self_ms.unwrap(),
            0.312983383 + 0.415254122
        ));
        assert!(close(plan.nodes[0].self_ms.unwrap(), 0.037127329));
        // Steps MariaDB does not time have no time of their own.
        assert_eq!(plan.nodes[1].self_ms, None);
        assert_eq!(plan.nodes[2].self_ms, None);
        assert_eq!(plan.hottest, Some(4));
        // Rows per loop: read and kept, against the estimate's.
        let lookup = &plan.nodes[4];
        let actual = lookup.actual.unwrap();
        assert_eq!((actual.rows, actual.loops), (1.0, 963.0));
        assert_eq!(lookup.estimate.unwrap().rows, 1.0);
        assert_eq!(plan.nodes[0].actual.unwrap().rows, 412.0);
        assert_eq!(lookup.property(ROWS_READ), Some("963"));
        assert_eq!(lookup.property(KEPT), Some("100"));
        assert_eq!(
            plan.nodes[3].buffers,
            Some(Buffers {
                shared_hit: 1934,
                shared_read: 0
            })
        );
        assert_eq!(
            plan.nodes[3].property(CONDITION),
            None,
            "an index condition is no attached condition"
        );
        assert_eq!(
            plan.nodes[3].property(INDEX_CONDITION),
            Some("c.kind = 'ebook' and c.created_at >= '2026-09-20 15:43:49'")
        );
    }

    #[test]
    fn explain_is_weighed_by_each_table_s_cost() {
        let plan = read(EXPLAIN).unwrap().measure();
        assert!(!plan.analyzed() && !plan.timed);
        let close = |left: f64, right: f64| (left - right).abs() < 1e-9;
        assert!(close(plan.nodes[3].self_cost.unwrap(), 1.03943696));
        assert!(close(plan.nodes[4].self_cost.unwrap(), 0.86216492));
        // A sort and a join MariaDB does not cost.
        assert_eq!(plan.nodes[0].self_cost, None);
        assert_eq!(plan.nodes[2].self_cost, None);
        assert_eq!(plan.hottest, Some(3));
        assert_eq!(
            plan.nodes[3].property(POSSIBLE_KEYS),
            Some("publisher_id, kind_created")
        );
        assert_eq!(plan.nodes[3].property(ROWS_EXAMINED), Some("963"));
        assert_eq!(plan.nodes[3].property(FILTERED), Some("100"));
        assert_eq!(plan.nodes[3].property(ROWS_READ), None);
    }

    #[test]
    fn a_subquery_hangs_under_its_query_s_top_step() {
        assert_eq!(
            lines(SUBQUERY),
            own(&[
                (0, "Index range scan on p using PRIMARY"),
                (1, "Subquery 2: Index lookup on c using publisher_id"),
            ])
        );
        let plan = read(SUBQUERY).unwrap().measure();
        // The outer table's own time is not the subquery's.
        let close = |left: f64, right: f64| (left - right).abs() < 1e-9;
        assert!(close(
            plan.nodes[0].self_ms.unwrap(),
            0.00188647 + 0.007455569
        ));
        assert_eq!(plan.nodes[1].actual.unwrap().loops, 19.0);
    }

    #[test]
    fn other_shapes_read_as_their_steps() {
        assert_eq!(
            lines(SEMIJOIN),
            own(&[
                (0, "Duplicates removal"),
                (1, "Index range scan on book_covers using PRIMARY"),
                (1, "Single-row index lookup on publishers using PRIMARY"),
            ])
        );
        assert_eq!(
            lines(DERIVED),
            own(&[
                (0, "Sort d.n desc"),
                (1, "Table scan on <derived2>"),
                (
                    2,
                    "Derived <derived2>: Index scan on book_covers using publisher_id"
                ),
            ])
        );
        assert_eq!(
            lines(UNION),
            own(&[
                (0, "Union"),
                (1, "Index range scan on publishers using PRIMARY"),
                (1, "Index range scan on book_covers using PRIMARY"),
            ])
        );
        assert_eq!(
            lines(WINDOW),
            own(&[
                (0, "Window functions"),
                (1, "Sort book_covers.publisher_id, book_covers.created_at"),
                (1, "Temporary table"),
                (2, "Index range scan on book_covers using PRIMARY"),
            ])
        );
        assert_eq!(
            lines(UPDATE),
            own(&[
                (0, "Update on book_covers"),
                (1, "Index range scan on book_covers using PRIMARY"),
            ])
        );
        assert_eq!(lines(IMPOSSIBLE), own(&[(0, "Impossible WHERE")]));
    }

    #[test]
    fn a_derived_table_s_time_is_its_own_not_its_query_s() {
        let plan = read(DERIVED).unwrap().measure();
        let close = |left: f64, right: f64| (left - right).abs() < 1e-9;
        assert!(close(
            plan.nodes[1].self_ms.unwrap(),
            0.007169254 + 0.015037906
        ));
        assert!(close(plan.nodes[0].self_ms.unwrap(), 0.014268936));
        assert_eq!(plan.hottest, Some(2));
    }

    fn close(left: f64, right: f64) -> bool {
        (left - right).abs() < 1e-9
    }

    #[test]
    fn a_write_s_table_ran_once_without_r_loops() {
        let plan = read(UPDATE).unwrap().measure();
        assert!(plan.analyzed());
        let table = plan.nodes[1].actual.unwrap();
        assert_eq!((table.rows, table.loops), (9.0, 1.0));
        assert!(close(table.total_ms.unwrap(), 0.068494905 + 0.004425176));
        assert_eq!(plan.nodes[1].property(ROWS_READ), Some("9"));
    }

    #[test]
    fn a_buffered_join_s_table_keeps_what_the_join_kept() {
        let plan = read(BLOCK_JOIN).unwrap().measure();
        assert_eq!(
            shape(&plan),
            own(&[
                (0, "Nested loop 2 tables"),
                (1, "Index range scan on p using PRIMARY"),
                (1, "Table scan on c"),
            ])
        );
        let c = &plan.nodes[2];
        assert_eq!(c.property(CONDITION), Some("c.publisher_id + 0 = p.`id`"));
        // 30000 rows read, met by 3 rows of p, 0.242% of the pairs kept.
        let given = 30000.0 * 3.0 * 0.242222222 / 100.0;
        assert!(close(c.actual.unwrap().rows, given));
        let kept: f64 = c.property(KEPT).unwrap().parse().unwrap();
        assert!(close(kept, given / 30000.0 * 100.0));
        // The join's time is the table's.
        let spent = 1.252080367 + 0.247517867 + 0.817912045 + 1.273264351;
        assert!(close(c.self_ms.unwrap(), spent));
    }

    #[test]
    fn a_table_re_planned_for_each_row_says_so() {
        let plan = read(RANGE_CHECKED).unwrap();
        assert_eq!(plan.nodes.len(), 3);
        assert_eq!(plan.nodes[2].operation, "Index range scan");
        assert_eq!(plan.nodes[2].target, "on c (re-planned for each iteration)");
        assert_eq!(plan.nodes[2].actual.unwrap().loops, 3.0);
    }

    #[test]
    fn a_sort_with_a_limit_gave_the_rows_read_back_from_it() {
        // It counts 6 rows out of a 5-row priority queue; 5 are read back.
        let plan = read(DERIVED).unwrap();
        assert_eq!(plan.nodes[0].operation, "Sort");
        assert_eq!(plan.nodes[0].actual.unwrap().rows, 5.0);
    }

    #[test]
    fn a_derived_table_over_an_uncosted_step_keeps_its_own_cost() {
        // A GROUP BY in the derived query: a temporary table, no cost.
        let plan = read(
            r#"{"query_block": {"select_id": 1, "nested_loop": [{"table": {
                "table_name": "<derived2>", "access_type": "ALL",
                "rows": 10, "cost": 5, "filtered": 100,
                "materialized": {"query_block": {"select_id": 2,
                    "temporary_table": {"nested_loop": [{"table": {
                        "table_name": "orders", "access_type": "ALL",
                        "rows": 100, "cost": 3, "filtered": 100}}]}}}}}]}}"#,
        )
        .unwrap()
        .measure();
        assert_eq!(plan.nodes[1].operation, "Temporary table");
        assert!(close(plan.nodes[0].self_cost.unwrap(), 5.0));
        assert!(close(plan.nodes[2].self_cost.unwrap(), 3.0));
    }

    #[test]
    fn a_derived_union_s_time_is_its_parts_not_the_derived_table_s() {
        let part = |select: u8, table: &str, ms: f64| {
            format!(
                r#"{{"query_block": {{"select_id": {select}, "nested_loop": [{{"table": {{
                    "table_name": "{table}", "access_type": "ALL", "r_loops": 1,
                    "rows": 2, "r_rows": 2, "cost": 1, "filtered": 100,
                    "r_filtered": 100, "r_table_time_ms": {ms},
                    "r_other_time_ms": 0}}}}]}}}}"#
            )
        };
        let text = format!(
            r#"{{"query_block": {{"select_id": 1, "r_loops": 1, "r_total_time_ms": 1,
                "nested_loop": [{{"table": {{"table_name": "<derived2>",
                "access_type": "ALL", "r_loops": 1, "rows": 4, "r_rows": 4,
                "cost": 1, "filtered": 100, "r_filtered": 100,
                "r_table_time_ms": 0.1, "r_other_time_ms": 0.2,
                "materialized": {{"query_block": {{"union_result": {{
                    "table_name": "<union2,3>", "access_type": "ALL",
                    "r_loops": 1, "r_rows": 4,
                    "query_specifications": [{}, {}]}}}}}}}}}}]}}}}"#,
            part(2, "books", 0.5),
            part(3, "authors", 0.25),
        );
        let plan = read(&text).unwrap().measure();
        assert_eq!(plan.nodes[1].operation, "Union");
        assert!(close(plan.nodes[0].self_ms.unwrap(), 0.3));
        assert!(close(plan.nodes[1].self_ms.unwrap(), 0.0));
        assert!(close(plan.nodes[2].self_ms.unwrap(), 0.5));
        assert!(close(plan.nodes[3].self_ms.unwrap(), 0.25));
    }

    #[test]
    fn no_query_block_is_no_plan() {
        for text in ["", "[]", "{}", r#"{"query": {}}"#, r#"{"query_block": {}}"#] {
            assert_eq!(read(text), None, "{text}");
        }
    }
}
