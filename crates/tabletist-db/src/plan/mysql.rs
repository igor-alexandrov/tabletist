//! MySQL's plan: the tree `EXPLAIN ANALYZE` and `EXPLAIN FORMAT=TREE`
//! write, and the same tree as `EXPLAIN FORMAT=JSON` writes it in its
//! version 2 (`explain_json_format_version = 2`).
//!
//! A step is a line `-> Table scan on c  (cost=26300 rows=2.4e+6)
//! (actual time=0.29..1102 rows=2.4e+6 loops=1)`, its children four
//! places further in. Its words are split as the plan view shows them:
//! what it does (`Table scan`) and what on (`on c`).

use serde_json::{Map, Value};

use super::{Actual, Estimate, Node, Plan, Property, Source, unwrapped};

/// The line a step is written in, kept as a detail under this name.
pub const AS_WRITTEN: &str = "As written";

/// A filter's or a join's condition, kept as a detail under this name.
pub const CONDITION: &str = "Condition";

/// Reads the text tree. `None` when `text` is not one: it starts with
/// anything but `->`, or a step stands deeper than one below the last.
pub(super) fn read_text(text: &str) -> Option<Plan> {
    // Each step with how far in it stands; a line that is no step goes on
    // the one before it (a condition's string that holds a line break),
    // and so does a line inside a string, even one that starts with `->`.
    let mut lines: Vec<(usize, String)> = Vec::new();
    let mut quoted = false;
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        let indent = line.len() - line.trim_start_matches(' ').len();
        match line[indent..].strip_prefix("->").filter(|_| !quoted) {
            Some(step) => lines.push((indent, step.trim_start().to_owned())),
            None => {
                let (_, last) = lines.last_mut()?;
                last.push('\n');
                last.push_str(line);
            }
        }
        quoted = still_quoted(quoted, line);
    }
    if lines.first().is_none_or(|(indent, _)| *indent != 0) {
        return None;
    }
    let mut plan = Plan {
        source: Source::MySql,
        ..Plan::default()
    };
    // The step open at each depth, the deepest last.
    let mut open: Vec<usize> = Vec::new();
    for (indent, written) in lines {
        if indent % 4 != 0 || indent / 4 > open.len() {
            return None;
        }
        let depth = indent / 4;
        open.truncate(depth);
        let (name, estimate, actual, never) = numbers(&written);
        let index = push(&mut plan, open.last().copied(), &name, &written);
        let node = &mut plan.nodes[index];
        node.estimate = estimate;
        node.actual = actual;
        node.never_executed = never;
        open.push(index);
    }
    Some(plan)
}

/// Whether a string is still open after `line`, given whether one was
/// open before it: a `'` opens or closes one, `\'` and `''` inside one do
/// neither.
fn still_quoted(mut quoted: bool, line: &str) -> bool {
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' if quoted => {
                chars.next();
            }
            '\'' => quoted = !quoted,
            _ => {}
        }
    }
    quoted
}

