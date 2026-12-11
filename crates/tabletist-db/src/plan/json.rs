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
    "Command",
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
    "Table Function Name",
    "Tuplestore Name",
    "Custom Plan Provider",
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
    "Workers",
    "Worker Number",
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

/// Plan-level keys read on their own, not as notes.
const PLAN_READ: &[&str] = &[
    "Plan",
    "Planning",
    "Planning Time",
    "Execution Time",
    "Total Runtime",
    "Triggers",
    "JIT",
];

/// Flags the text writes only when true (or under VERBOSE).
const WHEN_TRUE: &[&str] = &["Inner Unique", "Single Copy", "Disabled"];

pub(super) fn read(text: &str) -> Option<Plan> {
    let value: Value = serde_json::from_str(text).ok()?;
    let top = match &value {
        // A rewritten statement can have several plans; the first is read.
        Value::Array(items) => items.first()?.as_object()?,
        Value::Object(object) => object,
        _ => return None,
    };
    let root = top.get("Plan")?.as_object()?;
    // Not a plan without a node type, as the text reader finds none.
    text_of(root, "Node Type")?;
    let mut plan = Plan::default();
    add(&mut plan, root, None, 0);
    let ms = |key: &str| top.get(key).and_then(Value::as_f64);
    plan.planning_ms = ms("Planning Time");
    plan.execution_ms = ms("Execution Time").or_else(|| ms("Total Runtime"));
    notes(&mut plan, top);
    Some(plan)
}

fn note(plan: &mut Plan, name: &str, value: String) {
    plan.notes.push(Property {
        name: name.to_owned(),
        value,
    });
}

/// The plan's lines other than its times, as the text writes them:
/// `Planning:` with its buffers, one line per trigger, `JIT:` with its
/// lines, then any other key as JSON.
fn notes(plan: &mut Plan, top: &Map<String, Value>) {
    if let Some(planning) = top.get("Planning").and_then(Value::as_object) {
        let buffers = buffers_line(planning);
        let memory = memory_line(planning);
        if buffers.is_some() || memory.is_some() {
            note(plan, "Planning", String::new());
        }
        if let Some(line) = buffers {
            note(plan, "Buffers", line);
        }
        if let Some(line) = memory {
            note(plan, "Memory", line);
        }
    }
    for trigger in top
        .get("Triggers")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_object)
    {
        let name = match (
            text_of(trigger, "Constraint Name"),
            text_of(trigger, "Trigger Name"),
        ) {
            (Some(constraint), _) => format!("Trigger for constraint {constraint}"),
            (None, Some(name)) => format!("Trigger {name}"),
            (None, None) => continue,
        };
        let calls = trigger.get("Calls").and_then(Value::as_f64).unwrap_or(0.0);
        // Under TIMING OFF a trigger has no time, and the text leaves it out.
        let value = match trigger.get("Time").and_then(Value::as_f64) {
            Some(time) => format!("time={time:.3} calls={calls:.0}"),
            None => format!("calls={calls:.0}"),
        };
        note(plan, &name, value);
    }
    if let Some(jit) = top.get("JIT").and_then(Value::as_object) {
        plan.notes.extend(jit_lines(jit));
    }
    for (name, value) in top {
        if PLAN_READ.contains(&name.as_str()) || value.as_array().is_some_and(Vec::is_empty) {
            continue;
        }
        note(plan, name, shown(value));
    }
}

