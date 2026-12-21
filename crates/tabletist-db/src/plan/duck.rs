//! DuckDB's plans: `EXPLAIN (FORMAT JSON)` answers a list of operators,
//! each `{name, children, extra_info}`; `EXPLAIN (ANALYZE, FORMAT JSON)`
//! the profile of the run, its operators under `operator`, each with its
//! own time in seconds (`timing`) and the rows it gave
//! (`intermediate_rows`). Both are read into [`Plan`]'s one tree.

use serde_json::{Map, Value};

use super::{Actual, Engine, Estimate, Node, Plan, Property};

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

/// A node's rows scanned, as DuckDB counts them: the app writes its name.
pub const ROWS_SCANNED: &str = "rows_scanned";
/// The row groups a scan read, and those it had to: the app writes the
/// two as one line.
pub const ROW_GROUPS_SCANNED: &str = "row_groups_scanned";
pub const ROW_GROUPS_TO_SCAN: &str = "total_row_groups_to_scan";
/// The files a node read, by name, and how many: the app names the line
/// File or Files by the count.
pub const FILES: &str = "Filename(s)";
pub const FILES_READ: &str = "Total Files Read";

/// The keys read into the node's other fields, and those its details
/// leave out: the files are its File line.
const READ: &[&str] = &["Estimated Cardinality", FILES, FILES_READ];

