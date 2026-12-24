//! The sidebar's way into quick open: the find button in the schema
//! header on macOS and Windows, and the line naming quick open's key over
//! the terminal look's key hints.

use egui::accesskit::Role;
use egui::{Key, Modifiers};

use crate::model::{ConnTabId, Dialog, Pane};
use crate::testing::{Harness, bookshop_objects, fixture_connection};
use crate::theme::Look;

/// The Bookshop, connected in `look`.
fn bookshop(look: Look) -> (Harness, ConnTabId) {
    let mut harness = Harness::new();
    harness.set_look(look);
    let tab = harness.connect_with(fixture_connection(), bookshop_objects());
    harness.settle();
    (harness, tab)
}

/// Where the find button sits.
fn find(harness: &mut Harness) -> egui::Rect {
    let tree = harness.settle();
    crate::testing::bounds(&tree, "Find any object", Role::Button).expect("the find button")
}

/// Whether the find button is said to be pressed (a selected button is
/// toggled to a screen reader).
fn find_pressed(harness: &mut Harness) -> bool {
    let tree = harness.settle();
    let id = crate::testing::node(&tree, "Find any object", Role::Button).expect("the find button");
    tree.nodes
        .iter()
        .find(|(node, _)| *node == id)
        .is_some_and(|(_, node)| node.toggled() == Some(egui::accesskit::Toggled::True))
}

/// The find button sits in the schema header's row, where the field's row
/// was taken out, and is lit (said as pressed) while quick open shows.
#[test]
fn the_find_button_sits_in_the_schema_header_and_lights_with_quick_open() {
    for look in [Look::macos(), Look::standard()] {
        let (mut harness, _tab) = bookshop(look);
        let tree = harness.settle();
        let schema =
            crate::testing::bounds(&tree, "Schema", Role::ComboBox).expect("the schema picker");
        let button = find(&mut harness);
        assert!(
            (button.center().y - schema.center().y).abs() <= 1.0,
            "the find button at {button:?} is off the schema row {schema:?} in {}",
            look.name
        );
        assert!(button.left() > schema.right(), "{}", look.name);
        assert!(!find_pressed(&mut harness), "{}", look.name);
        harness.press(Key::P, Modifiers::COMMAND);
        assert!(
            matches!(harness.app.dialog, Some(Dialog::QuickOpen(_))),
            "{}",
            look.name
        );
        assert!(find_pressed(&mut harness), "{}", look.name);
        harness.press(Key::Escape, Modifiers::NONE);
        assert!(!find_pressed(&mut harness), "{}", look.name);
    }
}

/// Asks the sidebar's divider, as a screen reader would, to step narrower
/// (`Decrement`) or to go to a fraction of the window (`SetValue`).
fn divider(harness: &mut Harness, action: egui::accesskit::Action, value: Option<f64>) {
    let tree = harness.settle();
    // The sidebar's divider: the leftmost.
    let (divider, _) = tree
        .nodes
        .iter()
        .filter(|(_, node)| node.role() == Role::Splitter)
        .filter_map(|(id, node)| Some((*id, node.bounds()?.x0)))
        .min_by(|(_, a), (_, b)| a.total_cmp(b))
        .expect("the sidebar's divider");
    harness.frame(vec![egui::Event::AccessKitActionRequest(
        egui::accesskit::ActionRequest {
            target_tree: egui::accesskit::TreeId::ROOT,
            target_node: divider,
            action,
            data: value.map(egui::accesskit::ActionData::NumericValue),
        },
    )]);
    harness.settle();
}

