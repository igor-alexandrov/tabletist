//! What the plan view of a SQL editor tab shows: the tree or the raw
//! text, the node under the cursor, the branches folded or opened, and the
//! node whose details are open. Pure: keys and clicks come in as
//! [`PlanKey`]s.

use std::collections::BTreeSet;

use tabletist_db::plan::Plan;

/// What a key or a click asks of the plan view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanKey {
    Up,
    Down,
    First,
    Last,
    /// Opens a folded branch, else goes to its first child.
    Right,
    /// Folds an open branch, else goes to the parent.
    Left,
    /// Folds or opens the cursor's branch.
    Fold,
    /// Opens or closes the cursor's details.
    Details,
    Tree,
    Raw,
    /// A click on a node's line.
    At(usize),
    /// A click on a node's twisty: folds or opens it, the cursor on it.
    Twisty(usize),
}

/// The plan view's state. A run that finishes starts it again.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlanView {
    pub raw: bool,
    /// The node under the cursor.
    pub cursor: usize,
    /// Branches folded or opened against how they start.
    pub flipped: BTreeSet<usize>,
    /// The node whose details are open under it.
    pub details: Option<usize>,
    /// How many keys the view has taken. The painter brings the cursor
    /// into view after each, even one that leaves it where it was (`gg` on
    /// the first line, scrolled away from).
    pub steps: u64,
}

impl PlanView {
    pub fn is_folded(&self, plan: &Plan, node: usize) -> bool {
        plan.starts_folded(node) != self.flipped.contains(&node)
    }

    /// The nodes the tree shows, in order: those under no folded branch.
    pub fn visible(&self, plan: &Plan) -> Vec<usize> {
        let mut shown = Vec::with_capacity(plan.nodes.len());
        let mut hidden_under: Option<usize> = None;
        for (index, node) in plan.nodes.iter().enumerate() {
            if let Some(depth) = hidden_under {
                if node.depth > depth {
                    continue;
                }
                hidden_under = None;
            }
            shown.push(index);
            if !node.children.is_empty() && self.is_folded(plan, index) {
                hidden_under = Some(node.depth);
            }
        }
        shown
    }

    pub fn apply(&mut self, plan: &Plan, key: PlanKey) {
        let shown = self.visible(plan);
        let (Some(&first), Some(&last)) = (shown.first(), shown.last()) else {
            return;
        };
        let at = shown
            .iter()
            .position(|&node| node == self.cursor)
            .unwrap_or(0);
        self.steps = self.steps.wrapping_add(1);
        let node = plan.nodes.get(self.cursor);
        let branch = node.is_some_and(|node| !node.children.is_empty());
        match key {
            PlanKey::Up => self.cursor = shown[at.saturating_sub(1)],
            PlanKey::Down => self.cursor = shown.get(at + 1).copied().unwrap_or(last),
            PlanKey::First => self.cursor = first,
            PlanKey::Last => self.cursor = last,
            PlanKey::Right if branch && self.is_folded(plan, self.cursor) => self.flip(self.cursor),
            PlanKey::Right => {
                if let Some(&child) = node.and_then(|node| node.children.first()) {
                    self.cursor = child;
                }
            }
            PlanKey::Left if branch && !self.is_folded(plan, self.cursor) => self.flip(self.cursor),
            PlanKey::Left => {
                if let Some(parent) = node.and_then(|node| node.parent) {
                    self.cursor = parent;
                }
            }
            PlanKey::Fold if branch => self.flip(self.cursor),
            PlanKey::Fold => {}
            // A plan of steps alone has nothing more to show of one.
            PlanKey::Details if plan.shape_only() => {}
            PlanKey::Details => {
                self.details = (self.details != Some(self.cursor)).then_some(self.cursor);
            }
            PlanKey::Tree => self.raw = false,
            PlanKey::Raw => self.raw = true,
            // A click lands only on a line shown: one a fold in the same
            // frame hid is left alone.
            PlanKey::At(node) if shown.contains(&node) => self.cursor = node,
            PlanKey::Twisty(node)
                if shown.contains(&node)
                    && plan
                        .nodes
                        .get(node)
                        .is_some_and(|node| !node.children.is_empty()) =>
            {
                self.cursor = node;
                self.flip(node);
            }
            PlanKey::At(_) | PlanKey::Twisty(_) => {}
        }
    }

