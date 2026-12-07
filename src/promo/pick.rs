//! Which node a step's label means. A tree holds several of one name: a
//! table's is a tree item, a tab and a heading once it is open, and a
//! column's is its header and a choice in a filter's menu. egui hands its
//! nodes over in no set order, so the first of them is any of them.
//!
//! - `open` takes the sidebar tree's items alone, named with what each is
//!   after its name: "books, table" ([`tree_items`]).
//! - `click` takes the node with the label, whatever its role
//!   ([`candidates`]).
//! - Of several, [`choose`] takes the one in an area over the window (a
//!   popup, a menu, a dialog), which a click there would reach. Otherwise
//!   none: the runner then names them all, for the scenario to say another.
//!
//! No GPU here, so the tests run in the normal suite.

use std::collections::{HashMap, HashSet};

use egui::accesskit::{NodeId, Role, TreeUpdate};

/// A node a step's label could mean.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Candidate {
    /// The node itself: a field, where a label stands for it.
    pub id: NodeId,
    pub role: Role,
    /// In window points.
    pub rect: egui::Rect,
    /// In an area over the window (a popup, a menu, a dialog), not in the
    /// window's own UI.
    pub over: bool,
}

/// What a label picked.
#[derive(Debug, PartialEq)]
pub enum Pick {
    /// No node with bounds has the label.
    Nothing,
    One(egui::Rect),
    /// Several, and none of them is the only one over the window.
    Ambiguous(Vec<Candidate>),
}

/// The nodes called `label` that have bounds, whatever their role. Plain
/// labels carry their text as the value, so that counts as the name too.
pub fn candidates(tree: &TreeUpdate, label: &str) -> Vec<Candidate> {
    named(tree, |name| name == label)
}

/// The nodes with bounds whose name passes `wanted`, whatever their role.
/// A label that names a field (a row's "name" beside its text field,
/// which egui ties to the field, not the field to its text) stands for
/// the field: a click on what the label says means the field. A field
/// named both ways, its text what its label says, is one candidate. A
/// text field's text is a run inside it, named as the field is: the field
/// is meant, so a run under a field that is a candidate is not one, even
/// where its bounds run past the field's (egui keeps the whole row's).
fn named(tree: &TreeUpdate, wanted: impl Fn(&str) -> bool) -> Vec<Candidate> {
    let parents: HashMap<NodeId, NodeId> = tree
        .nodes
        .iter()
        .flat_map(|(id, node)| node.children().iter().map(move |child| (*child, *id)))
        .collect();
    let roles: HashMap<NodeId, Role> = tree
        .nodes
        .iter()
        .map(|(id, node)| (*id, node.role()))
        .collect();
    let mut labelled: HashMap<NodeId, Vec<NodeId>> = HashMap::new();
    for (id, node) in &tree.nodes {
        for label in node.labelled_by() {
            labelled.entry(*label).or_default().push(*id);
        }
    }
    let nodes: HashMap<NodeId, &egui::accesskit::Node> =
        tree.nodes.iter().map(|(id, node)| (*id, node)).collect();
    let mut seen = HashSet::new();
    let found: Vec<Candidate> = tree
        .nodes
        .iter()
        .filter(|(_, node)| node.label().or_else(|| node.value()).is_some_and(&wanted))
        .flat_map(|(id, node)| match labelled.get(id) {
            Some(fields) if node.role() == Role::Label => fields
                .iter()
                .filter_map(|field| Some((field, *nodes.get(field)?)))
                .collect(),
            _ => vec![(id, node)],
        })
        .filter(|(id, _)| seen.insert(**id))
        .filter_map(|(id, node)| {
            let bounds = node.bounds()?;
            Some(Candidate {
                id: *id,
                role: node.role(),
                rect: egui::Rect::from_min_max(
                    egui::pos2(bounds.x0 as f32, bounds.y0 as f32),
                    egui::pos2(bounds.x1 as f32, bounds.y1 as f32),
                ),
                over: over(&parents, &roles, *id),
            })
        })
        .collect();
    let fields: HashSet<NodeId> = found
        .iter()
        .filter(|one| one.role == Role::TextInput)
        .map(|one| one.id)
        .collect();
    let in_field = |id: NodeId| {
        std::iter::successors(parents.get(&id), |above| parents.get(above))
            .any(|above| fields.contains(above))
    };
    found
        .into_iter()
        .filter(|one| one.role != Role::TextRun || !in_field(one.id))
        .collect()
}

