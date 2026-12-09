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
    /// Reads a plan `EXPLAIN` wrote as text. `None` when `text` is empty or
    /// in another EXPLAIN format (JSON, YAML, XML).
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
        assert_eq!(
            plan.nodes[3].property("Rows Removed by Filter"),
            Some("2381796")
        );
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
        assert_eq!(
            plan.notes,
            [
                Property {
                    name: "Planning".to_owned(),
                    value: String::new()
                },
                Property {
                    name: "Buffers".to_owned(),
                    value: "shared hit=12".to_owned()
                },
            ]
        );
    }

    #[test]
    fn an_estimate_has_no_actual_numbers() {
        let plan = Plan::from_text(ESTIMATE).unwrap();
        assert_eq!(plan.nodes.len(), 6);
        assert!(plan.nodes.iter().all(|node| node.actual.is_none()));
        assert_eq!(plan.nodes[0].estimate.unwrap().total_cost, 48210.61);
        assert_eq!(plan.planning_ms, None);
    }

    #[test]
    fn a_quoted_newline_stays_inside_its_property() {
        for second in ["b'::text)", "      b'::text)"] {
            let text = format!(
                "Seq Scan on t  (cost=0.00..1.00 rows=1 width=4)\n  Filter: (body = 'a\n{second}\n  ->  Hash  (cost=0.00..1.00 rows=1 width=4)\n"
            );
            let plan = Plan::from_text(&text).unwrap();
            assert_eq!(plan.nodes.len(), 2);
            assert_eq!(plan.nodes[1].operation, "Hash");
            assert_eq!(
                plan.nodes[0].property("Filter"),
                Some(format!("(body = 'a\n{second}").as_str())
            );
            assert!(plan.notes.is_empty());
        }
    }

    const TAIL: &str = "  ->  Hash  (cost=0.00..1.00 rows=1 width=4)\n        ->  Seq Scan on u  (cost=0.00..1.00 rows=1 width=4)\nPlanning Time: 0.1 ms\nExecution Time: 0.2 ms\n";

    fn scan_with(filter: &str) -> Plan {
        let head = "Seq Scan on t  (cost=0.00..1.00 rows=1 width=4)\n";
        Plan::from_text(&format!("{head}{filter}{TAIL}")).unwrap()
    }

    #[test]
    fn an_apostrophe_in_a_quoted_identifier_closes_nothing() {
        let plan = scan_with("  Filter: (\"it's\" > 0)\n");
        assert_eq!(plan.nodes.len(), 3);
        assert_eq!(plan.nodes[0].property("Filter"), Some("(\"it's\" > 0)"));
        assert_eq!(
            (plan.planning_ms, plan.execution_ms),
            (Some(0.1), Some(0.2))
        );
    }

    #[test]
    fn an_escaped_quote_in_a_multi_line_constant_is_kept() {
        let plan = scan_with("  Filter: (body = 'it''s\nb'::text)\n");
        assert_eq!(plan.nodes.len(), 3);
        assert_eq!(
            plan.nodes[0].property("Filter"),
            Some("(body = 'it''s\nb'::text)")
        );
        assert_eq!(
            (plan.planning_ms, plan.execution_ms),
            (Some(0.1), Some(0.2))
        );
    }

    #[test]
    fn a_quote_that_never_closes_falls_back_to_lines() {
        let plan = scan_with("  Filter: (body = 'a)\n");
        assert_eq!(plan.nodes.len(), 3);
        assert_eq!(plan.nodes[0].property("Filter"), Some("(body = 'a)"));
        assert_eq!(
            (plan.planning_ms, plan.execution_ms),
            (Some(0.1), Some(0.2))
        );
    }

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
                (
                    "Index Scan",
                    "using customers_pkey on customers c",
                    2,
                    Some(2)
                ),
            ]
        );
        assert_eq!(
            plan.nodes[1].label.as_deref(),
            Some("InitPlan 1 (returns $0)")
        );
        assert_eq!(plan.nodes[3].label.as_deref(), Some("SubPlan 2"));
        assert_eq!(plan.nodes[2].label, None);
        assert!(plan.nodes[3].never_executed);
        assert_eq!(plan.nodes[3].actual, None);
        assert_eq!(
            plan.nodes[3].property("Index Cond"),
            Some("(id = o.customer_id)")
        );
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
            [
                "Trigger for constraint orders_customer_fk",
                "JIT",
                "Functions",
                "Options"
            ]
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
        assert_eq!(json.notes, text.notes);
        assert_eq!(
            json.nodes[2].property("Hash Cond"),
            Some("(c.publisher_id = p.id)")
        );
        assert_eq!(json.nodes[1].property("Group Key"), Some("p.name"));
        assert_eq!(json.nodes[0].property("Sort Key"), Some("(count(*)) DESC"));
        assert_eq!(
            json.nodes[0].property("Buffers"),
            Some("shared hit=12212 read=19190")
        );
        assert_eq!(
            json.nodes[3].property("Rows Removed by Filter"),
            Some("2381796")
        );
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
            node(
                r#""Node Type": "Seq Scan", "Parallel Aware": true, "Relation Name": "orders", "Alias": "orders""#
            ),
            "Parallel Seq Scan | on orders"
        );
        assert_eq!(
            node(
                r#""Node Type": "Index Only Scan", "Scan Direction": "Backward", "Index Name": "orders_pkey", "Relation Name": "orders", "Alias": "o""#
            ),
            "Index Only Scan Backward | using orders_pkey on orders o"
        );
        assert_eq!(
            node(
                r#""Node Type": "ModifyTable", "Operation": "Update", "Relation Name": "orders", "Alias": "orders""#
            ),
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
        assert_eq!(
            node(r#""Node Type": "Bitmap Index Scan", "Index Name": "orders_customer_idx""#),
            "Bitmap Index Scan | on orders_customer_idx"
        );
        assert_eq!(
            node(
                r#""Node Type": "Seq Scan", "Schema": "public", "Relation Name": "orders", "Alias": "o""#
            ),
            "Seq Scan | on public.orders o"
        );
        assert_eq!(
            node(
                r#""Node Type": "Seq Scan", "Schema": "public", "Relation Name": "orders", "Alias": "orders""#
            ),
            "Seq Scan | on public.orders"
        );
        assert_eq!(
            node(
                r#""Node Type": "Function Scan", "Schema": "pg_catalog", "Function Name": "generate_series", "Alias": "g""#
            ),
            "Function Scan | on pg_catalog.generate_series g"
        );
        assert_eq!(
            node(r#""Node Type": "Values Scan", "Alias": "*VALUES*""#),
            r#"Values Scan | on "*VALUES*""#
        );
        assert_eq!(
            node(r#""Node Type": "Subquery Scan", "Alias": "*SELECT* 1""#),
            r#"Subquery Scan | on "*SELECT* 1""#
        );
        assert_eq!(
            node(r#""Node Type": "Seq Scan", "Relation Name": "Or\"ders", "Alias": "x""#),
            r#"Seq Scan | on "Or""ders" x"#
        );
        assert_eq!(
            node(r#""Node Type": "Foreign Scan", "Parallel Aware": true, "Async Capable": true"#),
            "Parallel Async Foreign Scan | "
        );
    }

    #[test]
    fn json_leaves_out_flags_the_text_writes_only_when_true() {
        let text = r#"[{"Plan": {"Node Type": "Hash Join", "Inner Unique": false, "Single Copy": false, "Disabled": false, "Startup Cost": 0, "Total Cost": 1, "Plan Rows": 1, "Plan Width": 4}}]"#;
        assert!(
            Plan::from_json(text).unwrap().nodes[0]
                .properties
                .is_empty()
        );
        let text = text.replace("false", "true");
        let plan = Plan::from_json(&text).unwrap();
        assert_eq!(plan.nodes[0].properties.len(), 3);
    }

    #[test]
    fn json_notes_are_what_the_text_writes() {
        let json = r#"[{"Plan": {"Node Type": "Seq Scan", "Relation Name": "t", "Alias": "t", "Startup Cost": 0.0, "Total Cost": 1.0, "Plan Rows": 1, "Plan Width": 4},
            "Planning": {"Shared Hit Blocks": 0, "Shared Read Blocks": 0, "Local Hit Blocks": 0, "Temp Read Blocks": 0},
            "Planning Time": 0.1,
            "Triggers": [
              {"Trigger Name": "RI_ConstraintTrigger_c_1", "Constraint Name": "orders_customer_fk", "Relation": "orders", "Time": 0.412, "Calls": 1},
              {"Trigger Name": "audit_trg", "Relation": "orders", "Time": 0.1, "Calls": 2}
            ],
            "JIT": {"Functions": 4, "Options": {"Inlining": false, "Optimization": false, "Expressions": true, "Deforming": true},
              "Timing": {"Generation": {"Deform": 0.1, "Total": 0.5}, "Inlining": 0.0, "Optimization": 0.4, "Emission": 3.2, "Total": 4.1}},
            "Execution Time": 1.0}]"#;
        let text = "Seq Scan on t  (cost=0.00..1.00 rows=1 width=4)
Planning Time: 0.1 ms
Trigger for constraint orders_customer_fk: time=0.412 calls=1
Trigger audit_trg: time=0.100 calls=2
JIT:
  Functions: 4
  Options: Inlining false, Optimization false, Expressions true, Deforming true
  Timing: Generation 0.500 ms (Deform 0.100 ms), Inlining 0.000 ms, Optimization 0.400 ms, Emission 3.200 ms, Total 4.100 ms
Execution Time: 1.0 ms
";
        let (json, text) = (
            Plan::from_json(json).unwrap(),
            Plan::from_text(text).unwrap(),
        );
        assert_eq!(json.notes, text.notes);
        assert_eq!(json.notes.len(), 6);
        // A key the reader does not know stays as JSON.
        let other = r#"[{"Plan": {"Node Type": "Result"}, "Mystery": {"a": 1}}]"#;
        let plan = Plan::from_json(other).unwrap();
        assert_eq!(plan.notes[0].name, "Mystery");
    }

    #[test]
    fn worker_buffers_do_not_replace_the_nodes_own() {
        let head = "Parallel Seq Scan on t  (cost=0.00..1.00 rows=1 width=4) (actual time=0.1..1.0 rows=1 loops=3)
";
        let own = "  Buffers: shared hit=300
";
        let workers = "  Worker 0:  actual time=0.1..0.9 rows=1 loops=1
    Buffers: shared hit=100
  Worker 1:  actual time=0.1..0.9 rows=1 loops=1
    Buffers: shared hit=100
";
        for body in [format!("{own}{workers}"), format!("{workers}{own}")] {
            let plan = Plan::from_text(&format!("{head}{body}")).unwrap();
            let node = &plan.nodes[0];
            assert_eq!(
                node.buffers,
                Some(Buffers {
                    shared_hit: 300,
                    shared_read: 0
                })
            );
            // The workers' lines stay among the node's lines, as written.
            let names: Vec<&str> = node.properties.iter().map(|p| p.name.as_str()).collect();
            assert_eq!(names.len(), 5, "{names:?}");
            assert_eq!(names.iter().filter(|name| **name == "Buffers").count(), 3);
        }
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
        for text in [
            "",
            "[]",
            "[{}]",
            "{\"Plan\": 3}",
            "not json",
            "[{\"Plan\": {}}]",
            "[{\"Plan\": {\"Node Type\": 3}}]",
        ] {
            assert_eq!(Plan::from_json(text), None, "{text:?}");
        }
    }

    #[test]
    fn json_of_the_wrong_shape_never_panics() {
        for text in [
            r#"[{"Plan": {"Node Type": 5, "Plans": 3, "Actual Loops": "x", "Plan Width": "4", "Shared Hit Blocks": "7"}}]"#,
            r#"[{"Plan": {"Plans": [1, null, {"Plans": [[]]}], "Subplan Name": 2}}]"#,
            r#"[{"Plan": {}, "Planning Time": "fast", "Triggers": {"a": [1, {"b": null}]}}]"#,
            r#"[[{"Plan": {}}]]"#,
            "null",
        ] {
            let _ = Plan::from_json(text);
        }
    }
}
