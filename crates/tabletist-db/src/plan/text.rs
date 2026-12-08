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
            plan.nodes
                .push(node(name, Some(owner), depth, label.take()));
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
    !["[", "{", "<", "- "]
        .iter()
        .any(|start| first.starts_with(start))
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