/// Whether `id` is in an area over the window. egui gives the root one
/// child for the window's own UI, a container, and one for each area over
/// it, with no role: the child that holds `id` says which.
fn over(parents: &HashMap<NodeId, NodeId>, roles: &HashMap<NodeId, Role>, id: NodeId) -> bool {
    let mut top = id;
    while let Some(parent) = parents.get(&top) {
        if !parents.contains_key(parent) {
            // `parent` is the root.
            break;
        }
        top = *parent;
    }
    roles.get(&top) != Some(&Role::GenericContainer)
}

/// The sidebar tree's items called `object`: the tree items inside the
/// tree called "Objects", the tree's one Tab stop (`ui::sidebar`). An item
/// is named with what it is after its name ("books, table", "book_, 2
/// tables"), so `object` is the name before the kind.
pub fn tree_items(tree: &TreeUpdate, object: &str) -> Vec<Candidate> {
    let Some(area) = candidates(tree, "Objects")
        .into_iter()
        .find(|candidate| candidate.role == Role::Tree)
    else {
        return Vec::new();
    };
    let named_so = format!("{object}, ");
    named(tree, |name| name.starts_with(&named_so))
        .into_iter()
        .filter(|item| item.role == Role::TreeItem && area.rect.contains(item.rect.center()))
        .collect()
}

/// The one of `candidates` a click means: the only one, or else the only
/// one over the window.
pub fn choose(candidates: Vec<Candidate>) -> Pick {
    match candidates.as_slice() {
        [] => return Pick::Nothing,
        [one] => return Pick::One(one.rect),
        _ => {}
    }
    let over: Vec<&Candidate> = candidates.iter().filter(|one| one.over).collect();
    match over.as_slice() {
        [one] => Pick::One(one.rect),
        _ => Pick::Ambiguous(candidates),
    }
}

#[cfg(test)]
mod tests {
    use egui::accesskit::{Node, TreeId, TreeInfo};

    use super::*;

