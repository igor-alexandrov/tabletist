//! SQLite's `EXPLAIN QUERY PLAN`: a row per step, with its id, its
//! parent's id (0 at the top) and SQLite's words for it. Read into a
//! [`Plan`] with no numbers, and drawn as text the way SQLite's own shell
//! draws it.

use super::{Engine, Node, Plan, ResultPlan};
use crate::{ColumnMeta, Value};

/// The columns SQLite answers `EXPLAIN QUERY PLAN` with. The third holds
/// numbers in recent versions that SQLite does not document: not read.
const COLUMNS: [&str; 4] = ["id", "parent", "notused", "detail"];

/// Reads a statement's rows as SQLite's plan: its four columns by name, an
/// id and a parent that are whole numbers, and words for each step.
pub(super) fn read_result(
    columns: &[ColumnMeta],
    rows: &[Vec<Value>],
    truncated: bool,
) -> ResultPlan {
    let named = columns.len() == COLUMNS.len()
        && columns
            .iter()
            .zip(COLUMNS)
            .all(|(column, name)| column.name == name);
    if !named || rows.is_empty() {
        return ResultPlan::None;
    }
    if truncated {
        return ResultPlan::Cut;
    }
    let mut steps = Vec::with_capacity(rows.len());
    for row in rows {
        match row.as_slice() {
            [Value::Int(id), Value::Int(parent), _, Value::Text(detail)] => {
                steps.push(Step {
                    id: *id,
                    parent: *parent,
                    detail,
                });
            }
            _ => return ResultPlan::None,
        }
    }
    let plan = read(&steps);
    let text = drawn(&plan);
    ResultPlan::Plan { plan, text }
}

/// One row of the plan.
struct Step<'a> {
    id: i64,
    parent: i64,
    detail: &'a str,
}