/// Reads `EXPLAIN FORMAT=JSON`'s version 2: an object with an
/// `operation`, its children under `inputs` and the subqueries of its
/// select list under `inputs_from_select_list`. From MySQL 9.2 that
/// object stands under `query_plan`. `None` for version 1 (its
/// `query_block`) and anything else.
pub(super) fn read_json(text: &str) -> Option<Plan> {
    let Value::Object(outer) = serde_json::from_str::<Value>(text).ok()? else {
        return None;
    };
    let root = match outer.get("query_plan") {
        Some(Value::Object(inner)) => inner,
        _ => &outer,
    };
    root.get("operation")?.as_str()?;
    let mut plan = Plan {
        source: Source::MySql,
        ..Plan::default()
    };
    // Each object waiting to be read, with the step it hangs under: the
    // first child is read before its siblings, as the text lists them.
    let mut waiting: Vec<(&Map<String, Value>, Option<usize>)> = vec![(root, None)];
    while let Some((object, mut parent)) = waiting.pop() {
        // A subquery's heading (`Select #2 (subquery in projection;
        // dependent)`) is a step of its own above it, as the text has it.
        if let Some(heading) = object.get("heading").and_then(Value::as_str)
            && parent.is_some()
        {
            parent = Some(push(&mut plan, parent, heading, heading));
        }
        let written = object
            .get("operation")
            .and_then(Value::as_str)
            .unwrap_or("?");
        let index = push(&mut plan, parent, written, written);
        let number = |key: &str| object.get(key).and_then(Value::as_f64);
        let node = &mut plan.nodes[index];
        node.estimate = number("estimated_total_cost").map(|total_cost| Estimate {
            startup_cost: number("estimated_first_row_cost").unwrap_or(total_cost),
            total_cost,
            rows: number("estimated_rows").unwrap_or(0.0),
            width: 0,
        });
        // A step that never ran has its loops as null, or as 0.
        if object.get("actual_loops").is_some_and(Value::is_null) {
            node.never_executed = true;
        } else if let Some(loops) = number("actual_loops") {
            node.never_executed = loops == 0.0;
            node.actual = (loops > 0.0).then(|| Actual {
                startup_ms: number("actual_first_row_ms"),
                total_ms: number("actual_last_row_ms"),
                rows: number("actual_rows").unwrap_or(0.0),
                loops,
            });
        }
        // Its inputs first, then its select list's subqueries, as the
        // text lists them; pushed last to first, so read first to last.
        for key in ["inputs_from_select_list", "inputs"] {
            if let Some(Value::Array(inputs)) = object.get(key) {
                for input in inputs.iter().rev() {
                    if let Value::Object(input) = input {
                        waiting.push((input, Some(index)));
                    }
                }
            }
        }
    }
    Some(plan)
}

/// Adds a step named `name` under `parent`, with its line `written` kept
/// as a detail. Returns its index.
fn push(plan: &mut Plan, parent: Option<usize>, name: &str, written: &str) -> usize {
    let (operation, target) = split(name);
    let mut properties = Vec::new();
    let lower = operation.to_lowercase();
    if !target.is_empty() && (lower == "filter" || lower.contains("join")) {
        properties.push(Property {
            name: CONDITION.to_owned(),
            value: target.clone(),
        });
    }
    properties.push(Property {
        name: AS_WRITTEN.to_owned(),
        value: written.to_owned(),
    });
    let index = plan.nodes.len();
    let depth = parent.map_or(0, |parent| plan.nodes[parent].depth + 1);
    plan.nodes.push(Node {
        operation,
        target,
        properties,
        parent,
        depth,
        ..Node::default()
    });
    if let Some(parent) = parent {
        plan.nodes[parent].children.push(index);
    }
    index
}

/// A step's words split into what it does and what on: `Table scan` and
/// `on c`; `Filter` and `c.kind = 'ebook'`; `Inner hash join` and
/// `p.id = c.publisher_id`; `Aggregate` and `using temporary table`. A
/// step with none of those words is all operation: `Hash`.
fn split(name: &str) -> (String, String) {
    let found = [" on ", " using ", ": ", " ("]
        .iter()
        .filter_map(|word| Some((name.find(word)?, *word)))
        .min_by_key(|(at, _)| *at);
    match found {
        None => (name.to_owned(), String::new()),
        Some((at, word)) => {
            let rest = match word {
                ": " => &name[at + 2..],
                _ => &name[at + 1..],
            };
            let rest = rest.trim();
            let target = match word {
                " on " | " using " => rest,
                _ => unwrapped(rest),
            };
            (name[..at].to_owned(), target.to_owned())
        }
    }
}

/// A step's line without its numbers, and the numbers: the estimate
/// `(cost=… rows=…)`, what it did `(actual time=a..b rows=… loops=…)`,
/// and whether it never ran `(never executed)`. Groups it does not know
/// are words of the step: `Inner hash join (p.id = c.publisher_id)`.
fn numbers(line: &str) -> (String, Option<Estimate>, Option<Actual>, bool) {
    let mut rest = line.trim_end();
    let (mut estimate, mut actual, mut never) = (None, None, false);
    while let Some(inner) = rest.strip_suffix(')') {
        let Some(open) = inner.rfind('(') else {
            break;
        };
        let group = &inner[open + 1..];
        if group == "never executed" {
            never = true;
        } else if let Some(did) = group.strip_prefix("actual ") {
            actual = Some(actual_of(did));
        } else if group.starts_with("cost=") || group.starts_with("rows=") {
            match estimate_of(group) {
                Some(read) => estimate = Some(read),
                None => break,
            }
        } else {
            break;
        }
        rest = inner[..open].trim_end();
    }
    (rest.to_owned(), estimate, actual, never)
}

