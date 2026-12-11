//! PostgreSQL's text plan, as `EXPLAIN` writes it without `FORMAT`.
//!
//! The root is the first line, at the left edge. A child is a line
//! `->  Operation  (…)`: its name starts two places after the arrow's
//! spaces, and its lines and its own children start two places after its
//! name. A line that names a subplan (`InitPlan 1 (returns $0)`,
//! `SubPlan 2`, `CTE recent`) heads the child that follows it. Lines at the
//! left edge after the tree are the plan's own: its times, triggers, JIT.

use super::{Actual, Buffers, Estimate, Node, Plan, Property};

/// Reads a text plan. `None` when the text is empty or in another EXPLAIN
/// format (JSON, YAML, XML).
pub(super) fn read(text: &str) -> Option<Plan> {
    match read_with(text, true) {
        // A quote that never closes: read the lines one by one instead.
        Err(Unclosed) => read_with(text, false).ok().flatten(),
        Ok(plan) => plan,
    }
}

/// The text ended inside a string constant or a quoted identifier.
struct Unclosed;

fn read_with(text: &str, join: bool) -> Result<Option<Plan>, Unclosed> {
    let mut plan = Plan::default();
    // The nodes a line can still belong to, the deepest last, each with
    // the column its own lines start at.
    let mut open: Vec<(usize, usize)> = Vec::new();
    let mut label: Option<String> = None;
    let mut in_notes = false;
    // The value a line continues, while it has an open string constant.
    let mut quoting: Option<Quoted> = None;
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        if let Some(at) = quoting {
            let value = value_mut(&mut plan, at);
            value.push('\n');
            value.push_str(line);
            if !is_open(value) {
                quoting = None;
            }
            continue;
        }
        if line.trim().is_empty() {
            continue;
        }
        let indent = line.len() - line.trim_start_matches(' ').len();
        let rest = &line[indent..];
        if plan.nodes.is_empty() {
            if indent != 0 || !looks_like_text(rest) {
                return Ok(None);
            }
            plan.nodes.push(node(rest, None, 0, None));
            open.push((0, 2));
            continue;
        }
        if in_notes || indent == 0 {
            in_notes = true;
            let before = plan.notes.len();
            note(&mut plan, rest);
            if join
                && plan.notes.len() > before
                && plan.notes.last().is_some_and(|last| is_open(&last.value))
            {
                quoting = Some(Quoted::Note(plan.notes.len() - 1));
            }
            continue;
        }
        while open.last().is_some_and(|&(_, column)| column > indent) {
            open.pop();
        }
        let Some(&(owner, column)) = open.last() else {
            return Ok(None);
        };
        if let Some(head) = rest.strip_prefix("->") {
            let name = head.trim_start_matches(' ');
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
            label = None;
            // A line deeper than the node's own (a worker's) is not its.
            property(&mut plan.nodes[owner], rest, indent <= column);
            let last = plan.nodes[owner].properties.last();
            if join && last.is_some_and(|last| is_open(&last.value)) {
                quoting = Some(Quoted::Node(owner));
            }
        }
    }
    if quoting.is_some() {
        return Err(Unclosed);
    }
    Ok((!plan.nodes.is_empty()).then_some(plan))
}

/// Where a value with an open string constant lives.
#[derive(Clone, Copy)]
enum Quoted {
    /// The last property of a node.
    Node(usize),
    /// A note, by index.
    Note(usize),
}

fn value_mut(plan: &mut Plan, at: Quoted) -> &mut String {
    let property = match at {
        Quoted::Node(node) => plan.nodes[node].properties.last_mut(),
        Quoted::Note(note) => plan.notes.get_mut(note),
    };
    // Set only after the property was pushed, and never removed.
    &mut property.expect("a quoted property exists").value
}

/// Whether a value ends inside a string constant (`'…`) or a quoted
/// identifier (`"…`). A doubled quote inside one is an escape and toggles
/// twice.
fn is_open(value: &str) -> bool {
    let (mut in_single, mut in_double) = (false, false);
    for c in value.chars() {
        match c {
            '\'' if !in_double => in_single = !in_single,
            '"' if !in_single => in_double = !in_double,
            _ => {}
        }
    }
    in_single || in_double
}

/// Where `needle` first stands in `head` outside a quoted name: an alias
/// such as `"a (never executed)"` is not the node's own group.
fn find_unquoted(head: &str, needle: &str) -> Option<usize> {
    let (mut in_single, mut in_double) = (false, false);
    for (at, c) in head.char_indices() {
        if !in_single && !in_double && head[at..].starts_with(needle) {
            return Some(at);
        }
        match c {
            '\'' if !in_double => in_single = !in_single,
            '"' if !in_single => in_double = !in_double,
            _ => {}
        }
    }
    None
}

/// Whether a first line is not another EXPLAIN format's (JSON, YAML, XML).
fn looks_like_text(first: &str) -> bool {
    !["[", "{", "<", "- "]
        .iter()
        .any(|start| first.starts_with(start))
}

/// A line that names the subplan under it. A CTE's name is written as it
/// is, so it may hold a colon.
fn is_subplan(line: &str) -> bool {
    line.starts_with("CTE ")
        || (!line.contains(':')
            && ["InitPlan", "SubPlan"]
                .iter()
                .any(|start| line.starts_with(start)))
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
        .filter_map(|start| find_unquoted(head, start))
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

/// `Name: value`, or a line without a colon as its name alone. A
/// worker's line has two spaces after its colon: `Worker 0:  actual …`.
fn split_line(line: &str) -> Property {
    let (name, value) = match line.split_once(": ") {
        Some((name, value)) => (name, value.trim_start_matches(' ')),
        None => (line.strip_suffix(':').unwrap_or(line), ""),
    };
    Property {
        name: name.to_owned(),
        value: value.to_owned(),
    }
}

/// Adds a line of `node`. Only a `Buffers:` line at the node's own column
/// is its buffers; a worker's, one level deeper, is kept as a line only.
fn property(node: &mut Node, line: &str, own: bool) {
    let property = split_line(line);
    if own && property.name == "Buffers" {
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
