//! A query plan as PostgreSQL, MySQL or DuckDB writes it, read from
//! `EXPLAIN`'s text or JSON into one tree, with the numbers the plan view
//! shows: each node's own time or cost, the node that takes most of it,
//! and estimates that are far off. SQLite's `EXPLAIN QUERY PLAN` is read
//! into the same tree, its steps alone.

mod duck;
mod explain;
mod json;
mod mariadb;
mod mysql;
mod sqlite;
mod text;

use crate::{ColumnMeta, Value};

pub use duck::{FILES, FILES_READ, ROW_GROUPS_SCANNED, ROW_GROUPS_TO_SCAN, ROWS_SCANNED};
pub use explain::{Explain, acts_when_prepared, analyzes, explained, is_explain};
pub use mariadb::{
    FILTERED, HAVING, INDEX_CONDITION, KEPT, POSSIBLE_KEYS, ROWS_EXAMINED, ROWS_READ,
};
pub use mysql::{AS_WRITTEN, CONDITION};

/// How far off an estimate must be, either way, to be marked.
pub const FAR_OFF: f64 = 10.0;

/// A branch under this share of the plan's weight starts folded.
const FOLD_BELOW: f64 = 0.02;

/// Whose plan it is: whose words its steps are in, and what it says.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Engine {
    /// Each node with its estimates, and with its times when analyzed.
    #[default]
    Postgres,
    /// No planning time, buffers or widths; no estimate for a sort or a
    /// temporary table; each step's line kept as [`AS_WRITTEN`].
    MySql,
    /// Each step's words alone: no costs, rows or times.
    Sqlite,
    /// Times and costs only for tables and sorts, each its own; pages
    /// for buffers; no widths; each table's filtered share as
    /// [`FILTERED`].
    MariaDb,
    /// No costs, widths, planning time or buffers: an estimate is its rows
    /// alone (its costs 0). Analyzed, the time the run took and the bytes
    /// it read.
    DuckDb,
}

impl Engine {
    /// The engine whose plans a session on `driver` gets, its server
    /// having named itself `version` (`MySQL 8.4.3`), or `None` where the
    /// plan view reads none of them: a MySQL session whose version is not
    /// known yet may be MySQL or MariaDB.
    pub fn of(driver: crate::Driver, version: Option<&str>) -> Option<Self> {
        use crate::Driver;
        match (driver, version) {
            (Driver::Postgres, _) => Some(Self::Postgres),
            (Driver::Sqlite, _) => Some(Self::Sqlite),
            (Driver::Files, _) => Some(Self::DuckDb),
            (Driver::MySql, Some(version)) if version.starts_with("MariaDB") => Some(Self::MariaDb),
            (Driver::MySql, Some(_)) => Some(Self::MySql),
            (Driver::MySql | Driver::BigQuery | Driver::Redis | Driver::ClickHouse, _) => None,
        }
    }

    /// Whether a write Explain analyze measures can be rolled back whole,
    /// so that the question before it may offer Run and roll back. Not on
    /// MySQL or MariaDB: a rollback leaves MyISAM (and MariaDB's Aria)
    /// tables and AUTO_INCREMENT changed.
    pub fn rolls_back(self) -> bool {
        match self {
            Self::Postgres => true,
            // A Files connection is never asked: its scripts only read.
            Self::MySql | Self::Sqlite | Self::MariaDb | Self::DuckDb => false,
        }
    }
}