/// Reads `text`, DuckDB's JSON of `key` (`physical_plan` or
/// `analyzed_plan`). `None` when it is not a plan.
pub(super) fn read(key: &str, text: &str) -> Option<Plan> {
    let value: Value = serde_json::from_str(text).ok()?;
    let mut plan = Plan {
        engine: Engine::DuckDb,
        ..Plan::default()
    };
    match key {
        "physical_plan" => {
            // A plan of one statement: one root.
            let [root] = value.as_array()?.as_slice() else {
                return None;
            };
            add(&mut plan, root.as_object()?, None, 0, false)?;
        }
        "analyzed_plan" => {
            let profile = value.as_object()?;
            let mut root = profile.get("operator")?.as_array()?.first()?.as_object()?;
            while WRAPPERS.contains(&kind(root)?) {
                let [child] = children(root)?[..] else {
                    return None;
                };
                root = child;
            }
            add(&mut plan, root, None, 0, true)?;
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

/// The operator's kind: `name` before it runs, `type` after. `None` for
/// an object with neither: no operator, so no plan.
fn kind(object: &Map<String, Value>) -> Option<&str> {
    object
        .get("type")
        .or_else(|| object.get("name"))
        .and_then(Value::as_str)
}

/// The operator's children; `None` where one is not an object.
fn children(object: &Map<String, Value>) -> Option<Vec<&Map<String, Value>>> {
    let Some(children) = object.get("children") else {
        return Some(Vec::new());
    };
    children.as_array()?.iter().map(Value::as_object).collect()
}

/// Adds `object` and its children, in pre-order. `None` where a node is
/// no operator.
fn add(
    plan: &mut Plan,
    object: &Map<String, Value>,
    parent: Option<usize>,
    depth: usize,
    analyzed: bool,
) -> Option<()> {
    let index = plan.nodes.len();
    plan.nodes
        .push(node(kind(object)?, object, parent, depth, analyzed));
    if let Some(parent) = parent {
        plan.nodes[parent].children.push(index);
    }
    for child in children(object)? {
        add(plan, child, Some(index), depth + 1, analyzed)?;
    }
    Some(())
}

fn node(
    kind: &str,
    object: &Map<String, Value>,
    parent: Option<usize>,
    depth: usize,
    analyzed: bool,
) -> Node {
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
    let file_value = info.get(FILES);
    let files = file_value.map(shown);
    let mut properties: Vec<Property> = FIRST
        .iter()
        .filter_map(|&name| Some(line(name, info.get(name)?)))
        .collect();
    properties.extend(
        info.iter()
            .filter(|(name, _)| !FIRST.contains(&name.as_str()) && !READ.contains(&name.as_str()))
            .map(|(name, value)| line(name, value)),
    );
    // Kept as DuckDB counts them, under its own keys: the plan view
    // writes their lines in the reader's language.
    let count = |key: &str| object.get(key).and_then(Value::as_u64);
    let mut push = |name: &str, value: String| {
        properties.push(Property {
            name: name.to_owned(),
            value,
        });
    };
    if let Some(scanned) = count(ROWS_SCANNED).filter(|_| analyzed) {
        push(ROWS_SCANNED, scanned.to_string());
    }
    if let (Some(scanned), Some(all)) = (count(ROW_GROUPS_SCANNED), count(ROW_GROUPS_TO_SCAN))
        && all > 0
    {
        push(ROW_GROUPS_SCANNED, scanned.to_string());
        push(ROW_GROUPS_TO_SCAN, all.to_string());
    }
    if let Some(files) = &files {
        push(FILES, files.clone());
        if let Some(read) = info.get(FILES_READ).and_then(number) {
            push(FILES_READ, read.to_string());
        }
    }
    Node {
        operation: spelled(kind),
        target: target(info, file_value),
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
fn target(info: &Map<String, Value>, files: Option<&Value>) -> String {
    if let Some(files) = files {
        // A string is one path, a glob for several files (`…/*.csv`); a
        // list, a path each. A path may hold ", " itself.
        let name = |path: &str| {
            std::path::Path::new(path).file_name().map_or_else(
                || path.to_owned(),
                |name| name.to_string_lossy().into_owned(),
            )
        };
        return match files {
            Value::Array(paths) => paths
                .iter()
                .filter_map(Value::as_str)
                .map(name)
                .collect::<Vec<_>>()
                .join(", "),
            Value::String(path) => name(path),
            other => other.to_string(),
        };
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
        assert_eq!(plan.engine, Engine::DuckDb);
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
            scan.property(FILES),
            Some("/Users/reader/Data/bookshop-exports/order_items.parquet")
        );
        assert_eq!(scan.property(ROW_GROUPS_SCANNED), Some("12"));
        assert_eq!(scan.property(ROW_GROUPS_TO_SCAN), Some("12"));
        assert_eq!(scan.property(ROWS_SCANNED), Some("802418"));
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
    fn a_file_is_named_by_its_own_name_whatever_its_folder_holds() {
        let info = Map::new();
        let one = Value::String("/data/Bookshop, 2026/orders.csv".into());
        assert_eq!(target(&info, Some(&one)), "orders.csv");
        let glob = Value::String("/data/Bookshop, 2026/*.csv".into());
        assert_eq!(target(&info, Some(&glob)), "*.csv");
        let many = serde_json::json!(["/data/a, b/orders.csv", "/data/returns.csv"]);
        assert_eq!(target(&info, Some(&many)), "orders.csv, returns.csv");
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

    #[test]
    fn a_node_with_no_operator_is_no_plan_whatever_its_name() {
        // An empty root, an empty child, a child that is no object.
        assert_eq!(read("physical_plan", "[{}]"), None);
        assert_eq!(
            read(
                "physical_plan",
                r#"[{"name": "PROJECTION", "children": [{}]}]"#
            ),
            None
        );
        assert_eq!(
            read(
                "physical_plan",
                r#"[{"name": "PROJECTION", "children": [1]}]"#
            ),
            None
        );
        assert_eq!(
            read(
                "analyzed_plan",
                r#"{"operator": [{"type": "RESULT_COLLECTOR", "children": [{}]}]}"#
            ),
            None
        );
        // A name DuckDB may add later still reads.
        let plan = read(
            "physical_plan",
            r#"[{"name": "NEW_THING", "children": []}]"#,
        )
        .unwrap();
        assert_eq!(plan.nodes[0].operation, "New Thing");
    }
}