/// `JIT:` and its lines: `Functions`, `Options`, `Timing`.
fn jit_lines(jit: &Map<String, Value>) -> Vec<Property> {
    let mut lines = Vec::new();
    let mut line = |name: &str, value: String| {
        lines.push(Property {
            name: name.to_owned(),
            value,
        });
    };
    line("JIT", String::new());
    if let Some(functions) = jit.get("Functions") {
        line("Functions", shown(functions));
    }
    if let Some(options) = jit.get("Options").and_then(Value::as_object) {
        let words: Vec<String> = ["Inlining", "Optimization", "Expressions", "Deforming"]
            .iter()
            .filter_map(|key| Some(format!("{key} {}", shown(options.get(*key)?))))
            .collect();
        line("Options", words.join(", "));
    }
    if let Some(timing) = jit.get("Timing").and_then(Value::as_object) {
        let ms = |key: &str, value: &Value| Some(format!("{key} {:.3} ms", value.as_f64()?));
        let mut words: Vec<String> = Vec::new();
        for key in [
            "Generation",
            "Inlining",
            "Optimization",
            "Emission",
            "Total",
        ] {
            let word = match timing.get(key) {
                // Newer PostgreSQL: Generation has its Deform inside.
                Some(Value::Object(group)) => {
                    let total = group.get("Total").and_then(|total| ms(key, total));
                    let deform = group.get("Deform").and_then(|deform| ms("Deform", deform));
                    match (total, deform) {
                        (Some(total), Some(deform)) => Some(format!("{total} ({deform})")),
                        (total, _) => total,
                    }
                }
                Some(value) => ms(key, value),
                None => None,
            };
            words.extend(word);
        }
        line("Timing", words.join(", "));
    }
    lines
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
    let mut buffers = None;
    if let Some(line) = buffers_line(object) {
        let at = properties
            .iter()
            .position(|property| !FIRST.contains(&property.name.as_str()))
            .unwrap_or(properties.len());
        // As the text reader: no shared group, no buffers, but the line stays.
        buffers = Buffers::from_text(&line);
        properties.insert(
            at,
            Property {
                name: "Buffers".to_owned(),
                value: line,
            },
        );
    }
    properties.extend(worker_lines(object));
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

/// Each worker's lines, after the node's own, as the text writes them
/// under VERBOSE: `Worker 0:  actual time=0.125..0.900 rows=1 loops=1`,
/// then the worker's other lines, its buffers and its JIT.
fn worker_lines(object: &Map<String, Value>) -> Vec<Property> {
    let workers = object.get("Workers").and_then(Value::as_array);
    let mut written = Vec::new();
    for worker in workers.into_iter().flatten().filter_map(Value::as_object) {
        let Some(number) = worker.get("Worker Number").and_then(Value::as_u64) else {
            continue;
        };
        let number_of = |key: &str| worker.get(key).and_then(Value::as_f64);
        // PostgreSQL 18 writes rows with two decimals; whole ones read the
        // same either way.
        let rows = |rows: f64| match rows.fract() {
            0.0 => format!("{rows:.0}"),
            _ => format!("{rows:.2}"),
        };
        let actual = match (number_of("Actual Rows"), number_of("Actual Loops")) {
            (Some(count), Some(loops)) => match (
                number_of("Actual Startup Time"),
                number_of("Actual Total Time"),
            ) {
                (Some(startup), Some(total)) => format!(
                    "actual time={startup:.3}..{total:.3} rows={} loops={loops:.0}",
                    rows(count)
                ),
                _ => format!("actual rows={} loops={loops:.0}", rows(count)),
            },
            _ => String::new(),
        };
        written.push(Property {
            name: format!("Worker {number}"),
            value: actual,
        });
        written.extend(lines(worker).into_iter().filter(|line| line.name != "JIT"));
        if let Some(line) = buffers_line(worker) {
            written.push(Property {
                name: "Buffers".to_owned(),
                value: line,
            });
        }
        if let Some(jit) = worker.get("JIT").and_then(Value::as_object) {
            written.extend(jit_lines(jit));
        }
    }
    written
}

fn text_of<'a>(object: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    object.get(key).and_then(Value::as_str)
}