/// One plan.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Plan {
    pub engine: Engine,
    /// Every node in pre-order: the root first, each node before its
    /// children, each child after its elder siblings' whole branches.
    pub nodes: Vec<Node>,
    pub planning_ms: Option<f64>,
    pub execution_ms: Option<f64>,
    /// What the run read from its files (DuckDB's).
    pub bytes_read: Option<u64>,
    /// The plan's lines other than its two times (triggers, JIT, the
    /// planner's buffers), as written.
    pub notes: Vec<Property>,
    /// Whether nodes are weighed by time (`ANALYZE` with timing) or by
    /// cost. Set by `measure`.
    pub timed: bool,
    /// The weights of all nodes together. Set by `measure`.
    pub total: f64,
    /// The node with the largest weight, when any weighs anything; a tie
    /// goes to the later node. Set by `measure`.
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
    fn measure(mut self) -> Plan {
        // A number that is not finite (a loop count gone wild) weighs nothing.
        let finite = |number: f64| Some(number).filter(|number| number.is_finite());
        let spent = |node: &Node| node.actual.and_then(Actual::spent_ms).and_then(finite);
        let cost = |node: &Node| {
            node.estimate
                .and_then(|estimate| finite(estimate.total_cost))
        };
        let count = self.nodes.len();
        // Wall time: under a Gather the loops are the leader's and each
        // worker's, so time x loops is CPU time. The divisor is carried
        // down to every node below, up to a nested Gather's own.
        let mut divisor = vec![1.0_f64; count];
        // Cost: an inner child of a Nested Loop is costed per run, and runs
        // up to once per outer row; carried down its branch, but not below
        // a Materialize, which runs its child once.
        let mut runs = vec![1.0_f64; count];
        // How many times each node runs under its parent: the runs of a
        // Nested Loop's inner side, else 1.
        let mut edge_runs = vec![1.0_f64; count];
        for at in 0..count {
            let node = &self.nodes[at];
            if let Some(parent) = node.parent {
                let parent_node = &self.nodes[parent];
                divisor[at] = if !is_gather(parent_node) || node.label.is_some() {
                    // A Gather's own labelled children (its InitPlans) run
                    // in the leader alone.
                    divisor[parent]
                } else {
                    self.gather_divisor(parent)
                };
                if let Some(rows) = self.inner_runs(parent, at) {
                    edge_runs[at] = rows;
                }
                runs[at] = if parent_node.operation == "Materialize" {
                    1.0
                } else {
                    finite(runs[parent] * edge_runs[at]).unwrap_or(runs[parent])
                };
            }
        }
        let wall = |at: usize| spent(&self.nodes[at]).map(|ms| ms / divisor[at]);
        // A step with no numbers of its own (MySQL's Hash) passes its
        // children's time up to its parent.
        let wall_through = |at: usize| -> Option<f64> {
            let mut through = vec![at];
            let mut sum: Option<f64> = None;
            while let Some(at) = through.pop() {
                let node = &self.nodes[at];
                match wall(at) {
                    Some(ms) => *sum.get_or_insert(0.0) += ms,
                    None if node.actual.is_none() && !node.never_executed => {
                        through.extend(&node.children);
                    }
                    None => {}
                }
            }
            sum
        };
        // The subplans each node holds the time of, besides its children's:
        // the CTE it scans, and the InitPlans it ran by reading them.
        let mut reads: Vec<Vec<usize>> = (0..count)
            .map(|at| self.cte_read(at).into_iter().collect())
            .collect();
        for (initplan, readers) in self.initplan_readers() {
            for reader in readers {
                reads[reader].push(initplan);
            }
        }
        let mut left: Vec<Option<f64>> = vec![None; count];
        let mut measures: Vec<(Option<f64>, Option<f64>)> = Vec::with_capacity(count);
        for (at, node) in self.nodes.iter().enumerate() {
            let own_ms = wall(at);
            // An InitPlan's or CTE's time is in the node that reads it,
            // except a Gather's InitPlans, which the Gather itself runs.
            let below_ms: f64 = node
                .children
                .iter()
                .filter(|&&child| {
                    let label = self.nodes[child].label.as_deref().unwrap_or("");
                    !(label.starts_with("CTE ")
                        || (label.starts_with("InitPlan") && !is_gather(node)))
                })
                .filter_map(|&child| wall_through(child))
                .sum();
            // A reader keeps what it did, not the subplan it read: a
            // subplan's time is shared out over its readers, first come
            // first, as long as it lasts.
            let mut own_left = own_ms.map(|own| (own - below_ms).max(0.0));
            if let Some(own) = own_left.as_mut() {
                for &subplan in &reads[at] {
                    let left = left[subplan].get_or_insert_with(|| wall(subplan).unwrap_or(0.0));
                    let taken = own.min(*left);
                    *left -= taken;
                    *own -= taken;
                }
            }
            let self_ms = if node.never_executed {
                Some(0.0)
            } else {
                own_left.and_then(finite)
            };
            // A child with no estimate (MySQL's Hash) passes its
            // children's cost up, as with time.
            let mut below_cost = 0.0;
            let mut through: Vec<(usize, f64)> =
                node.children.iter().map(|&child| (child, 1.0)).collect();
            while let Some((child, times)) = through.pop() {
                let times = times * edge_runs[child];
                match cost(&self.nodes[child]) {
                    Some(own) => below_cost += own * times,
                    None => through.extend(
                        self.nodes[child]
                            .children
                            .iter()
                            .map(|&below| (below, times)),
                    ),
                }
            }
            let self_cost =
                cost(node).and_then(|own| finite((own - below_cost).max(0.0) * runs[at]));
            measures.push((self_ms, self_cost));
        }
        for (node, (self_ms, self_cost)) in self.nodes.iter_mut().zip(measures) {
            node.self_ms = self_ms;
            node.self_cost = self_cost;
        }
        self.timed = self.nodes.iter().any(|node| spent(node).is_some());
        let weights: Vec<f64> = (0..self.nodes.len())
            .map(|node| self.weight(node))
            .collect();
        self.total = finite(weights.iter().sum()).unwrap_or(0.0);
        self.hottest = (0..weights.len())
            .filter(|&node| weights[node] > 0.0)
            .max_by(|&left, &right| weights[left].total_cmp(&weights[right]));
        self
    }

    /// How many times `child` runs under `parent` when `parent` is a Nested
    /// Loop (of any join type) and `child` its inner side: once per outer
    /// row at most (not for a Materialize), and no more than the loop's own cost allows
    /// (`loop - outer` over the inner's cost), which covers a Memoize.
    fn inner_runs(&self, parent: usize, child: usize) -> Option<f64> {
        let parent_node = &self.nodes[parent];
        // PostgreSQL's "Nested Loop Left Join", MySQL's "Nested loop
        // inner join".
        if !parent_node.operation.starts_with("Nested Loop")
            && !parent_node.operation.starts_with("Nested loop")
        {
            return None;
        }
        let mut sides = parent_node
            .children
            .iter()
            .filter(|&&side| self.nodes[side].label.is_none());
        let outer = &self.nodes[*sides.next()?];
        let inner = *sides.next()?;
        // A Materialize is cheap to rescan: most of the loop's cost is the
        // loop's own work of comparing, so its side is not scaled.
        if inner != child || self.nodes[inner].operation == "Materialize" {
            return None;
        }
        let rows = outer.estimate?.rows;
        if !rows.is_finite() {
            return None;
        }
        let rows = rows.max(1.0);
        let costs = (
            parent_node.estimate?.total_cost,
            outer.estimate?.total_cost,
            self.nodes[inner].estimate?.total_cost,
        );
        let allowed = match costs {
            (total, outer, inner) if inner > 0.0 && total.is_finite() && outer.is_finite() => {
                (total - outer) / inner
            }
            _ => rows,
        };
        Some(rows.min(allowed.max(1.0)))
    }

    /// What a Gather's workers' children divide their time by: the loops
    /// the first of them ran per run of the Gather, else the workers launched
    /// (or planned) and the leader.
    fn gather_divisor(&self, gather: usize) -> f64 {
        let node = &self.nodes[gather];
        let loops = node
            .children
            .iter()
            .find(|&&child| self.nodes[child].label.is_none())
            .and_then(|&child| self.nodes[child].actual)
            // A rescanned Gather: its child's loops are those of every run.
            .map(|actual| actual.loops / node.actual.map_or(1.0, |own| own.loops.max(1.0)))
            .filter(|loops| loops.is_finite() && *loops >= 1.0);
        let workers = |name: &str| {
            node.property(name)
                .and_then(|value| value.trim().parse::<f64>().ok())
                .filter(|count| count.is_finite() && *count >= 0.0)
        };
        loops.unwrap_or_else(|| {
            workers("Workers Launched")
                .or_else(|| workers("Workers Planned"))
                .unwrap_or(0.0)
                + 1.0
        })
    }

    /// The node holding the CTE that `node` reads, when it is a CTE Scan.
    fn cte_read(&self, at: usize) -> Option<usize> {
        let node = &self.nodes[at];
        if node.operation != "CTE Scan" {
            return None;
        }
        let target = node.target.strip_prefix("on ")?;
        let name = match target.strip_prefix('"') {
            // Quoted: up to the closing quote, `""` standing for `"`.
            Some(quoted) => {
                let mut name = String::new();
                let mut chars = quoted.chars().peekable();
                while let Some(character) = chars.next() {
                    match (character, chars.peek()) {
                        ('"', Some('"')) => {
                            name.push('"');
                            chars.next();
                        }
                        ('"', _) => break,
                        _ => name.push(character),
                    }
                }
                name
            }
            None => target.split(' ').next()?.to_owned(),
        };
        // The CTE hangs under the query level that defines it: the scan
        // itself or one of the nodes above it. The nearest is the one the
        // scan reads, when two levels each define a CTE of that name, but
        // never the branch the search came up from: a CTE that reads a
        // CTE of its own name reads the outer one.
        let label = format!("CTE {name}");
        let (mut level, mut from) = (Some(at), None);
        while let Some(holder) = level {
            let found = self.nodes[holder].children.iter().copied().find(|&child| {
                Some(child) != from && self.nodes[child].label.as_deref() == Some(label.as_str())
            });
            if found.is_some() {
                return found;
            }
            (level, from) = (self.nodes[holder].parent, Some(holder));
        }
        None
    }

    /// Each InitPlan whose time sits in other nodes, with those nodes:
    /// PostgreSQL runs an InitPlan when a node first reads its parameter
    /// (`$0`, or `(InitPlan 1).col1` from PostgreSQL 17), so its time is in
    /// that node's. The readers are the nodes under the one it hangs under
    /// (that one too) whose lines name a parameter of its, in plan order;
    /// a reader under a Gather is the Gather, which works the parameter out
    /// for its workers. With no reader shown (a target list without
    /// VERBOSE), the node it hangs under. An InitPlan under a Gather is
    /// left out: the Gather takes it off as a child.
    fn initplan_readers(&self) -> Vec<(usize, Vec<usize>)> {
        let mut found = Vec::new();
        for (initplan, node) in self.nodes.iter().enumerate() {
            let Some(label) = node.label.as_deref() else {
                continue;
            };
            let Some(holder) = node
                .parent
                .filter(|&parent| !is_gather(&self.nodes[parent]))
            else {
                continue;
            };
            let names = initplan_parameters(label);
            if names.is_empty() {
                continue;
            }
            let own = initplan..=initplan + self.descendants(initplan);
            let mut readers: Vec<usize> = Vec::new();
            for at in holder..=holder + self.descendants(holder) {
                if own.contains(&at) || !self.names_any(at, &names) {
                    continue;
                }
                let mut reader = at;
                let mut up = Some(at);
                while let Some(above) = up.filter(|&above| above != holder) {
                    if is_gather(&self.nodes[above]) {
                        reader = above;
                    }
                    up = self.nodes[above].parent;
                }
                if !readers.contains(&reader) {
                    readers.push(reader);
                }
            }
            if readers.is_empty() {
                readers.push(holder);
            }
            found.push((initplan, readers));
        }
        found
    }

    /// Whether a line of node `at` names one of `names` as a whole
    /// parameter: `$1` is not in `$10`.
    fn names_any(&self, at: usize, names: &[String]) -> bool {
        self.nodes[at].properties.iter().any(|property| {
            let value = unquoted(&property.value);
            names.iter().any(|name| {
                value.match_indices(name.as_str()).any(|(start, _)| {
                    !value[start + name.len()..].starts_with(|c: char| c.is_ascii_digit())
                })
            })
        })
    }

    /// Whether the plan is its steps alone, with no number to show:
    /// SQLite's.
    pub fn shape_only(&self) -> bool {
        match self.engine {
            Engine::Postgres | Engine::MySql | Engine::MariaDb => false,
            Engine::Sqlite => true,
            Engine::DuckDb => false,
        }
    }

    /// Whether the plan ran (`EXPLAIN ANALYZE`): its rows are found, not
    /// guessed.
    pub fn analyzed(&self) -> bool {
        self.nodes
            .iter()
            .any(|node| node.actual.is_some() || node.never_executed)
    }

    /// What `node` is weighed by: its own time when the plan has times,
    /// else its own cost.
    pub fn weight(&self, node: usize) -> f64 {
        let node = &self.nodes[node];
        if self.timed {
            node.self_ms
        } else {
            node.self_cost
        }
        .unwrap_or(0.0)
    }

    /// `node`'s share of the plan's weight, 0 to 1.
    pub fn share(&self, node: usize) -> f64 {
        if self.total > 0.0 {
            (self.weight(node) / self.total).clamp(0.0, 1.0)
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
        Some((found / guessed).max(guessed / found)).filter(|times| times.is_finite())
    }

    /// Whether `node`'s estimate is marked: [`FAR_OFF`] times or more.
    pub fn far_off(&self, node: usize) -> bool {
        self.misestimate(node).is_some_and(|times| times >= FAR_OFF)
    }

    /// The nodes under `node`, at any depth.
    pub fn descendants(&self, node: usize) -> usize {
        // Pre-order: the branch ends at the next node as shallow or shallower.
        let depth = self.nodes[node].depth;
        self.nodes[node + 1..]
            .iter()
            .take_while(|other| other.depth > depth)
            .count()
    }

    /// Whether `node`'s branch starts folded: a branch, not the root,
    /// under 2% of the plan's weight all together, with no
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
    /// condition.
    pub fn summary(&self, node: usize) -> Summary {
        let node = &self.nodes[node];
        if !node.target.is_empty() {
            return Summary::Said(node.target.clone());
        }
        let keys = [
            "Hash Cond",
            "Merge Cond",
            "Join Filter",
            "Index Cond",
            "Sort Key",
            "Group Key",
            "Cache Key",
        ];
        keys.iter()
            .find_map(|&name| {
                let value = node.property(name)?;
                Some(match name {
                    "Group Key" => Summary::GroupedBy(value.to_owned()),
                    _ => Summary::Said(unwrapped(value).to_owned()),
                })
            })
            .unwrap_or_default()
    }
}