/// The steps as a tree: each under the step whose id is its parent, in the
/// order SQLite wrote them. A step whose parent is not among them (0) is
/// at the top; so is one only a loop of parents reaches, so none is lost.
fn read(steps: &[Step<'_>]) -> Plan {
    let mut plan = Plan {
        engine: Engine::Sqlite,
        ..Plan::default()
    };
    let mut placed = vec![false; steps.len()];
    let top = |step: &Step<'_>| !steps.iter().any(|other| other.id == step.parent);
    for at in 0..steps.len() {
        if !placed[at] && top(&steps[at]) {
            place(steps, &mut placed, at, None, &mut plan.nodes);
        }
    }
    while let Some(at) = placed.iter().position(|placed| !placed) {
        place(steps, &mut placed, at, None, &mut plan.nodes);
    }
    plan.measure()
}

/// Puts step `at` under the node `parent`, and its own steps under it.
fn place(
    steps: &[Step<'_>],
    placed: &mut [bool],
    at: usize,
    parent: Option<usize>,
    nodes: &mut Vec<Node>,
) {
    placed[at] = true;
    let index = nodes.len();
    let (operation, target) = split(steps[at].detail);
    let depth = parent.map_or(0, |parent| nodes[parent].depth + 1);
    nodes.push(Node {
        operation,
        target,
        parent,
        depth,
        ..Node::default()
    });
    if let Some(parent) = parent {
        nodes[parent].children.push(index);
    }
    let id = steps[at].id;
    for child in 0..steps.len() {
        if !placed[child] && steps[child].parent == id {
            place(steps, placed, child, Some(index), nodes);
        }
    }
}

/// A step's words as the tree shows them: `SCAN` and `SEARCH` apart from
/// what they read ("c USING COVERING INDEX …"), any other step whole.
fn split(detail: &str) -> (String, String) {
    for verb in ["SCAN", "SEARCH"] {
        if let Some(rest) = detail
            .strip_prefix(verb)
            .and_then(|rest| rest.strip_prefix(' '))
        {
            return (verb.to_owned(), rest.to_owned());
        }
    }
    (detail.to_owned(), String::new())
}

/// The plan as SQLite's shell draws it, for Raw and Copy plan:
///
/// ```text
/// QUERY PLAN
/// |--LIST SUBQUERY 1
/// |  `--SCAN oi
/// `--SEARCH b USING INTEGER PRIMARY KEY (rowid=?)
/// ```
fn drawn(plan: &Plan) -> String {
    let mut text = String::from("QUERY PLAN");
    for (at, node) in plan.nodes.iter().enumerate() {
        text.push('\n');
        let mut above = Vec::new();
        let mut up = node.parent;
        while let Some(parent) = up {
            above.push(parent);
            up = plan.nodes[parent].parent;
        }
        for &parent in above.iter().rev() {
            text.push_str(if last(plan, parent) { "   " } else { "|  " });
        }
        text.push_str(if last(plan, at) { "`--" } else { "|--" });
        text.push_str(&node.operation);
        if !node.target.is_empty() {
            text.push(' ');
            text.push_str(&node.target);
        }
    }
    text
}

/// Whether node `at` is the last of its siblings, the top steps counting
/// as siblings.
fn last(plan: &Plan, at: usize) -> bool {
    match plan.nodes[at].parent {
        Some(parent) => plan.nodes[parent].children.last() == Some(&at),
        None => !plan.nodes[at + 1..]
            .iter()
            .any(|node| node.parent.is_none()),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::ValueKind;

    /// The Bookshop's covers by publisher, as SQLite's shell drew its
    /// plan.
    const DRAWN: &str = "QUERY PLAN
|--SEARCH c USING COVERING INDEX book_covers_book_id_kind (book_id=? AND kind=?)
|--LIST SUBQUERY 1
|  |--SCAN oi
|  `--SEARCH o USING INTEGER PRIMARY KEY (rowid=?)
|--SEARCH b USING INTEGER PRIMARY KEY (rowid=?)
|--REUSE LIST SUBQUERY 1
|--SEARCH p USING INTEGER PRIMARY KEY (rowid=?)
|--USE TEMP B-TREE FOR GROUP BY
`--USE TEMP B-TREE FOR ORDER BY";

    /// Its rows, as `EXPLAIN QUERY PLAN` answers them.
    const STEPS: [(i64, i64, i64, &str); 9] = [
        (
            7,
            0,
            45,
            "SEARCH c USING COVERING INDEX book_covers_book_id_kind (book_id=? AND kind=?)",
        ),
        (12, 0, 0, "LIST SUBQUERY 1"),
        (15, 12, 216, "SCAN oi"),
        (17, 12, 45, "SEARCH o USING INTEGER PRIMARY KEY (rowid=?)"),
        (36, 0, 45, "SEARCH b USING INTEGER PRIMARY KEY (rowid=?)"),
        (40, 0, 0, "REUSE LIST SUBQUERY 1"),
        (46, 0, 45, "SEARCH p USING INTEGER PRIMARY KEY (rowid=?)"),
        (49, 0, 0, "USE TEMP B-TREE FOR GROUP BY"),
        (84, 0, 0, "USE TEMP B-TREE FOR ORDER BY"),
    ];

    fn columns() -> Vec<ColumnMeta> {
        COLUMNS
            .iter()
            .map(|name| ColumnMeta {
                name: (*name).to_owned(),
                type_name: String::new(),
                kind: ValueKind::Other,
            })
            .collect()
    }

    fn rows(steps: &[(i64, i64, i64, &str)]) -> Vec<Vec<Value>> {
        steps
            .iter()
            .map(|&(id, parent, notused, detail)| {
                vec![
                    Value::Int(id),
                    Value::Int(parent),
                    Value::Int(notused),
                    Value::Text(detail.into()),
                ]
            })
            .collect()
    }

    fn plan_of(steps: &[(i64, i64, i64, &str)]) -> (Plan, String) {
        match read_result(&columns(), &rows(steps), false) {
            ResultPlan::Plan { plan, text } => (plan, text),
            other => panic!("no plan: {other:?}"),
        }
    }

    fn names(plan: &Plan) -> Vec<(&str, &str, usize, Option<usize>)> {
        plan.nodes
            .iter()
            .map(|node| (&*node.operation, &*node.target, node.depth, node.parent))
            .collect()
    }

    #[test]
    fn each_step_hangs_under_its_parent() {
        let (plan, _) = plan_of(&STEPS);
        assert_eq!(plan.engine, Engine::Sqlite);
        assert_eq!(
            names(&plan),
            [
                (
                    "SEARCH",
                    "c USING COVERING INDEX book_covers_book_id_kind (book_id=? AND kind=?)",
                    0,
                    None
                ),
                ("LIST SUBQUERY 1", "", 0, None),
                ("SCAN", "oi", 1, Some(1)),
                (
                    "SEARCH",
                    "o USING INTEGER PRIMARY KEY (rowid=?)",
                    1,
                    Some(1)
                ),
                ("SEARCH", "b USING INTEGER PRIMARY KEY (rowid=?)", 0, None),
                ("REUSE LIST SUBQUERY 1", "", 0, None),
                ("SEARCH", "p USING INTEGER PRIMARY KEY (rowid=?)", 0, None),
                ("USE TEMP B-TREE FOR GROUP BY", "", 0, None),
                ("USE TEMP B-TREE FOR ORDER BY", "", 0, None),
            ]
        );
        assert_eq!(plan.nodes[1].children, [2, 3]);
    }

    #[test]
    fn a_step_has_no_numbers_and_nothing_is_marked_or_folded() {
        let (plan, _) = plan_of(&STEPS);
        assert!(plan.shape_only());
        assert!(!plan.analyzed());
        assert!(!plan.timed);
        assert_eq!(plan.total, 0.0);
        assert_eq!(plan.hottest, None);
        for node in 0..plan.nodes.len() {
            assert_eq!(plan.nodes[node].estimate, None);
            assert!(!plan.far_off(node));
            assert!(!plan.starts_folded(node));
        }
    }

    #[test]
    fn the_text_is_drawn_as_sqlite_s_shell_draws_it() {
        let (_, text) = plan_of(&STEPS);
        assert_eq!(text, DRAWN);
    }

    #[test]
    fn a_parent_drawn_last_keeps_no_rule_down_its_children() {
        let (_, text) = plan_of(&[
            (2, 0, 0, "CO-ROUTINE recent"),
            (6, 2, 216, "SCAN orders"),
            (22, 2, 0, "USE TEMP B-TREE FOR ORDER BY"),
            (34, 0, 0, "MERGE (UNION ALL)"),
            (36, 34, 0, "LEFT"),
            (38, 36, 216, "SCAN authors"),
        ]);
        assert_eq!(
            text,
            "QUERY PLAN
|--CO-ROUTINE recent
|  |--SCAN orders
|  `--USE TEMP B-TREE FOR ORDER BY
`--MERGE (UNION ALL)
   `--LEFT
      `--SCAN authors"
        );
    }

    #[test]
    fn a_step_whose_parent_is_missing_or_a_loop_is_kept_at_the_top() {
        let (plan, _) = plan_of(&[
            (3, 99, 0, "SCAN a"),
            (5, 6, 0, "SCAN b"),
            (6, 5, 0, "SCAN c"),
        ]);
        assert_eq!(
            names(&plan),
            [
                ("SCAN", "a", 0, None),
                ("SCAN", "b", 0, None),
                ("SCAN", "c", 1, Some(1)),
            ]
        );
    }

    #[test]
    fn only_steps_in_sqlite_s_four_columns_are_a_plan() {
        let rows = rows(&STEPS);
        assert_eq!(read_result(&columns(), &rows, true), ResultPlan::Cut);
        assert_eq!(read_result(&columns(), &[], false), ResultPlan::None);
        let mut renamed = columns();
        renamed[3].name = "details".to_owned();
        assert_eq!(read_result(&renamed, &rows, false), ResultPlan::None);
        assert_eq!(read_result(&columns()[..3], &rows, false), ResultPlan::None);
        // A row of another shape: a text id, or no words.
        let mut odd = rows.clone();
        odd[1][0] = Value::Text("12".into());
        assert_eq!(read_result(&columns(), &odd, false), ResultPlan::None);
        let mut odd = rows;
        odd[0][3] = Value::Null;
        assert_eq!(read_result(&columns(), &odd, false), ResultPlan::None);
    }
}