/// The find button gives way before the schema's name: at the default
/// width it shows its keycap; narrower, the keycap goes first and the
/// button is the magnifier alone, with the name still drawn left of it;
/// at the narrowest the button goes too, and the menu keeps its name.
#[test]
fn the_find_button_gives_way_in_a_narrow_sidebar() {
    for look in [Look::macos(), Look::standard()] {
        let (mut harness, _tab) = bookshop(look);
        let wide = find(&mut harness);
        assert!(
            wide.width() > 28.5,
            "no keycap at the default width in {}: {wide:?}",
            look.name
        );
        let mut narrow = None;
        for _ in 0..12 {
            divider(&mut harness, egui::accesskit::Action::Decrement, None);
            let tree = harness.settle();
            match crate::testing::bounds(&tree, "Find any object", Role::Button) {
                Some(button) if button.width() < 28.5 => {
                    narrow = Some(button);
                    break;
                }
                Some(_) => {}
                None => panic!("the button went before its keycap in {}", look.name),
            }
        }
        let narrow = narrow.unwrap_or_else(|| panic!("the keycap stayed in {}", look.name));
        assert!(
            (narrow.width() - 28.0).abs() < 0.5,
            "{}: {narrow:?}",
            look.name
        );
        // The schema's name (or what of it fits) is still drawn left of
        // it, on its row.
        let named = harness.text_rects.iter().any(|(text, rect)| {
            let kept = text.trim_end_matches('…').to_lowercase();
            (kept.is_empty() && text.ends_with('…')
                || !kept.is_empty() && "main".starts_with(&kept))
                && (rect.center().y - narrow.center().y).abs() <= 2.0
                && rect.right() <= narrow.left()
        });
        assert!(named, "no schema name beside the button in {}", look.name);
        // At the narrowest the button goes; the menu stays, clear of the
        // switch.
        divider(&mut harness, egui::accesskit::Action::SetValue, Some(0.0));
        assert!(!harness.has("Find any object"), "{}", look.name);
        let tree = harness.settle();
        let picker = crate::testing::bounds(&tree, "Schema", Role::ComboBox).expect("the menu");
        let switch = crate::testing::bounds(&tree, "Tree", Role::RadioButton).expect("the switch");
        assert!(
            picker.right() < switch.left(),
            "{}: {picker:?} {switch:?}",
            look.name
        );
    }
}

/// The terminal look has no find button: its `/` line stays, and the key
/// hints under the tree start with quick open's key on a line of its own,
/// in the text colour, and in the accent while the tree has the keys.
#[test]
fn the_terminal_hints_name_quick_open_first() {
    let (mut harness, tab) = bookshop(Look::omarchy());
    assert!(!harness.has("Find any object"));
    harness.app.workspace_mut(tab).unwrap().pane = Pane::Grid;
    harness.settle();
    let palette = harness.app.palette;
    // The line, as the keymap writes the key.
    let key = harness.app.keymap.key(
        crate::keymap::Layout::Omarchy,
        crate::keymap::Command::FindObject,
    );
    let line = format!("{} find any object", key.as_str());
    assert_eq!(harness.painted_color(&line), Some(palette.text));
    // On a line of its own, over the other hints.
    let hints = harness
        .text_rects
        .iter()
        .find(|(text, _)| text.ends_with("export table"))
        .map(|(_, rect)| *rect)
        .expect("the other hints");
    let first = harness.painted_rect(&line).expect("the line");
    assert!(first.bottom() <= hints.top() + 0.5, "{first:?} {hints:?}");
    harness.app.workspace_mut(tab).unwrap().pane = Pane::Tree;
    harness.settle();
    assert_eq!(harness.painted_color(&line), Some(palette.accent));
}

/// At the narrowest sidebar the hints wrap to more lines than the footer's
/// three, and the footer grows with them: the last hint stays inside the
/// sidebar and the tree ends above quick open's line.
#[test]
fn the_terminal_footer_grows_as_its_hints_wrap() {
    let (mut harness, _tab) = bookshop(Look::omarchy());
    divider(&mut harness, egui::accesskit::Action::SetValue, Some(0.0));
    let tree = harness.settle();
    let key = harness.app.keymap.key(
        crate::keymap::Layout::Omarchy,
        crate::keymap::Command::FindObject,
    );
    let line = format!("{} find any object", key.as_str());
    let first = harness.painted_rect(&line).expect("quick open's line");
    // The sidebar's hints: left of its divider (the grid has its own).
    let hints = harness
        .text_rects
        .iter()
        .find(|(text, rect)| text.ends_with("export table") && rect.left() < first.right())
        .map(|(_, rect)| *rect)
        .expect("the other hints");
    // More than the three lines the footer keeps at the least.
    assert!(
        first.height() + hints.height() > 3.0 * 15.0 + 0.5,
        "{first:?} {hints:?}"
    );
    let sidebar = tree
        .nodes
        .iter()
        .filter(|(_, node)| node.role() == Role::Splitter)
        .filter_map(|(_, node)| node.bounds())
        .min_by(|a, b| a.x0.total_cmp(&b.x0))
        .expect("the sidebar's divider");
    assert!(
        hints.bottom() <= sidebar.y1 as f32 - 8.0 + 0.5,
        "{hints:?} {sidebar:?}"
    );
    let objects = crate::testing::bounds(&tree, "Objects", Role::Tree).expect("the tree");
    assert!(
        objects.bottom() <= first.top() + 0.5,
        "{objects:?} {first:?}"
    );
}