/// The words after a node's operation, as [`Plan::summary`] finds them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Summary {
    /// Nothing to say.
    #[default]
    None,
    /// What it reads, or its key or condition, in PostgreSQL's words.
    Said(String),
    /// The keys it groups by, `p.name`, which the view words in its
    /// language: "by p.name".
    GroupedBy(String),
}

/// Whether `node` is a Gather or a Gather Merge.
fn is_gather(node: &Node) -> bool {
    matches!(node.operation.as_str(), "Gather" | "Gather Merge")
}

/// `text` with each string constant ('…') and quoted name ("…") put
/// down as one space, quotes and all, in one pass. A doubled quote inside
/// closes and opens again, so it counts out right.
fn unquoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut open = None;
    for c in text.chars() {
        match (open, c) {
            (None, '\'' | '"') => {
                open = Some(c);
                out.push(' ');
            }
            (None, c) => out.push(c),
            (Some(quote), c) if c == quote => open = None,
            _ => {}
        }
    }
    out
}

/// What an InitPlan's readers name it by: its parameters, `$0` and `$1`
/// of `InitPlan 1 (returns $0,$1)`; from PostgreSQL 17 its name in
/// parentheses, `(InitPlan 1)` of `(InitPlan 1).col1`. None for a label
/// that is no InitPlan's.
fn initplan_parameters(label: &str) -> Vec<String> {
    let Some(rest) = label.strip_prefix("InitPlan ") else {
        return Vec::new();
    };
    match rest.split_once(" (returns ") {
        Some((_, returns)) => returns
            .trim_end_matches(')')
            .split(',')
            .map(|name| name.trim().to_owned())
            .filter(|name| name.starts_with('$'))
            .collect(),
        None => vec![format!("({label})")],
    }
}