    fn flip(&mut self, node: usize) {
        if !self.flipped.remove(&node) {
            self.flipped.insert(node);
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const ANALYZE: &str = include_str!("../../tabletist-db/fixtures/plans/analyze.txt");

    fn plan() -> Plan {
        Plan::from_text(ANALYZE).unwrap()
    }

    #[test]
    fn a_light_branch_starts_folded_and_its_children_are_hidden() {
        let view = PlanView::default();
        assert_eq!(view.visible(&plan()), [0, 1, 2, 3, 4]);
        assert!(view.is_folded(&plan(), 4));
    }

    #[test]
    fn the_arrows_walk_the_lines_shown() {
        let plan = plan();
        let mut view = PlanView::default();
        view.apply(&plan, PlanKey::Up);
        assert_eq!(view.cursor, 0);
        for want in [1, 2, 3, 4, 4] {
            view.apply(&plan, PlanKey::Down);
            assert_eq!(view.cursor, want, "the folded Hash's child is not shown");
        }
        view.apply(&plan, PlanKey::Up);
        assert_eq!(view.cursor, 3);
        view.apply(&plan, PlanKey::First);
        assert_eq!(view.cursor, 0);
        view.apply(&plan, PlanKey::Last);
        assert_eq!(view.cursor, 4);
        view.apply(&plan, PlanKey::Right);
        view.apply(&plan, PlanKey::Down);
        assert_eq!(view.cursor, 5);
        view.apply(&plan, PlanKey::Up);
        assert_eq!(view.cursor, 4);
    }

    #[test]
    fn right_opens_then_goes_in_and_left_folds_then_goes_up() {
        let plan = plan();
        let mut view = PlanView {
            cursor: 4,
            ..PlanView::default()
        };
        view.apply(&plan, PlanKey::Right);
        assert!(!view.is_folded(&plan, 4));
        assert_eq!(view.visible(&plan), [0, 1, 2, 3, 4, 5]);
        view.apply(&plan, PlanKey::Right);
        assert_eq!(view.cursor, 5);
        view.apply(&plan, PlanKey::Left);
        assert_eq!(view.cursor, 4, "a leaf goes up");
        view.apply(&plan, PlanKey::Left);
        assert!(view.is_folded(&plan, 4));
        view.apply(&plan, PlanKey::Left);
        assert_eq!(view.cursor, 2);
        view.apply(&plan, PlanKey::Fold);
        assert_eq!(view.visible(&plan), [0, 1, 2]);
    }

    #[test]
    fn enter_opens_and_closes_the_cursor_s_details() {
        let plan = plan();
        let mut view = PlanView {
            cursor: 3,
            ..PlanView::default()
        };
        view.apply(&plan, PlanKey::Details);
        assert_eq!(view.details, Some(3));
        view.apply(&plan, PlanKey::Details);
        assert_eq!(view.details, None);
    }

    #[test]
    fn a_plan_of_steps_alone_opens_no_details() {
        let plan = Plan {
            engine: tabletist_db::plan::Engine::Sqlite,
            ..plan()
        };
        let mut view = PlanView {
            cursor: 3,
            ..PlanView::default()
        };
        view.apply(&plan, PlanKey::Details);
        assert_eq!(view.details, None);
    }

    #[test]
    fn clicks_move_the_cursor_and_fold() {
        let plan = plan();
        let mut view = PlanView::default();
        view.apply(&plan, PlanKey::At(3));
        assert_eq!(view.cursor, 3);
        view.apply(&plan, PlanKey::Twisty(4));
        assert_eq!(view.cursor, 4);
        assert!(!view.is_folded(&plan, 4));
        view.apply(&plan, PlanKey::Twisty(3));
        assert_eq!(view.cursor, 4, "a leaf has no twisty");
        view.apply(&plan, PlanKey::At(99));
        assert_eq!(view.cursor, 4);
        view.apply(&plan, PlanKey::Raw);
        assert!(view.raw);
        view.apply(&plan, PlanKey::Tree);
        assert!(!view.raw);
    }

    #[test]
    fn a_click_on_a_line_a_fold_hid_is_left_alone() {
        let plan = plan();
        let mut view = PlanView::default();
        // Left on the root folds it, and a click on a child queued in the
        // same frame lands after it.
        view.apply(&plan, PlanKey::Left);
        assert_eq!(view.visible(&plan), [0]);
        view.apply(&plan, PlanKey::At(3));
        assert_eq!(view.cursor, 0);
        view.apply(&plan, PlanKey::Twisty(4));
        assert_eq!(view.cursor, 0);
        assert!(view.is_folded(&plan, 4), "the hidden branch is not flipped");
    }

    #[test]
    fn every_key_is_counted_even_one_that_leaves_the_cursor() {
        let plan = plan();
        let mut view = PlanView::default();
        view.apply(&plan, PlanKey::First);
        assert_eq!(view.cursor, 0);
        assert_eq!(view.steps, 1);
        view.apply(&plan, PlanKey::First);
        assert_eq!(view.steps, 2);
    }
}