/// The keywords `quote_identifier` quotes, as PostgreSQL 17 lists them
/// (reserved, type or function names, and column names), in order. A
/// server older than 17 quotes fewer, so an alias that is a newer keyword
/// can read quoted here and plain in its text.
#[rustfmt::skip]
const RESERVED: &[&str] = &[
    "all", "analyse", "analyze", "and", "any", "array", "as", "asc", "asymmetric", "authorization",
    "between", "bigint", "binary", "bit", "boolean", "both", "case", "cast", "char", "character",
    "check", "coalesce", "collate", "collation", "column", "concurrently", "constraint", "create",
    "cross", "current_catalog", "current_date", "current_role", "current_schema", "current_time",
    "current_timestamp", "current_user", "dec", "decimal", "default", "deferrable", "desc",
    "distinct", "do", "else", "end", "except", "exists", "extract", "false", "fetch", "float",
    "for", "foreign", "freeze", "from", "full", "grant", "greatest", "group", "grouping", "having",
    "ilike", "in", "initially", "inner", "inout", "int", "integer", "intersect", "interval",
    "into", "is", "isnull", "join", "json", "json_array", "json_arrayagg", "json_exists",
    "json_object", "json_objectagg", "json_query", "json_scalar", "json_serialize", "json_table",
    "json_value", "lateral", "leading", "least", "left", "like", "limit", "localtime",
    "localtimestamp", "merge_action", "national", "natural", "nchar", "none", "normalize", "not",
    "notnull", "null", "nullif", "numeric", "offset", "on", "only", "or", "order", "out", "outer",
    "overlaps", "overlay", "placing", "position", "precision", "primary", "real", "references",
    "returning", "right", "row", "select", "session_user", "setof", "similar", "smallint", "some",
    "substring", "symmetric", "system_user", "table", "tablesample", "then", "time", "timestamp",
    "to", "trailing", "treat", "trim", "true", "union", "unique", "user", "using", "values",
    "varchar", "variadic", "verbose", "when", "where", "window", "with", "xmlattributes",
    "xmlconcat", "xmlelement", "xmlexists", "xmlforest", "xmlnamespaces", "xmlparse", "xmlpi",
    "xmlroot", "xmlserialize", "xmltable",
];

/// The name the text gives the node: `HashAggregate` for a hashed
/// Aggregate, `Hash Left Join`, `Parallel Seq Scan`, `Index Scan Backward`.
fn operation(object: &Map<String, Value>) -> String {
    let node_type = text_of(object, "Node Type").unwrap_or("Unknown");
    let mut name = match node_type {
        "Aggregate" => match text_of(object, "Strategy") {
            Some("Sorted") => "GroupAggregate",
            Some("Hashed") => "HashAggregate",
            Some("Mixed") => "MixedAggregate",
            _ => "Aggregate",
        }
        .to_owned(),
        // `HashSetOp Except`, `SetOp Intersect All`.
        "SetOp" => {
            let name = match text_of(object, "Strategy") {
                Some("Hashed") => "HashSetOp",
                _ => "SetOp",
            };
            match text_of(object, "Command") {
                Some(command) => format!("{name} {command}"),
                None => name.to_owned(),
            }
        }
        "ModifyTable" => text_of(object, "Operation").unwrap_or(node_type).to_owned(),
        // An update or delete the foreign server does itself.
        "Foreign Scan" => match text_of(object, "Operation") {
            Some(operation) if operation != "Select" => format!("Foreign {operation}"),
            _ => node_type.to_owned(),
        },
        "Custom Scan" => match text_of(object, "Custom Plan Provider") {
            Some(provider) => format!("Custom Scan ({provider})"),
            None => node_type.to_owned(),
        },
        other => other.to_owned(),
    };
    if let Some(partial) = text_of(object, "Partial Mode").filter(|mode| *mode != "Simple") {
        name = format!("{partial} {name}");
    }
    if let Some(join) = text_of(object, "Join Type").filter(|join| *join != "Inner") {
        name = match name.strip_suffix(" Join") {
            Some(stem) => format!("{stem} {join} Join"),
            None => format!("{name} {join} Join"),
        };
    }
    if object.get("Async Capable") == Some(&Value::Bool(true)) {
        name = format!("Async {name}");
    }
    if object.get("Parallel Aware") == Some(&Value::Bool(true)) {
        name = format!("Parallel {name}");
    }
    if text_of(object, "Scan Direction") == Some("Backward") {
        name.push_str(" Backward");
    }
    name
}

