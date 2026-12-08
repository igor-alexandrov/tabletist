//! PostgreSQL's JSON plan, as `EXPLAIN (FORMAT JSON)` writes it.

use super::Plan;

pub(super) fn read(_text: &str) -> Option<Plan> {
    None
}