    /// A node as the test lays it out: its role, label, bounds and
    /// children.
    struct Laid(u64, Role, Option<&'static str>, Option<[f64; 4]>, Vec<u64>);

    fn tree(laid: Vec<Laid>) -> TreeUpdate {
        let nodes = laid
            .into_iter()
            .map(|Laid(id, role, label, bounds, children)| {
                let mut node = Node::new(role);
                if let Some(label) = label {
                    node.set_label(label);
                }
                if let Some([x0, y0, x1, y1]) = bounds {
                    node.set_bounds(egui::accesskit::Rect { x0, y0, x1, y1 });
                }
                node.set_children(children.into_iter().map(NodeId).collect::<Vec<_>>());
                (NodeId(id), node)
            })
            .collect();
        TreeUpdate {
            nodes,
            tree: Some(TreeInfo::new(NodeId(0))),
            tree_id: TreeId::ROOT,
            focus: NodeId(0),
        }
    }

    /// The window with `books` open and a filter's column menu showing,
    /// as the runner saw it: the tree's item ("books, table"), the tab's
    /// title, the heading, the column header and the menu's choice. The
    /// tree also holds a group, `book_`, open on its `book_covers`.
    fn window() -> TreeUpdate {
        use Role::{Button, GenericContainer, Label, Tree, TreeItem, Unknown, Window};
        tree(vec![
            Laid(0, Window, None, None, vec![1, 9]),
            Laid(
                1,
                GenericContainer,
                None,
                None,
                vec![2, 3, 4, 5, 6, 7, 8, 12, 13],
            ),
            Laid(
                2,
                Tree,
                Some("Objects"),
                Some([0.0, 156.0, 248.0, 651.0]),
                vec![],
            ),
            Laid(
                3,
                TreeItem,
                Some("books, table"),
                Some([0.0, 204.0, 248.0, 228.0]),
                vec![],
            ),
            Laid(
                4,
                Label,
                Some("books"),
                Some([269.0, 111.0, 316.0, 133.0]),
                vec![],
            ),
            Laid(
                5,
                Button,
                Some("title"),
                Some([313.0, 287.0, 540.0, 332.0]),
                vec![],
            ),
            Laid(
                6,
                Button,
                Some("books"),
                Some([249.0, 60.0, 399.0, 96.0]),
                vec![],
            ),
            Laid(7, Button, Some("Lanterns"), None, vec![]),
            Laid(
                8,
                Button,
                Some("Lanterns"),
                Some([313.0, 406.0, 540.0, 443.0]),
                vec![],
            ),
            Laid(
                9,
                Unknown,
                None,
                Some([261.0, 248.0, 421.0, 454.0]),
                vec![10],
            ),
            Laid(10, GenericContainer, None, None, vec![11]),
            Laid(
                11,
                Button,
                Some("title"),
                Some([266.0, 282.0, 416.0, 310.0]),
                vec![],
            ),
            Laid(
                12,
                TreeItem,
                Some("book_, 2 tables"),
                Some([0.0, 228.0, 248.0, 252.0]),
                vec![],
            ),
            Laid(
                13,
                TreeItem,
                Some("book_covers, table"),
                Some([0.0, 252.0, 248.0, 276.0]),
                vec![],
            ),
        ])
    }

    fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> egui::Rect {
        egui::Rect::from_min_max(egui::pos2(x0, y0), egui::pos2(x1, y1))
    }

    #[test]
    fn open_takes_the_tree_s_item_of_the_names_on_screen() {
        let window = window();
        assert_eq!(candidates(&window, "books").len(), 2);
        assert_eq!(
            choose(tree_items(&window, "books")),
            Pick::One(rect(0.0, 204.0, 248.0, 228.0))
        );
        assert_eq!(choose(tree_items(&window, "title")), Pick::Nothing);
    }

    #[test]
    fn open_names_an_item_by_the_name_before_its_kind() {
        let window = window();
        assert_eq!(
            choose(tree_items(&window, "book_covers")),
            Pick::One(rect(0.0, 252.0, 248.0, 276.0))
        );
        assert_eq!(
            choose(tree_items(&window, "book_")),
            Pick::One(rect(0.0, 228.0, 248.0, 252.0))
        );
        assert_eq!(choose(tree_items(&window, "book")), Pick::Nothing);
        assert_eq!(choose(tree_items(&window, "books, table")), Pick::Nothing);
    }

    #[test]
    fn a_click_takes_the_only_node_with_bounds() {
        assert_eq!(
            choose(candidates(&window(), "Lanterns")),
            Pick::One(rect(313.0, 406.0, 540.0, 443.0))
        );
        assert_eq!(choose(candidates(&window(), "Raw WHERE")), Pick::Nothing);
    }

    #[test]
    fn of_several_a_click_takes_the_one_over_the_window() {
        let found = candidates(&window(), "title");
        assert_eq!(found.iter().filter(|one| one.over).count(), 1);
        assert_eq!(choose(found), Pick::One(rect(266.0, 282.0, 416.0, 310.0)));
    }

    #[test]
    fn a_field_is_taken_by_its_text_not_the_run_inside_it() {
        use Role::{GenericContainer, TextInput, TextRun, Window};
        let window = tree(vec![
            Laid(0, Window, None, None, vec![1]),
            Laid(1, GenericContainer, None, None, vec![2]),
            Laid(
                2,
                TextInput,
                Some("bookshop_2"),
                Some([714.0, 623.0, 904.0, 651.0]),
                vec![3],
            ),
            Laid(
                3,
                TextRun,
                Some("bookshop_2"),
                Some([719.5, 628.0, 797.5, 645.0]),
                vec![],
            ),
        ]);
        assert_eq!(
            choose(candidates(&window, "bookshop_2")),
            Pick::One(rect(714.0, 623.0, 904.0, 651.0))
        );
    }

    #[test]
    fn a_field_is_taken_by_its_text_even_when_the_text_runs_past_it() {
        use Role::{GenericContainer, TextInput, TextRun, Window};
        let long: &'static str = "W".repeat(200).leak();
        let window = tree(vec![
            Laid(0, Window, None, None, vec![1]),
            Laid(1, GenericContainer, None, None, vec![2, 4]),
            Laid(
                2,
                TextInput,
                Some(long),
                Some([714.0, 623.0, 904.0, 651.0]),
                vec![3],
            ),
            // egui keeps the whole row's bounds: far past the field.
            Laid(
                3,
                TextRun,
                Some(long),
                Some([719.5, 628.0, 2719.5, 645.0]),
                vec![],
            ),
            // Another run of the same text, in no field, is still a candidate.
            Laid(
                4,
                TextRun,
                Some(long),
                Some([20.0, 20.0, 220.0, 37.0]),
                vec![],
            ),
        ]);
        let Pick::Ambiguous(found) = choose(candidates(&window, long)) else {
            panic!("the field and the run outside it are two");
        };
        assert_eq!(
            found.iter().map(|one| one.id).collect::<Vec<_>>(),
            [NodeId(2), NodeId(4)]
        );
    }

    #[test]
    fn a_label_that_names_a_field_stands_for_the_field() {
        use Role::{GenericContainer, Label, TextInput, Window};
        let mut window = tree(vec![
            Laid(0, Window, None, None, vec![1]),
            Laid(1, GenericContainer, None, None, vec![2, 3]),
            Laid(
                2,
                Label,
                Some("name"),
                Some([228.0, 143.0, 258.0, 160.0]),
                vec![],
            ),
            Laid(
                3,
                TextInput,
                None,
                Some([392.0, 138.0, 971.0, 167.0]),
                vec![],
            ),
        ]);
        let field = window
            .nodes
            .iter_mut()
            .find(|(id, _)| *id == NodeId(3))
            .unwrap();
        field.1.push_labelled_by(NodeId(2));
        assert_eq!(
            choose(candidates(&window, "name")),
            Pick::One(rect(392.0, 138.0, 971.0, 167.0))
        );
    }

    /// A row's "name" label tied to its field, the field's text `text`.
    fn named_field(text: &'static str) -> TreeUpdate {
        use Role::{GenericContainer, Label, TextInput, Window};
        let mut window = tree(vec![
            Laid(0, Window, None, None, vec![1]),
            Laid(1, GenericContainer, None, None, vec![2, 3]),
            Laid(
                2,
                Label,
                Some("name"),
                Some([228.0, 143.0, 258.0, 160.0]),
                vec![],
            ),
            Laid(
                3,
                TextInput,
                None,
                Some([392.0, 138.0, 971.0, 167.0]),
                vec![],
            ),
        ]);
        let field = window
            .nodes
            .iter_mut()
            .find(|(id, _)| *id == NodeId(3))
            .unwrap();
        field.1.push_labelled_by(NodeId(2));
        field.1.set_value(text);
        window
    }

    #[test]
    fn a_field_named_as_its_label_says_is_one_field() {
        let found = candidates(&named_field("name"), "name");
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(choose(found), Pick::One(rect(392.0, 138.0, 971.0, 167.0)));
    }

    #[test]
    fn a_label_s_field_is_named_by_its_own_node() {
        let found = candidates(&named_field("bookshop-exports"), "name");
        assert_eq!(
            found.iter().map(|one| one.id).collect::<Vec<_>>(),
            [NodeId(3)]
        );
    }

    #[test]
    fn of_several_in_the_window_a_click_takes_none() {
        let Pick::Ambiguous(found) = choose(candidates(&window(), "books")) else {
            panic!("two nodes are called books");
        };
        assert_eq!(found.len(), 2);
        assert!(found.iter().all(|one| !one.over));
    }
}