/// An identifier as the text writes it: quoted unless it is lower case
/// letters, digits and `_` not starting with a digit (`$` is not plain),
/// and not a keyword PostgreSQL reserves in any way.
fn quoted(name: &str) -> String {
    let mut chars = name.chars();
    let plain = chars
        .next()
        .is_some_and(|first| first.is_ascii_lowercase() || first == '_')
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        && RESERVED.binary_search(&name).is_err();
    if plain {
        name.to_owned()
    } else {
        format!("\"{}\"", name.replace('"', "\"\""))
    }
}

/// "using orders_pkey on public.orders o", as the text writes what a node
/// reads. A Bitmap Index Scan has only its index: "on orders_pkey".
fn target(object: &Map<String, Value>) -> String {
    let index = text_of(object, "Index Name").map(quoted);
    if text_of(object, "Node Type") == Some("Bitmap Index Scan") {
        return index.map(|index| format!("on {index}")).unwrap_or_default();
    }
    let alias = text_of(object, "Alias");
    let schema = text_of(object, "Schema");
    let named = text_of(object, "Relation Name")
        .or_else(|| text_of(object, "Function Name"))
        .map(|name| match schema {
            Some(schema) => format!("{}.{}", quoted(schema), quoted(name)),
            None => quoted(name),
        })
        .or_else(|| unqualified(object).map(quoted));
    let named_bare = text_of(object, "Relation Name")
        .or_else(|| text_of(object, "Function Name"))
        .or_else(|| unqualified(object));
    let on = match (named, alias) {
        (Some(named), Some(alias)) if Some(alias) != named_bare => {
            Some(format!("on {named} {}", quoted(alias)))
        }
        (Some(named), _) => Some(format!("on {named}")),
        (None, Some(alias)) => Some(format!("on {}", quoted(alias))),
        (None, None) => None,
    };
    let using = index.map(|index| format!("using {index}"));
    [using, on]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" ")
}

/// The name a node reads by that has no schema: a CTE's, a table
/// function's (`xmltable`, `json_table`), a trigger's transition table's.
fn unqualified(object: &Map<String, Value>) -> Option<&str> {
    ["CTE Name", "Table Function Name", "Tuplestore Name"]
        .iter()
        .find_map(|key| text_of(object, key))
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
        .filter(|(name, value)| {
            !READ.contains(&name.as_str())
                && !FIRST.contains(&name.as_str())
                && !(WHEN_TRUE.contains(&name.as_str()) && **value == Value::Bool(false))
        })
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

/// The text's planning `Memory:` line (PostgreSQL 17+, `MEMORY`). The JSON
/// counts bytes, the text kilobytes, rounded up.
fn memory_line(object: &Map<String, Value>) -> Option<String> {
    let kilobytes = |key: &str| object.get(key)?.as_u64().map(|bytes| bytes.div_ceil(1024));
    Some(format!(
        "used={}kB  allocated={}kB",
        kilobytes("Memory Used")?,
        kilobytes("Memory Allocated")?
    ))
}

/// The text's `Buffers:` line: each group with the counts that are not 0.
fn buffers_line(object: &Map<String, Value>) -> Option<String> {
    let groups = [
        (
            "shared",
            [
                "Shared Hit Blocks",
                "Shared Read Blocks",
                "Shared Dirtied Blocks",
                "Shared Written Blocks",
            ],
        ),
        (
            "local",
            [
                "Local Hit Blocks",
                "Local Read Blocks",
                "Local Dirtied Blocks",
                "Local Written Blocks",
            ],
        ),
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
    let temp: Vec<String> = [
        ("read", "Temp Read Blocks"),
        ("written", "Temp Written Blocks"),
    ]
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