/// The pairs `key=value` of a group, split at spaces.
fn pairs(group: &str) -> impl Iterator<Item = (&str, &str)> {
    group.split(' ').filter_map(|pair| pair.split_once('='))
}

/// `cost=26300 rows=2.4e+6`; a cost of `a..b` is to the first row and in
/// all. `None` without a cost.
fn estimate_of(group: &str) -> Option<Estimate> {
    let (mut cost, mut rows) = (None, 0.0);
    for (key, value) in pairs(group) {
        match key {
            "cost" => {
                cost = Some(match value.split_once("..") {
                    Some((first, all)) => (first.parse().ok()?, all.parse().ok()?),
                    None => {
                        let all: f64 = value.parse().ok()?;
                        (all, all)
                    }
                });
            }
            "rows" => rows = value.parse().ok()?,
            _ => {}
        }
    }
    let (startup_cost, total_cost) = cost?;
    Some(Estimate {
        startup_cost,
        total_cost,
        rows,
        width: 0,
    })
}

/// `time=0.29..1102 rows=2.4e+6 loops=1`: per loop, as PostgreSQL's.
fn actual_of(group: &str) -> Actual {
    let mut actual = Actual {
        startup_ms: None,
        total_ms: None,
        rows: 0.0,
        loops: 1.0,
    };
    for (key, value) in pairs(group) {
        match key {
            "time" => {
                if let Some((first, last)) = value.split_once("..") {
                    actual.startup_ms = first.parse().ok();
                    actual.total_ms = last.parse().ok();
                }
            }
            "rows" => actual.rows = value.parse().unwrap_or(0.0),
            "loops" => actual.loops = value.parse().unwrap_or(1.0),
            _ => {}
        }
    }
    actual
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
pub(super) mod tests {
    use super::*;

    pub(in crate::plan) const ANALYZE: &str =
        include_str!("../../fixtures/plans/mysql_analyze.txt");
    pub(in crate::plan) const TREE: &str = include_str!("../../fixtures/plans/mysql_tree.txt");
    pub(in crate::plan) const JSON: &str = include_str!("../../fixtures/plans/mysql_tree.json");

    fn steps(plan: &Plan) -> Vec<(&str, &str, usize)> {
        plan.nodes
            .iter()
            .map(|node| (node.operation.as_str(), node.target.as_str(), node.depth))
            .collect()
    }

    #[test]
    fn the_analyzed_tree_reads_into_steps() {
        let plan = read_text(ANALYZE).unwrap();
        assert_eq!(plan.source, Source::MySql);
        assert_eq!(
            steps(&plan),
            [
                ("Sort", "covers DESC", 0),
                ("Table scan", "on <temporary>", 1),
                ("Aggregate", "using temporary table", 2),
                ("Inner hash join", "p.id = c.publisher_id", 3),
                (
                    "Filter",
                    "(c.kind = 'ebook') and (c.created_at >= <cache>((now() - interval 90 day)))",
                    4
                ),
                ("Table scan", "on c", 5),
                ("Hash", "", 4),
                ("Table scan", "on p", 5),
            ]
        );
        assert_eq!(plan.nodes[3].children, [4, 6]);
        assert_eq!(plan.nodes[6].parent, Some(3));
        let scan = &plan.nodes[5];
        assert_eq!(
            scan.actual,
            Some(Actual {
                startup_ms: Some(0.29),
                total_ms: Some(1102.0),
                rows: 2.4e6,
                loops: 1.0,
            })
        );
        assert_eq!(
            scan.estimate,
            Some(Estimate {
                startup_cost: 26300.0,
                total_cost: 26300.0,
                rows: 2.4e6,
                width: 0,
            })
        );
        // MySQL estimates no sort or temporary table.
        assert_eq!(plan.nodes[0].estimate, None);
        assert!(plan.nodes[0].actual.is_some());
        assert_eq!(plan.nodes[6].actual, None);
    }

    #[test]
    fn a_step_keeps_its_line_and_its_condition() {
        let plan = read_text(ANALYZE).unwrap();
        let join = &plan.nodes[3];
        assert_eq!(join.property(CONDITION), Some("p.id = c.publisher_id"));
        assert_eq!(
            join.property(AS_WRITTEN),
            Some(
                "Inner hash join (p.id = c.publisher_id)  (cost=48211 rows=1790) \
                 (actual time=8.2..1265 rows=18204 loops=1)"
            )
        );
        // A sort's key is no condition.
        assert_eq!(plan.nodes[0].property(CONDITION), None);
    }

    #[test]
    fn the_estimated_tree_has_costs_and_no_actuals() {
        let plan = read_text(TREE).unwrap();
        assert_eq!(plan.nodes.len(), 8);
        assert!(plan.nodes.iter().all(|node| node.actual.is_none()));
        assert_eq!(plan.nodes[3].estimate.unwrap().total_cost, 48211.0);
        assert_eq!(plan.nodes[3].estimate.unwrap().rows, 1790.0);
    }

    #[test]
    fn a_step_that_never_ran_says_so() {
        let text = "-> Nested loop inner join  (cost=0.7 rows=1) (actual time=0.01..0.01 rows=0 loops=1)\n    \
                    -> Table scan on c  (cost=0.35 rows=1) (actual time=0.01..0.01 rows=0 loops=1)\n    \
                    -> Index lookup on p using PRIMARY (id=c.publisher_id)  (cost=0.35 rows=1) (never executed)";
        let plan = read_text(text).unwrap();
        let lookup = &plan.nodes[2];
        assert!(lookup.never_executed);
        assert_eq!(lookup.actual, None);
        assert_eq!(lookup.operation, "Index lookup");
        assert_eq!(lookup.target, "on p using PRIMARY (id=c.publisher_id)");
        assert!(plan.analyzed());
    }

    #[test]
    fn a_cost_to_the_first_row_and_in_all_is_read() {
        let (name, estimate, _, _) = numbers("Sort: t.a  (cost=10.5..12.25 rows=3)");
        assert_eq!(name, "Sort: t.a");
        let estimate = estimate.unwrap();
        assert_eq!((estimate.startup_cost, estimate.total_cost), (10.5, 12.25));
    }

    #[test]
    fn a_condition_with_parentheses_stays_in_the_words() {
        let (name, estimate, actual, never) = numbers("Filter: (t.a = (1))");
        assert_eq!(name, "Filter: (t.a = (1))");
        assert_eq!((estimate, actual, never), (None, None, false));
        assert_eq!(split(&name), ("Filter".into(), "t.a = (1)".into()));
    }

    #[test]
    fn a_line_that_is_no_step_goes_on_the_one_before() {
        let text = "-> Filter: (t.note = 'a\nb')  (cost=1 rows=1)\n    -> Table scan on t  (cost=1 rows=1)";
        let plan = read_text(text).unwrap();
        assert_eq!(plan.nodes.len(), 2);
        assert_eq!(plan.nodes[0].target, "t.note = 'a\nb'");
        assert_eq!(plan.nodes[0].estimate.unwrap().rows, 1.0);
    }

    #[test]
    fn what_is_no_tree_is_not_read() {
        for text in [
            "",
            "id\tselect_type",
            "    -> Table scan on t",
            "-> Sort: a\n            -> Table scan on t",
            "Seq Scan on t  (cost=0.00..1.00 rows=1 width=4)",
        ] {
            assert_eq!(read_text(text), None, "{text:?}");
        }
    }

    #[test]
    fn json_version_2_reads_into_the_same_steps() {
        let plan = read_json(JSON).unwrap();
        assert_eq!(plan.source, Source::MySql);
        assert_eq!(
            steps(&plan),
            [
                ("Sort", "covers DESC", 0),
                ("Table scan", "on <temporary>", 1),
                ("Aggregate", "using temporary table", 2),
                ("Inner hash join", "p.id = c.publisher_id", 3),
                (
                    "Filter",
                    "(c.kind = 'ebook') and (c.created_at >= <cache>((now() - interval 90 day)))",
                    4
                ),
                ("Table scan", "on c", 5),
                ("Table scan", "on p", 4),
            ]
        );
        let join = plan.nodes[3].estimate.unwrap();
        assert_eq!((join.total_cost, join.rows), (48211.0, 1790.0));
        assert_eq!(plan.nodes[0].estimate, None);
        assert!(!plan.analyzed());
    }

    #[test]
    fn json_with_actuals_is_analyzed() {
        let text = r#"{"operation": "Table scan on c", "estimated_total_cost": 2.5,
            "estimated_rows": 10, "actual_first_row_ms": 0.1, "actual_last_row_ms": 0.9,
            "actual_rows": 12, "actual_loops": 1, "inputs": [
              {"operation": "Index lookup on p using PRIMARY (id=c.publisher_id)",
               "actual_loops": 0}]}"#;
        let plan = read_json(text).unwrap();
        assert_eq!(
            plan.nodes[0].actual,
            Some(Actual {
                startup_ms: Some(0.1),
                total_ms: Some(0.9),
                rows: 12.0,
                loops: 1.0,
            })
        );
        assert!(plan.nodes[1].never_executed);
        assert!(plan.analyzed());
    }

    #[test]
    fn a_line_inside_a_string_is_no_step_even_after_an_arrow() {
        let text = "-> Filter: (t.note = 'a\n-> b')  (cost=1 rows=1)\n    -> Table scan on t  (cost=1 rows=1)";
        let plan = read_text(text).unwrap();
        assert_eq!(plan.nodes.len(), 2);
        assert_eq!(plan.nodes[0].target, "t.note = 'a\n-> b'");
        assert_eq!(plan.nodes[0].estimate.unwrap().total_cost, 1.0);
        assert_eq!(plan.nodes[1].parent, Some(0));
    }

    #[test]
    fn a_quote_written_twice_or_escaped_keeps_the_string_open() {
        assert!(!still_quoted(false, "x = 'it''s'"));
        assert!(!still_quoted(false, r"x = 'it\'s'"));
        assert!(still_quoted(false, "x = 'a"));
        assert!(!still_quoted(true, "b')"));
    }

    #[test]
    fn json_with_null_loops_never_ran() {
        let text = r#"{"operation": "Table scan on c", "estimated_total_cost": 2.5,
            "actual_first_row_ms": 0.1, "actual_last_row_ms": 0.9, "actual_rows": 0,
            "actual_loops": 1, "inputs": [
              {"operation": "Table scan on p", "estimated_total_cost": 1,
               "actual_first_row_ms": null, "actual_last_row_ms": null,
               "actual_rows": null, "actual_loops": null}]}"#;
        let plan = read_json(text).unwrap();
        assert!(plan.nodes[1].never_executed);
        assert_eq!(plan.nodes[1].actual, None);
        assert!(!plan.nodes[0].never_executed);
    }

    #[test]
    fn json_reads_select_list_subqueries_under_their_heading() {
        let text = r#"{"operation": "Table scan on u", "estimated_total_cost": 3,
            "inputs_from_select_list": [
              {"heading": "Select #2 (subquery in projection; dependent)",
               "operation": "Aggregate: sum(o.total)", "estimated_total_cost": 2,
               "inputs": [{"operation": "Index lookup on o using user_id (user_id=u.id)",
                           "estimated_total_cost": 1}]}]}"#;
        let plan = read_json(text).unwrap();
        assert_eq!(
            steps(&plan),
            vec![
                ("Table scan", "on u", 0),
                ("Select #2", "subquery in projection; dependent", 1),
                ("Aggregate", "sum(o.total)", 2),
                ("Index lookup", "on o using user_id (user_id=u.id)", 3),
            ]
        );
        assert_eq!(plan.nodes[1].estimate, None);
    }

    #[test]
    fn json_under_query_plan_is_read() {
        let text = r#"{"query": "select 1", "query_plan": {"operation": "Rows fetched before execution",
            "estimated_total_cost": 0, "estimated_rows": 1}, "json_schema_version": "2.0"}"#;
        let plan = read_json(text).unwrap();
        assert_eq!(plan.nodes[0].operation, "Rows fetched before execution");
    }

    #[test]
    fn json_version_1_and_others_are_not_read() {
        for text in [
            r#"{"query_block": {"select_id": 1, "table": {"table_name": "c"}}}"#,
            "[1, 2]",
            "not json",
            r#"[{"Plan": {"Node Type": "Seq Scan"}}]"#,
        ] {
            assert_eq!(read_json(text), None, "{text}");
        }
    }
}