/// `value` without one pair of parentheses round all of it:
/// `(c.publisher_id = p.id)`, but not `(count(*)) DESC`.
fn unwrapped(value: &str) -> &str {
    let Some(inner) = value
        .strip_prefix('(')
        .and_then(|rest| rest.strip_suffix(')'))
    else {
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

/// What a statement's rows are to Results.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum ResultPlan {
    /// Not a plan: the grid shows them.
    #[default]
    None,
    /// A plan, and its text as PostgreSQL wrote it (the JSON as it came),
    /// or as SQLite's shell draws SQLite's.
    Plan { plan: Plan, text: String },
    /// A text plan the row limit cut: the grid shows it, and says so.
    Cut,
}

/// Reads a statement's rows, from a session whose plans `engine` writes
/// ([`Engine::of`] it: none reads no plan), as a plan.
/// PostgreSQL answers `EXPLAIN` in one column named `QUERY PLAN`: a row
/// per line of text, or one cell of JSON. MySQL answers in one cell of a
/// column named `EXPLAIN`: the tree of `EXPLAIN ANALYZE` and `FORMAT=TREE`,
/// or `FORMAT=JSON`'s version 2; its table (plain `EXPLAIN`) is no plan
/// here. MariaDB answers `ANALYZE FORMAT=JSON` in one cell of a column
/// named `ANALYZE`, and `EXPLAIN FORMAT=JSON` in one named `EXPLAIN`.
/// SQLite answers `EXPLAIN QUERY PLAN` in four columns, a row per step,
/// and DuckDB its JSON in two. Other engines' plans are not read, even
/// under columns of those names.
pub fn read_result(
    engine: Option<Engine>,
    columns: &[ColumnMeta],
    rows: &[Vec<Value>],
    truncated: bool,
) -> ResultPlan {
    match engine {
        Some(Engine::Postgres) => {}
        Some(engine @ (Engine::MySql | Engine::MariaDb)) => {
            return read_mysql(engine, columns, rows);
        }
        Some(Engine::Sqlite) => return sqlite::read_result(columns, rows, truncated),
        Some(Engine::DuckDb) => return read_duckdb(columns, rows),
        None => return ResultPlan::None,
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

/// DuckDB answers `EXPLAIN (FORMAT JSON)` in two columns, `explain_key`
/// and `explain_value`: one row, its key `physical_plan` (or, analyzed,
/// `analyzed_plan`) and its JSON. Its plain `EXPLAIN` draws boxes in the
/// same columns: not read, the grid shows it.
fn read_duckdb(columns: &[ColumnMeta], rows: &[Vec<Value>]) -> ResultPlan {
    let ([key_column, value_column], [row]) = (columns, rows) else {
        return ResultPlan::None;
    };
    if key_column.name != "explain_key" || value_column.name != "explain_value" {
        return ResultPlan::None;
    }
    let (Some(Value::Text(key)), Some(Value::Text(text))) = (row.first(), row.get(1)) else {
        return ResultPlan::None;
    };
    match duck::read(key, text).map(Plan::measure) {
        Some(plan) => ResultPlan::Plan {
            plan,
            text: text.to_string(),
        },
        None => ResultPlan::None,
    }
}

/// MySQL's one cell under `EXPLAIN`, or MariaDB's under `ANALYZE` (its
/// `ANALYZE FORMAT=JSON`) or `EXPLAIN` (its `EXPLAIN FORMAT=JSON`), read
/// as a plan.
fn read_mysql(engine: Engine, columns: &[ColumnMeta], rows: &[Vec<Value>]) -> ResultPlan {
    let ([column], [row]) = (columns, rows) else {
        return ResultPlan::None;
    };
    // MariaDB's ANALYZE FORMAT=JSON comes under ANALYZE, its EXPLAIN
    // FORMAT=JSON under EXPLAIN; MySQL's every plan under EXPLAIN.
    let (mariadb, named) = match engine {
        Engine::MySql => (false, column.name == "EXPLAIN"),
        Engine::MariaDb => (true, matches!(column.name.as_str(), "ANALYZE" | "EXPLAIN")),
        Engine::Postgres | Engine::Sqlite | Engine::DuckDb => return ResultPlan::None,
    };
    if !named {
        return ResultPlan::None;
    }
    let text = match row.first() {
        Some(Value::Text(text)) => text.to_string(),
        Some(Value::Bytes(bytes)) => match std::str::from_utf8(bytes) {
            Ok(text) => text.to_owned(),
            Err(_) => return ResultPlan::None,
        },
        _ => return ResultPlan::None,
    };
    let start = text.trim_start();
    let plan = if mariadb {
        mariadb::read(&text)
    } else if start.starts_with("->") {
        mysql::read_text(&text)
    } else if start.starts_with('{') {
        mysql::read_json(&text)
    } else {
        None
    };
    match plan {
        Some(plan) => ResultPlan::Plan {
            plan: plan.measure(),
            text,
        },
        None => ResultPlan::None,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::ValueKind;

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
    fn a_marker_inside_a_quoted_alias_is_part_of_the_name() {
        let plan = Plan::from_text(
            "Seq Scan on t \"a (never executed)\"  (cost=0.00..1.00 rows=1 width=4) (actual time=0.0..2.0 rows=1 loops=1)\n",
        )
        .unwrap();
        let node = &plan.nodes[0];
        assert_eq!(node.target, "on t \"a (never executed)\"");
        assert!(!node.never_executed);
        assert!(close(node.self_ms.unwrap(), 2.0));
    }

    #[test]
    fn a_cte_name_with_a_colon_still_labels_its_subplan() {
        let plan = Plan::from_text(
            "CTE Scan on \"a:b\"  (cost=0.00..1.00 rows=1 width=4)
  CTE a:b
    ->  Seq Scan on t  (cost=0.00..1.00 rows=1 width=4)
",
        )
        .unwrap();
        assert_eq!(plan.nodes.len(), 2);
        assert_eq!(plan.nodes[1].label.as_deref(), Some("CTE a:b"));
        assert!(plan.nodes[0].properties.is_empty());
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
            Some("actual time=30.101..30.101 rows=0 loops=1")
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
            node(r#""Node Type": "SetOp", "Strategy": "Hashed", "Command": "Except All""#),
            "HashSetOp Except All | "
        );
        // A keyword is quoted as the text quotes it; a plain name is not.
        assert_eq!(
            node(r#""Node Type": "Seq Scan", "Relation Name": "orders", "Alias": "select""#),
            "Seq Scan | on orders \"select\""
        );
        assert_eq!(
            node(r#""Node Type": "Seq Scan", "Relation Name": "users", "Alias": "name""#),
            "Seq Scan | on users name"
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
    fn json_names_foreign_custom_and_table_function_nodes_as_the_text_does() {
        let pairs = [
            (
                r#""Node Type": "Foreign Scan", "Operation": "Update", "Relation Name": "remote_books", "Alias": "remote_books""#,
                "Foreign Update on remote_books  (cost=0.00..1.00 rows=1 width=4)",
            ),
            (
                r#""Node Type": "Foreign Scan", "Operation": "Delete", "Relation Name": "remote_books", "Alias": "r""#,
                "Foreign Delete on remote_books r  (cost=0.00..1.00 rows=1 width=4)",
            ),
            (
                r#""Node Type": "Foreign Scan", "Operation": "Select", "Relation Name": "remote_books", "Alias": "remote_books""#,
                "Foreign Scan on remote_books  (cost=0.00..1.00 rows=1 width=4)",
            ),
            (
                r#""Node Type": "Custom Scan", "Custom Plan Provider": "ColumnarScan", "Parallel Aware": true, "Relation Name": "books", "Alias": "books""#,
                "Parallel Custom Scan (ColumnarScan) on books  (cost=0.00..1.00 rows=1 width=4)",
            ),
            (
                r#""Node Type": "Table Function Scan", "Table Function Name": "xmltable", "Alias": "x""#,
                "Table Function Scan on \"xmltable\" x  (cost=0.00..1.00 rows=1 width=4)",
            ),
            (
                r#""Node Type": "Table Function Scan", "Table Function Name": "json_table", "Alias": "json_table""#,
                "Table Function Scan on \"json_table\"  (cost=0.00..1.00 rows=1 width=4)",
            ),
            (
                r#""Node Type": "Named Tuplestore Scan", "Tuplestore Name": "new_books", "Alias": "n""#,
                "Named Tuplestore Scan on new_books n  (cost=0.00..1.00 rows=1 width=4)",
            ),
        ];
        for (fields, text) in pairs {
            let json = format!(
                "[{{\"Plan\": {{{fields}, \"Startup Cost\": 0, \"Total Cost\": 1, \"Plan Rows\": 1, \"Plan Width\": 4}}}}]"
            );
            let (json, text) = (
                Plan::from_json(&json).unwrap(),
                Plan::from_text(text).unwrap(),
            );
            assert_eq!(shape(&json), shape(&text), "{fields}");
            // The names are read, not left as lines.
            assert!(json.nodes[0].properties.is_empty(), "{fields}");
        }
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
    fn json_quotes_identifiers_as_postgresql_does() {
        let text =
            r#"[{"Plan": {"Node Type": "Seq Scan", "Relation Name": "a$b", "Alias": "a$b"}}]"#;
        let plan = Plan::from_json(text).unwrap();
        assert_eq!(plan.nodes[0].target, "on \"a$b\"");
        let text =
            r#"[{"Plan": {"Node Type": "Seq Scan", "Relation Name": "ab_1", "Alias": "ab_1"}}]"#;
        assert_eq!(Plan::from_json(text).unwrap().nodes[0].target, "on ab_1");
    }

    #[test]
    fn json_triggers_without_timing_write_only_their_calls() {
        let json = r#"[{"Plan": {"Node Type": "Result"}, "Triggers": [{"Trigger Name": "audit_trg", "Relation": "orders", "Calls": 2}]}]"#;
        let text = "Result  (cost=0.00..1.00 rows=1 width=4)\nTrigger audit_trg: calls=2\n";
        let (json, text) = (
            Plan::from_json(json).unwrap(),
            Plan::from_text(text).unwrap(),
        );
        assert_eq!(json.notes, text.notes);
        assert_eq!(json.notes[0].value, "calls=2");
    }

    #[test]
    fn json_planning_memory_is_what_the_text_writes() {
        let both = r#"[{"Plan": {"Node Type": "Result"}, "Planning": {"Shared Hit Blocks": 12, "Memory Used": 12288, "Memory Allocated": 65536}}]"#;
        let memory_only = r#"[{"Plan": {"Node Type": "Result"}, "Planning": {"Memory Used": 12288, "Memory Allocated": 65536}}]"#;
        let head = "Result  (cost=0.00..1.00 rows=1 width=4)\nPlanning:\n";
        let with_buffers =
            format!("{head}  Buffers: shared hit=12\n  Memory: used=12kB  allocated=64kB\n");
        let without = format!("{head}  Memory: used=12kB  allocated=64kB\n");
        assert_eq!(
            Plan::from_json(both).unwrap().notes,
            Plan::from_text(&with_buffers).unwrap().notes
        );
        assert_eq!(
            Plan::from_json(memory_only).unwrap().notes,
            Plan::from_text(&without).unwrap().notes
        );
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
    fn json_workers_read_as_the_text_writes_them() {
        let json = r#"[{"Plan": {"Node Type": "Seq Scan", "Parallel Aware": true, "Relation Name": "books", "Alias": "books",
            "Startup Cost": 0.0, "Total Cost": 1.0, "Plan Rows": 1, "Plan Width": 4,
            "Actual Startup Time": 0.1, "Actual Total Time": 1.0, "Actual Rows": 1, "Actual Loops": 3,
            "Output": ["id"], "Shared Hit Blocks": 300, "Shared Read Blocks": 0,
            "Workers": [
              {"Worker Number": 0, "Actual Startup Time": 0.125, "Actual Total Time": 0.9, "Actual Rows": 1, "Actual Loops": 1, "Shared Hit Blocks": 100, "Shared Read Blocks": 0},
              {"Worker Number": 1, "Actual Rows": 2, "Actual Loops": 1, "Shared Hit Blocks": 0, "Shared Read Blocks": 7}
            ]}}]"#;
        let text = "Parallel Seq Scan on books  (cost=0.00..1.00 rows=1 width=4) (actual time=0.100..1.000 rows=1 loops=3)
  Output: id
  Buffers: shared hit=300
  Worker 0:  actual time=0.125..0.900 rows=1 loops=1
    Buffers: shared hit=100
  Worker 1:  actual rows=2 loops=1
    Buffers: shared read=7
";
        let (json, text) = (
            Plan::from_json(json).unwrap(),
            Plan::from_text(text).unwrap(),
        );
        assert_eq!(json.nodes[0].properties, text.nodes[0].properties);
        assert_eq!(
            json.nodes[0].property("Worker 0"),
            Some("actual time=0.125..0.900 rows=1 loops=1")
        );
        assert_eq!(json.nodes[0].buffers, text.nodes[0].buffers);
        // A worker's other lines follow its own, as JSON names them.
        let json = r#"[{"Plan": {"Node Type": "Sort", "Startup Cost": 0.0, "Total Cost": 1.0, "Plan Rows": 1, "Plan Width": 4,
            "Workers": [{"Worker Number": 0, "Sort Method": "quicksort", "Sort Space Used": 25, "Sort Space Type": "Memory"}]}}]"#;
        let plan = Plan::from_json(json).unwrap();
        let lines: Vec<(&str, &str)> = plan.nodes[0]
            .properties
            .iter()
            .map(|p| (p.name.as_str(), p.value.as_str()))
            .collect();
        assert_eq!(
            lines,
            [
                ("Worker 0", ""),
                ("Sort Method", "quicksort"),
                ("Sort Space Type", "Memory"),
                ("Sort Space Used", "25"),
            ]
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

    fn close(left: f64, right: f64) -> bool {
        (left - right).abs() < 0.001
    }

    #[test]
    fn each_node_has_its_own_time_less_its_childrens() {
        let plan = Plan::from_text(ANALYZE).unwrap();
        assert!(plan.timed);
        let own: Vec<f64> = plan
            .nodes
            .iter()
            .map(|node| node.self_ms.unwrap())
            .collect();
        for (got, want) in own
            .iter()
            .zip([3.014, 21.015, 64.013, 1187.304, 8.719, 0.141])
        {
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
        let own: Vec<f64> = plan
            .nodes
            .iter()
            .map(|node| node.self_cost.unwrap())
            .collect();
        for (got, want) in own.iter().zip([8.14, 2.60, 7.87, 48183.0, 0.0, 9.0]) {
            assert!(close(*got, want), "{own:?}");
        }
        assert_eq!(plan.hottest, Some(3));
        assert!(close(plan.weight(3), 48183.0));
    }

    #[test]
    fn a_node_s_time_counts_its_loops_and_never_goes_below_zero() {
        let plan = Plan::from_text(SUBPLANS).unwrap();
        // Three loops of 36.207 ms across the leader and 2 workers: 36.207
        // ms of wall time, none of it taken from a child that never ran.
        assert!(close(plan.nodes[2].self_ms.unwrap(), 36.207));
        // The Gather's 41.902 ms less its scan's 36.207 ms of wall time and
        // the InitPlan's 0.002 ms, which only the leader ran.
        assert!(close(plan.nodes[0].self_ms.unwrap(), 5.693));
        assert!(close(plan.nodes[1].self_ms.unwrap(), 0.002));
        assert_eq!(plan.nodes[3].self_ms, Some(0.0));
        assert_eq!(plan.hottest, Some(2));
        assert!(close(plan.total, 41.902));
    }

    const GATHERED: &str = "Sort  (cost=0.00..1.00 rows=1 width=4) (actual time=0.0..500.0 rows=1 loops=1)
  ->  Gather  (cost=0.00..1.00 rows=1 width=4) (actual time=0.0..450.0 rows=1 loops=1)
        Workers Planned: 3
        Workers Launched: 2
        ->  Parallel Seq Scan on t  (cost=0.00..1.00 rows=1 width=4) (actual time=0.0..390.0 rows=1 loops=3)
";

    #[test]
    fn parallel_work_is_weighed_by_wall_time() {
        let plan = Plan::from_text(GATHERED).unwrap();
        let own: Vec<f64> = plan.nodes.iter().map(|n| n.self_ms.unwrap()).collect();
        for (got, want) in own.iter().zip([50.0, 60.0, 390.0]) {
            assert!(close(*got, want), "{own:?}");
        }
        assert_eq!(plan.hottest, Some(2));
        assert!(close(plan.total, 500.0));
    }

    #[test]
    fn a_gather_s_divisor_is_the_loops_that_ran() {
        // The leader sat out: 2 loops, not Launched + 1.
        let text = GATHERED.replace("loops=3", "loops=2");
        let plan = Plan::from_text(&text).unwrap();
        assert!(close(plan.nodes[2].self_ms.unwrap(), 390.0));
        // With no loops to read (the first child never ran), Launched + 1,
        // then Planned + 1, then 1.
        let head =
            "Gather  (cost=0.00..1.00 rows=1 width=4) (actual time=0.0..450.0 rows=1 loops=1)\n";
        let tail = "        ->  Seq Scan on u  (cost=0.00..1.00 rows=1 width=4) (never executed)\n        ->  Parallel Seq Scan on t  (cost=0.00..1.00 rows=1 width=4) (actual time=0.0..390.0 rows=1 loops=3)\n";
        for (workers, want) in [
            ("  Workers Planned: 3\n  Workers Launched: 1\n", 585.0),
            ("  Workers Planned: 3\n", 292.5),
            ("", 1170.0),
        ] {
            let plan = Plan::from_text(&format!("{head}{workers}{tail}")).unwrap();
            assert!(close(plan.nodes[2].self_ms.unwrap(), want), "{workers}");
        }
    }

    #[test]
    fn a_rescanned_gather_divides_by_the_workers_per_run() {
        // The Gather ran twice, its scan 6 loops in all: 3 per run.
        let text = "Gather  (cost=0.00..1.00 rows=1 width=4) (actual time=0.0..450.0 rows=1 loops=2)
  Workers Launched: 2
  ->  Parallel Seq Scan on t  (cost=0.00..1.00 rows=1 width=4) (actual time=0.0..390.0 rows=1 loops=6)
";
        let plan = Plan::from_text(text).unwrap();
        assert!(close(plan.nodes[1].self_ms.unwrap(), 780.0));
        assert!(close(plan.nodes[0].self_ms.unwrap(), 120.0));
    }

    #[test]
    fn an_initplan_under_a_gather_ran_in_the_leader_alone() {
        let text = "Gather Merge  (cost=0.00..1.00 rows=1 width=4) (actual time=0.0..1500.0 rows=1 loops=1)
  Workers Planned: 2
  Workers Launched: 2
  InitPlan 1 (returns $0)
    ->  Seq Scan on big  (cost=0.00..1.00 rows=1 width=4) (actual time=0.0..900.0 rows=1 loops=1)
  ->  Parallel Seq Scan on t  (cost=0.00..1.00 rows=1 width=4) (actual time=0.0..150.0 rows=1 loops=3)
";
        let plan = Plan::from_text(text).unwrap();
        let own: Vec<f64> = plan.nodes.iter().map(|n| n.self_ms.unwrap()).collect();
        for (got, want) in own.iter().zip([450.0, 900.0, 150.0]) {
            assert!(close(*got, want), "{own:?}");
        }
        assert!(close(plan.total, 1500.0));
        assert_eq!(plan.hottest, Some(1));
    }

    #[test]
    fn a_cte_s_time_counts_once_under_the_work_that_did_it() {
        let text =
            "Hash Join  (cost=0.00..1.00 rows=1 width=4) (actual time=0.0..110.0 rows=1 loops=1)
  CTE x
    ->  Seq Scan on t  (cost=0.00..1.00 rows=1 width=4) (actual time=0.0..100.0 rows=1 loops=1)
  ->  CTE Scan on x  (cost=0.00..1.00 rows=1 width=4) (actual time=0.0..100.9 rows=1 loops=1)
";
        let plan = Plan::from_text(text).unwrap();
        let own: Vec<f64> = plan.nodes.iter().map(|n| n.self_ms.unwrap()).collect();
        // The join keeps what is not the scan's 100.9 ms; the CTE Scan
        // keeps what it did itself, not the CTE's 100 ms, which stays with
        // the Seq Scan that did the work. The total is the join's 110 ms.
        for (got, want) in own.iter().zip([9.1, 100.0, 0.9]) {
            assert!(close(*got, want), "{own:?}");
        }
        assert_eq!(plan.hottest, Some(1));
        assert!(close(plan.total, 110.0), "{}", plan.total);
    }

    #[test]
    fn a_nested_loop_s_inner_cost_counts_once_per_outer_row() {
        let text = "Nested Loop  (cost=0.00..8460.00 rows=1000 width=4)
  ->  Seq Scan on a  (cost=0.00..15.00 rows=1000 width=4)
  ->  Index Scan using b_pkey on b  (cost=0.42..8.44 rows=1 width=4)
";
        let plan = Plan::from_text(text).unwrap();
        let own: Vec<f64> = plan.nodes.iter().map(|n| n.self_cost.unwrap()).collect();
        for (got, want) in own.iter().zip([5.0, 15.0, 8440.0]) {
            assert!(close(*got, want), "{own:?}");
        }
        assert_eq!(plan.hottest, Some(2));
    }

    #[test]
    fn a_quoted_cte_name_is_found() {
        let text = "Hash Join  (cost=0.00..1.00 rows=1 width=4) (actual time=0.0..110.0 rows=1 loops=1)
  CTE My\"Cte
    ->  Seq Scan on t  (cost=0.00..1.00 rows=1 width=4) (actual time=0.0..100.0 rows=1 loops=1)
  ->  CTE Scan on \"My\"\"Cte\" c  (cost=0.00..1.00 rows=1 width=4) (actual time=0.0..100.9 rows=1 loops=1)
";
        let plan = Plan::from_text(text).unwrap();
        assert!(close(plan.nodes[2].self_ms.unwrap(), 0.9));
        assert_eq!(plan.hottest, Some(1));
    }

    fn self_times(plan: &Plan) -> Vec<f64> {
        plan.nodes.iter().map(|n| n.self_ms.unwrap()).collect()
    }

    fn assert_times(plan: &Plan, want: &[f64], total: f64) {
        let own = self_times(plan);
        assert_eq!(own.len(), want.len(), "{own:?}");
        for (got, want) in own.iter().zip(want) {
            assert!(close(*got, *want), "{own:?}");
        }
        assert!(close(plan.total, total), "{}", plan.total);
    }

    #[test]
    fn a_top_level_initplan_s_time_counts_once() {
        // Nothing shown reads $0 (the Result's own target list does): its
        // time comes off the node it hangs under.
        let text =
            "Result  (cost=0.00..1.00 rows=1 width=4) (actual time=0.0..100.5 rows=1 loops=1)
  InitPlan 1 (returns $0)
    ->  Seq Scan on books  (cost=0.00..1.00 rows=1 width=4) (actual time=0.0..100.0 rows=1 loops=1)
";
        let plan = Plan::from_text(text).unwrap();
        assert_times(&plan, &[0.5, 100.0], 100.5);
        assert_eq!(plan.hottest, Some(1));
    }

    #[test]
    fn a_parameter_in_a_quoted_string_is_not_read() {
        // '$0' is text, not the parameter: the scan does not read it, so
        // the InitPlan's time comes off the node it hangs under.
        let text =
            "Aggregate  (cost=0.00..1.00 rows=1 width=4) (actual time=0.0..111.0 rows=1 loops=1)
  InitPlan 1 (returns $0)
    ->  Seq Scan on publishers  (cost=0.00..1.00 rows=1 width=4) (actual time=0.0..100.0 rows=1 loops=1)
  ->  Seq Scan on books  (cost=0.00..1.00 rows=1 width=4) (actual time=0.0..10.0 rows=1 loops=1)
        Filter: ((title = '$0'::text) AND (\"$0\" > 1))
";
        let plan = Plan::from_text(text).unwrap();
        assert_times(&plan, &[1.0, 100.0, 10.0], 111.0);
    }

    const READ_BELOW: &str = "Hash Join  (cost=0.00..1.00 rows=1 width=4) (actual time=0.0..150.0 rows=1 loops=1)
  Hash Cond: (b.author_id = a.id)
  InitPlan 1 (returns $0,$1)
    ->  Seq Scan on publishers  (cost=0.00..1.00 rows=1 width=4) (actual time=0.0..40.0 rows=1 loops=1)
  ->  Seq Scan on books b  (cost=0.00..1.00 rows=1 width=4) (actual time=0.0..100.0 rows=1 loops=1)
        Filter: (price > $1)
  ->  Hash  (cost=0.00..1.00 rows=1 width=4) (actual time=0.0..5.0 rows=1 loops=1)
        ->  Seq Scan on authors a  (cost=0.00..1.00 rows=1 width=4) (actual time=0.0..4.0 rows=1 loops=1)
              Filter: (id <> $10)
";

    #[test]
    fn an_initplan_s_time_comes_off_the_node_that_reads_it() {
        // The books scan ran the InitPlan when it first read $1: its 40 ms
        // are the publishers scan's. `$10` is another parameter.
        let plan = Plan::from_text(READ_BELOW).unwrap();
        assert_times(&plan, &[45.0, 40.0, 60.0, 1.0, 4.0], 150.0);
        assert_eq!(plan.hottest, Some(2));
    }

    #[test]
    fn a_postgresql_17_initplan_is_read_by_its_name() {
        let text = READ_BELOW
            .replace("InitPlan 1 (returns $0,$1)", "InitPlan 1")
            .replace("$1)", "(InitPlan 1).col2)")
            .replace("$10", "(InitPlan 10).col1");
        let plan = Plan::from_text(&text).unwrap();
        assert_times(&plan, &[45.0, 40.0, 60.0, 1.0, 4.0], 150.0);
    }

    #[test]
    fn an_initplan_read_under_a_gather_comes_off_the_gather() {
        // The Gather works the parameter out for its workers.
        let text = "Sort  (cost=0.00..1.00 rows=1 width=4) (actual time=0.0..200.0 rows=1 loops=1)
  InitPlan 1 (returns $0)
    ->  Seq Scan on publishers  (cost=0.00..1.00 rows=1 width=4) (actual time=0.0..40.0 rows=1 loops=1)
  ->  Gather  (cost=0.00..1.00 rows=1 width=4) (actual time=0.0..190.0 rows=1 loops=1)
        Workers Launched: 2
        ->  Parallel Seq Scan on books  (cost=0.00..1.00 rows=1 width=4) (actual time=0.0..100.0 rows=1 loops=3)
              Filter: (price > $0)
";
        let plan = Plan::from_text(text).unwrap();
        assert_times(&plan, &[10.0, 40.0, 50.0, 100.0], 200.0);
    }

    #[test]
    fn a_cte_s_time_is_shared_out_over_its_readers() {
        let text =
            "Hash Join  (cost=0.00..1.00 rows=1 width=4) (actual time=0.0..111.0 rows=1 loops=1)
  CTE x
    ->  Seq Scan on t  (cost=0.00..1.00 rows=1 width=4) (actual time=0.0..100.0 rows=1 loops=1)
  ->  CTE Scan on x a  (cost=0.00..1.00 rows=1 width=4) (actual time=0.0..100.9 rows=1 loops=1)
  ->  CTE Scan on x b  (cost=0.00..1.00 rows=1 width=4) (actual time=0.0..0.5 rows=1 loops=1)
";
        let plan = Plan::from_text(text).unwrap();
        let own: Vec<f64> = plan.nodes.iter().map(|n| n.self_ms.unwrap()).collect();
        for (got, want) in own.iter().zip([9.6, 100.0, 0.9, 0.5]) {
            assert!(close(*got, want), "{own:?}");
        }
        assert!(close(plan.total, 111.0), "{}", plan.total);
    }

    fn self_costs(plan: &Plan) -> Vec<f64> {
        plan.nodes
            .iter()
            .map(|node| node.self_cost.unwrap())
            .collect()
    }

    #[test]
    fn a_semi_or_left_nested_loop_scales_its_inner_side_too() {
        for join in ["Semi", "Left", "Anti"] {
            let text = format!(
                "Nested Loop {join} Join  (cost=0.00..8460.00 rows=1000 width=4)
  ->  Seq Scan on a  (cost=0.00..15.00 rows=1000 width=4)
  ->  Index Scan using b_pkey on b  (cost=0.42..8.44 rows=1 width=4)
"
            );
            let plan = Plan::from_text(&text).unwrap();
            let own = self_costs(&plan);
            for (got, want) in own.iter().zip([5.0, 15.0, 8440.0]) {
                assert!(close(*got, want), "{join} {own:?}");
            }
        }
    }

    #[test]
    fn a_materialized_inner_side_runs_its_child_once() {
        let text = "Nested Loop  (cost=0.00..15287.50 rows=1000 width=4)
  ->  Seq Scan on a  (cost=0.00..15.00 rows=1000 width=4)
  ->  Materialize  (cost=0.00..20.00 rows=1000 width=4)
        ->  Seq Scan on b  (cost=0.00..15.00 rows=1000 width=4)
";
        let plan = Plan::from_text(text).unwrap();
        let own = self_costs(&plan);
        // A materialized side is not scaled: the loop's own work is the rest.
        for (got, want) in own.iter().zip([15252.5, 15.0, 5.0, 15.0]) {
            assert!(close(*got, want), "{own:?}");
        }
        assert!(close(own.iter().sum::<f64>(), 15287.5));
        assert_eq!(plan.hottest, Some(0));
    }

    #[test]
    fn a_cheap_to_rescan_inner_side_is_capped_by_the_loops_own_cost() {
        let text = "Nested Loop  (cost=0.00..42.77 rows=1000 width=4)
  ->  Seq Scan on a  (cost=0.00..15.00 rows=1000 width=4)
  ->  Memoize  (cost=0.00..0.32 rows=1 width=4)
        Cache Key: a.id
        ->  Index Scan using b_pkey on b  (cost=0.00..0.30 rows=1 width=4)
";
        let plan = Plan::from_text(text).unwrap();
        let own = self_costs(&plan);
        assert!(own.iter().all(|cost| *cost <= 42.77 + 0.001), "{own:?}");
        assert!(own.iter().sum::<f64>() <= 42.77 + 0.001, "{own:?}");
    }

    #[test]
    fn a_memoize_summary_is_its_cache_key() {
        let text = "Memoize  (cost=0.00..1.00 rows=1 width=4)
  Cache Key: o.customer_id
";
        assert_eq!(
            Plan::from_text(text).unwrap().summary(0),
            Summary::Said("o.customer_id".to_owned())
        );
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
            let folded: Vec<bool> = (0..plan.nodes.len())
                .map(|node| plan.starts_folded(node))
                .collect();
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
        let summaries: Vec<Summary> = (0..plan.nodes.len())
            .map(|node| plan.summary(node))
            .collect();
        let said = |text: &str| Summary::Said(text.to_owned());
        // The view words a group key: "by p.name", in its language.
        assert_eq!(
            summaries,
            [
                said("(count(*)) DESC"),
                Summary::GroupedBy("p.name".to_owned()),
                said("c.publisher_id = p.id"),
                said("on book_covers c"),
                Summary::None,
                said("on publishers p"),
            ]
        );
    }

    #[test]
    fn a_plan_with_nothing_to_weigh_still_measures() {
        let plan = Plan::from_text("Result  (cost=0.00..0.00 rows=1 width=4)\n").unwrap();
        assert_eq!(plan.total, 0.0);
        assert_eq!(plan.hottest, None);
        assert_eq!(plan.share(0), 0.0);
        assert!(!plan.starts_folded(0));
        let huge = "Result  (cost=0.00..1.00 rows=1e308 width=4) (actual time=0.0..1e308 rows=1 loops=1e308)\n";
        let plan = Plan::from_text(huge).unwrap();
        assert!(plan.share(0).is_finite());
        // The time overflows, so it weighs nothing and the cost of 1 does.
        assert!(!plan.timed);
        assert_eq!(plan.hottest, Some(0));
        assert!(close(plan.total, 1.0));
    }

    #[test]
    fn a_plan_that_ran_is_analyzed() {
        assert!(Plan::from_text(ANALYZE).unwrap().analyzed());
        assert!(Plan::from_json(ANALYZE_JSON).unwrap().analyzed());
        assert!(!Plan::from_text(ESTIMATE).unwrap().analyzed());
    }

    fn plan_rows(text: &str) -> (Vec<ColumnMeta>, Vec<Vec<Value>>) {
        let column = ColumnMeta {
            name: "QUERY PLAN".to_owned(),
            type_name: "text".to_owned(),
            kind: ValueKind::Text,
        };
        let rows = text
            .lines()
            .map(|line| vec![Value::Text(line.into())])
            .collect();
        (vec![column], rows)
    }

    #[test]
    fn rows_in_one_query_plan_column_are_a_plan() {
        let (columns, rows) = plan_rows(ANALYZE);
        let ResultPlan::Plan { plan, text } =
            read_result(Some(Engine::Postgres), &columns, &rows, false)
        else {
            panic!("no plan");
        };
        assert_eq!(plan.nodes.len(), 6);
        assert_eq!(text, ANALYZE.trim_end());
        // FORMAT JSON: one cell.
        let json = vec![vec![Value::Text(ANALYZE_JSON.into())]];
        let ResultPlan::Plan { plan, .. } =
            read_result(Some(Engine::Postgres), &columns, &json, false)
        else {
            panic!("no plan");
        };
        assert_eq!(plan.nodes.len(), 6);
    }

    #[test]
    fn only_postgresql_rows_are_read_as_a_postgresql_plan() {
        // `SELECT 'Seq Scan on t' AS "QUERY PLAN"` names its column so too.
        let (columns, rows) = plan_rows(ANALYZE);
        for engine in [
            Some(Engine::MySql),
            Some(Engine::MariaDb),
            Some(Engine::Sqlite),
            None,
        ] {
            assert_eq!(
                read_result(engine, &columns, &rows, false),
                ResultPlan::None,
                "{engine:?}"
            );
        }
    }

    const DUCKDB_ESTIMATE: &str = include_str!("../fixtures/plans/duckdb_estimate.json");
    const DUCKDB_ANALYZE: &str = include_str!("../fixtures/plans/duckdb_analyze.json");

    fn duckdb_rows(key: &str, text: &str) -> (Vec<ColumnMeta>, Vec<Vec<Value>>) {
        let column = |name: &str| ColumnMeta {
            name: name.to_owned(),
            type_name: "VARCHAR".to_owned(),
            kind: ValueKind::Text,
        };
        (
            vec![column("explain_key"), column("explain_value")],
            vec![vec![Value::Text(key.into()), Value::Text(text.into())]],
        )
    }

    #[test]
    fn duckdb_s_json_is_a_plan_its_text_as_it_came() {
        let (columns, rows) = duckdb_rows("physical_plan", DUCKDB_ESTIMATE);
        let ResultPlan::Plan { plan, text } =
            read_result(Some(Engine::DuckDb), &columns, &rows, false)
        else {
            panic!("no plan");
        };
        assert_eq!(plan.engine, Engine::DuckDb);
        assert_eq!(text, DUCKDB_ESTIMATE);
        assert!(!plan.analyzed());
        // No costs: nothing weighed, nothing marked, nothing folded.
        assert!(!plan.timed);
        assert_eq!(plan.total, 0.0);
        assert_eq!(plan.hottest, None);
        assert!((0..plan.nodes.len()).all(|node| !plan.starts_folded(node)));
    }

    #[test]
    fn duckdb_s_analyzed_json_weighs_each_operator_by_its_own_time() {
        let (columns, rows) = duckdb_rows("analyzed_plan", DUCKDB_ANALYZE);
        let ResultPlan::Plan { plan, .. } =
            read_result(Some(Engine::DuckDb), &columns, &rows, false)
        else {
            panic!("no plan");
        };
        assert!(plan.analyzed() && plan.timed);
        // Each operator's self time is DuckDB's own timing, in ms.
        let join = plan
            .nodes
            .iter()
            .position(|node| node.operation == "Hash Join")
            .unwrap();
        assert!(close(plan.nodes[join].self_ms.unwrap(), 147.236454));
        let scan = plan
            .nodes
            .iter()
            .position(|node| node.target == "order_items.parquet")
            .unwrap();
        assert!(close(plan.nodes[scan].self_ms.unwrap(), 143.605223));
        assert_eq!(plan.hottest, Some(join));
        // 802,418 rows found for 299,665 guessed: not 10 times off.
        assert!(!plan.far_off(join));
    }

    #[test]
    fn duckdb_s_boxes_and_other_rows_are_no_plan() {
        let boxes = "┌───────────────────────────┐\n│         ORDER_BY          │";
        for (key, text) in [("physical_plan", boxes), ("physical_plan", "[]")] {
            let (columns, rows) = duckdb_rows(key, text);
            assert_eq!(
                read_result(Some(Engine::DuckDb), &columns, &rows, false),
                ResultPlan::None
            );
        }
        let (columns, rows) = plan_rows(ANALYZE);
        assert_eq!(
            read_result(Some(Engine::DuckDb), &columns, &rows, false),
            ResultPlan::None
        );
    }

    #[test]
    fn a_cte_is_found_in_the_query_level_that_defines_it() {
        // Each operand of the UNION ALL defines its own x: each scan reads
        // its own, and each CTE's time is taken off its own reader.
        let text = "Append  (cost=0.00..2.00 rows=2 width=4) (actual time=0.0..60.0 rows=2 loops=1)
  ->  CTE Scan on x  (cost=0.00..1.00 rows=1 width=4) (actual time=0.0..10.5 rows=1 loops=1)
        CTE x
          ->  Seq Scan on t  (cost=0.00..1.00 rows=1 width=4) (actual time=0.0..10.0 rows=1 loops=1)
  ->  CTE Scan on x x_1  (cost=0.00..1.00 rows=1 width=4) (actual time=0.0..49.0 rows=1 loops=1)
        CTE x
          ->  Seq Scan on u  (cost=0.00..1.00 rows=1 width=4) (actual time=0.0..48.0 rows=1 loops=1)
";
        let plan = Plan::from_text(text).unwrap();
        let own: Vec<f64> = plan.nodes.iter().map(|n| n.self_ms.unwrap()).collect();
        for (got, want) in own.iter().zip([0.5, 0.5, 10.0, 1.0, 48.0]) {
            assert!(close(*got, want), "{own:?}");
        }
        assert_eq!(plan.hottest, Some(4));
    }

    #[test]
    fn a_cte_that_reads_its_own_name_reads_the_outer_one() {
        // WITH x AS MATERIALIZED (…) SELECT … FROM (WITH x AS MATERIALIZED
        // (SELECT * FROM x) SELECT * FROM x) s: the inner x reads the outer.
        let text = "Subquery Scan on s  (cost=0.00..1.00 rows=1 width=4) (actual time=0.0..30.0 rows=1 loops=1)
  CTE x
    ->  Function Scan on generate_series g  (cost=0.00..1.00 rows=1 width=4) (actual time=0.0..10.0 rows=1 loops=1)
  ->  CTE Scan on x  (cost=0.00..1.00 rows=1 width=4) (actual time=0.0..29.0 rows=1 loops=1)
        CTE x
          ->  CTE Scan on x x_1  (cost=0.00..1.00 rows=1 width=4) (actual time=0.0..25.0 rows=1 loops=1)
";
        let plan = Plan::from_text(text).unwrap();
        let own: Vec<f64> = plan.nodes.iter().map(|n| n.self_ms.unwrap()).collect();
        // The inner CTE's scan takes off the outer CTE's 10 ms, not its own
        // 25: what is left, 15 ms, is the work it did.
        for (got, want) in own.iter().zip([1.0, 10.0, 4.0, 15.0]) {
            assert!(close(*got, want), "{own:?}");
        }
        assert_eq!(plan.hottest, Some(3));
    }

    #[test]
    fn a_cut_plan_and_other_rows_are_not_read() {
        let (columns, rows) = plan_rows(ANALYZE);
        assert_eq!(
            read_result(Some(Engine::Postgres), &columns, &rows, true),
            ResultPlan::Cut
        );
        let mut other = columns.clone();
        other[0].name = "plan".to_owned();
        assert_eq!(
            read_result(Some(Engine::Postgres), &other, &rows, false),
            ResultPlan::None
        );
        let two = [columns.clone(), columns.clone()].concat();
        assert_eq!(
            read_result(Some(Engine::Postgres), &two, &rows, false),
            ResultPlan::None
        );
        assert_eq!(
            read_result(Some(Engine::Postgres), &columns, &[], false),
            ResultPlan::None
        );
        let yaml = plan_rows("- Plan: \n    Node Type: \"Sort\"").1;
        assert_eq!(
            read_result(Some(Engine::Postgres), &columns, &yaml, false),
            ResultPlan::None
        );
        let null = vec![vec![Value::Null]];
        assert_eq!(
            read_result(Some(Engine::Postgres), &columns, &null, false),
            ResultPlan::None
        );
    }

    fn mysql_cell(text: &str) -> (Vec<ColumnMeta>, Vec<Vec<Value>>) {
        let column = ColumnMeta {
            name: "EXPLAIN".to_owned(),
            type_name: "VARCHAR".to_owned(),
            kind: ValueKind::Text,
        };
        (vec![column], vec![vec![Value::Text(text.into())]])
    }

    #[test]
    fn mysql_s_one_explain_cell_is_a_plan() {
        for text in [
            mysql::tests::ANALYZE,
            mysql::tests::TREE,
            mysql::tests::JSON,
        ] {
            let (columns, rows) = mysql_cell(text);
            let ResultPlan::Plan { plan, text: kept } =
                read_result(Some(Engine::MySql), &columns, &rows, false)
            else {
                panic!("no plan: {text}");
            };
            assert_eq!(plan.engine, Engine::MySql);
            assert_eq!(kept, text);
        }
        // As bytes, as a binary collation hands it over.
        let (columns, _) = mysql_cell("");
        let bytes = vec![vec![Value::Bytes(mysql::tests::TREE.as_bytes().into())]];
        assert!(matches!(
            read_result(Some(Engine::MySql), &columns, &bytes, false),
            ResultPlan::Plan { .. }
        ));
    }

    #[test]
    fn mysql_s_table_and_other_columns_are_no_plan() {
        let (columns, rows) = mysql_cell(mysql::tests::TREE);
        // Plain EXPLAIN: a table of id, select_type, table…
        let table = vec![vec![Value::Text("1".into())]];
        assert_eq!(
            read_result(Some(Engine::MySql), &columns, &table, false),
            ResultPlan::None
        );
        let mut other = columns.clone();
        other[0].name = "QUERY PLAN".to_owned();
        assert_eq!(
            read_result(Some(Engine::MySql), &other, &rows, false),
            ResultPlan::None
        );
        let two_rows = [rows.clone(), rows.clone()].concat();
        assert_eq!(
            read_result(Some(Engine::MySql), &columns, &two_rows, false),
            ResultPlan::None
        );
        let version_1 = mysql_cell(r#"{"query_block": {"select_id": 1}}"#).1;
        assert_eq!(
            read_result(Some(Engine::MySql), &columns, &version_1, false),
            ResultPlan::None
        );
        // PostgreSQL's reader never sees MySQL's tree.
        assert_eq!(
            read_result(Some(Engine::Postgres), &columns, &rows, false),
            ResultPlan::None
        );
    }

    #[test]
    fn the_engine_is_told_by_driver_and_server_version() {
        use crate::Driver;
        assert_eq!(Engine::of(Driver::Postgres, None), Some(Engine::Postgres));
        assert_eq!(Engine::of(Driver::Sqlite, None), Some(Engine::Sqlite));
        assert_eq!(
            Engine::of(Driver::MySql, Some("MySQL 8.4.3")),
            Some(Engine::MySql)
        );
        assert_eq!(
            Engine::of(Driver::MySql, Some("MariaDB 11.4.2")),
            Some(Engine::MariaDb)
        );
        // A version not known yet names neither.
        assert_eq!(Engine::of(Driver::MySql, None), None);
        assert_eq!(Engine::of(Driver::Files, None), Some(Engine::DuckDb));
        for driver in [Driver::BigQuery, Driver::Redis, Driver::ClickHouse] {
            assert_eq!(Engine::of(driver, Some("x")), None);
        }
        assert!(Engine::Postgres.rolls_back());
        assert!(!Engine::MySql.rolls_back());
        assert!(!Engine::DuckDb.rolls_back());
        assert!(!Engine::MariaDb.rolls_back());
    }

    #[test]
    fn mariadb_s_analyze_cell_is_its_plan_and_only_its() {
        let (mut columns, rows) = mysql_cell(mariadb::tests::ANALYZE);
        columns[0].name = "ANALYZE".to_owned();
        let Some(Engine::MariaDb) = Engine::of(crate::Driver::MySql, Some("MariaDB 11.4.2")) else {
            panic!("not MariaDB");
        };
        let ResultPlan::Plan { plan, .. } =
            read_result(Some(Engine::MariaDb), &columns, &rows, false)
        else {
            panic!("no plan");
        };
        assert_eq!(plan.engine, Engine::MariaDb);
        // MySQL names no column so: a query's alias is no plan there.
        assert_eq!(
            read_result(Some(Engine::MySql), &columns, &rows, false),
            ResultPlan::None
        );
        // Its EXPLAIN FORMAT=JSON comes under EXPLAIN: its estimates.
        let (columns, rows) = mysql_cell(mariadb::tests::EXPLAIN);
        let ResultPlan::Plan { plan, .. } =
            read_result(Some(Engine::MariaDb), &columns, &rows, false)
        else {
            panic!("no estimates");
        };
        assert_eq!(plan.engine, Engine::MariaDb);
        assert!(!plan.analyzed(), "{plan:?}");
    }

    #[test]
    fn no_engine_reads_no_plan() {
        let (columns, rows) = mysql_cell(mysql::tests::TREE);
        assert_eq!(read_result(None, &columns, &rows, false), ResultPlan::None);
        assert!(matches!(
            read_result(Some(Engine::MySql), &columns, &rows, false),
            ResultPlan::Plan { .. }
        ));
    }

    fn mysql_plan(text: &str) -> Plan {
        let (columns, rows) = mysql_cell(text);
        match read_result(Some(Engine::MySql), &columns, &rows, false) {
            ResultPlan::Plan { plan, .. } => plan,
            _ => panic!("no plan"),
        }
    }

    #[test]
    fn mysql_s_self_time_takes_its_children_off() {
        let plan = mysql_plan(mysql::tests::ANALYZE);
        assert!(plan.timed);
        let own: Vec<Option<f64>> = plan.nodes.iter().map(|node| node.self_ms).collect();
        let near = |got: Option<f64>, want: f64| (got.unwrap() - want).abs() < 1e-6;
        assert!(near(own[0], 1.0), "{own:?}");
        assert!(near(own[1], 0.0), "{own:?}");
        assert!(near(own[2], 21.0), "{own:?}");
        // The join less the probe side and, through Hash, the build side.
        assert!(near(own[3], 1265.0 - 1240.0 - 0.4), "{own:?}");
        assert!(near(own[4], 1240.0 - 1102.0), "{own:?}");
        assert!(near(own[5], 1102.0), "{own:?}");
        assert_eq!(own[6], None);
        assert_eq!(plan.hottest, Some(5));
        assert!(plan.far_off(3) && plan.far_off(4));
        assert!(!plan.far_off(5));
    }

    #[test]
    fn mysql_s_self_cost_takes_its_children_off() {
        let plan = mysql_plan(mysql::tests::TREE);
        assert!(!plan.timed);
        assert_eq!(plan.nodes[0].self_cost, None);
        // The join less the probe side and, through Hash, the build side.
        assert_eq!(plan.nodes[3].self_cost, Some(48211.0 - 26300.0 - 42.0));
        // So the text and the JSON, which has no Hash, cost the same.
        assert_eq!(plan.total, 48211.0);
        assert_eq!(mysql_plan(mysql::tests::JSON).total, plan.total);
        assert_eq!(plan.nodes[4].self_cost, Some(0.0));
        assert_eq!(plan.nodes[5].self_cost, Some(26300.0));
        assert_eq!(plan.hottest, Some(5));
    }

    #[test]
    fn mysql_s_nested_loop_takes_its_inner_side_once_a_row() {
        let text = "-> Nested loop inner join  (cost=460 rows=412)\n    \
                    -> Table scan on p  (cost=42 rows=412)\n    \
                    -> Index lookup on c using publisher (publisher_id=p.id)  (cost=1 rows=4)";
        let plan = mysql_plan(text);
        // 460 less 42 and 412 lookups of 1 each.
        assert_eq!(plan.nodes[0].self_cost, Some(6.0));
        assert_eq!(plan.nodes[2].self_cost, Some(412.0));
    }
}
