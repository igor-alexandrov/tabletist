//! A button's tooltip names its command's key after the command's name,
//! as the keymap writes it for the look (dimmed, as the design has it),
//! and the key that holds in the pane the button is in. A command with no
//! key there keeps its name alone (#377).

use egui::accesskit::Role;
use tabletist_db::{ObjectKind, ObjectRef};

use super::insert_audit_tests::{covers_in, select};
use super::tests::hover;
use crate::keymap::{Bind, Command, Keymap, Layout, Overrides, Scope};
use crate::model::{Action, ConnTabId, Pane, TabId};
use crate::testing::{Harness, bounds};
use crate::theme::Look;

/// What a pointer over the button named `name` reads, with every other
/// name on screen.
fn under_pointer(harness: &mut Harness, name: &str) -> Vec<String> {
    let tree = harness.settle();
    let at = bounds(&tree, name, Role::Button)
        .unwrap_or_else(|| panic!("no button {name:?}: {:?}", crate::testing::labels(&tree)));
    hover(harness, at.center())
}

/// Asserts that a pointer over the button `name` reads `tip`.
fn reads(harness: &mut Harness, name: &str, tip: &str) {
    let said = under_pointer(harness, name);
    assert!(said.iter().any(|label| label == tip), "{name}: {said:?}");
}

/// The Bookshop's covers in `look`, a page with more after it, so the
/// page arrows and the count are on.
fn paged(look: Look) -> (Harness, ConnTabId, TabId) {
    let mut harness = Harness::new();
    harness.set_look(look);
    let tab = harness.connect_fake();
    harness.app.apply(Action::OpenObject {
        tab,
        object: ObjectRef::new("main", "book_covers"),
        kind: ObjectKind::Table,
        pin: true,
    });
    harness.answer_structure(crate::testing::book_covers_structure());
    let mut page = crate::testing::book_covers_page(3);
    page.has_more = true;
    harness.answer_rows(page);
    let id = harness.app.workspace(tab).unwrap().active_tab.unwrap();
    harness.app.workspace_mut(tab).unwrap().pane = Pane::Grid;
    harness.settle();
    (harness, tab, id)
}

#[test]
fn the_trees_reload_names_the_key_that_reloads_the_tree() {
    // The terminal look draws no reload button: `R` is in its status line.
    for (look, tip) in [
        (Look::macos(), "Reload ⌘R"),
        (Look::standard(), "Reload Ctrl+R"),
    ] {
        let (mut harness, _, _) = covers_in(look);
        reads(&mut harness, "Reload objects", tip);
    }
}

#[test]
fn a_key_of_your_own_is_the_one_the_tooltip_names() {
    let (mut harness, _, _) = covers_in(Look::macos());
    let overrides = Overrides {
        // Reload's row is the table's, and its keys are the tree's too.
        binds: vec![Bind {
            scope: Scope::Grid,
            table: "grid",
            keys: "f5",
            command: Command::Reload,
            note: None,
        }],
        unbinds: Vec::new(),
    };
    let (keymap, refused) = Keymap::with(Layout::Mac, &overrides);
    assert!(refused.is_empty(), "{refused:?}");
    harness.app.keymap = std::sync::Arc::new(keymap);
    reads(&mut harness, "Reload objects", "Reload F5");
}

/// The macOS and Windows looks' row panel. The terminal look's header
/// writes its keys in the line (`[ ] row`, `esc ×`).
#[test]
fn the_row_panels_close_names_the_rows_key_and_its_arrows_have_none() {
    for (look, close) in [
        (Look::macos(), "Close the row panel ⇧⌘R"),
        (Look::standard(), "Close the row panel Ctrl+Shift+R"),
    ] {
        let (mut harness, tab, id) = covers_in(look);
        select(&mut harness, tab, id, (0, 0));
        // No key closes the panel from inside it: the × names the one
        // that does from the rows beside it.
        reads(&mut harness, "Close the row panel", close);
        // The rows are stepped by the arrows in the panel's header, which
        // are no key of the buttons': their names stand alone.
        let said = under_pointer(&mut harness, "Next row");
        assert!(
            !said.iter().any(|label| label.starts_with("Next row ")),
            "{}: {said:?}",
            look.name
        );
    }
}

#[test]
fn the_panel_toggles_name_their_keys() {
    let (mut harness, _, _) = covers_in(Look::omarchy());
    reads(
        &mut harness,
        "Show or hide the sidebar",
        "Show or hide the sidebar ctrl+b",
    );
    reads(
        &mut harness,
        "Show or hide the row panel",
        "Show or hide the row panel ctrl+shift+r",
    );
    let (mut harness, _, _) = covers_in(Look::macos());
    reads(
        &mut harness,
        "Show or hide the row panel",
        "Show or hide the row panel ⇧⌘R",
    );
}

#[test]
fn only_the_tab_in_front_names_the_key_that_closes_it() {
    let (mut harness, tab, _) = covers_in(Look::macos());
    harness.app.apply(Action::OpenObject {
        tab,
        object: ObjectRef::new("main", "authors"),
        kind: ObjectKind::Table,
        pin: true,
    });
    harness.settle();
    reads(&mut harness, "Close authors", "Close authors ⌘W");
    // The pointer over the tab behind shows its ×, which ⌘W does not
    // close.
    let behind = harness.painted_rect("book_covers").unwrap().center();
    hover(&mut harness, behind);
    let said = under_pointer(&mut harness, "Close book_covers");
    assert!(
        said.iter().any(|label| label == "Close book_covers"),
        "{said:?}"
    );
    assert!(!said.iter().any(|label| label == "Close book_covers ⌘W"));
}

#[test]
fn the_page_arrows_name_their_keys() {
    for (look, next, previous) in [
        (Look::macos(), "Next page ⌥⌘→", "Previous page ⌥⌘←"),
        (
            Look::standard(),
            "Next page Ctrl+Alt+Right",
            "Previous page Ctrl+Alt+Left",
        ),
    ] {
        let (mut harness, tab, object_tab) = paged(look);
        reads(&mut harness, "Next page", next);
        harness.app.apply(Action::NextPage { tab, object_tab });
        let mut page = crate::testing::book_covers_page(3);
        page.has_more = true;
        harness.answer_rows(page);
        reads(&mut harness, "Previous page", previous);
    }
}

#[test]
fn cancel_query_names_the_key_that_cancels() {
    let (mut harness, tab, object_tab) = paged(Look::macos());
    harness.app.apply(Action::CountRows { tab, object_tab });
    reads(&mut harness, "Cancel query", "Cancel query ⌘.");
}

#[test]
fn the_connection_dialogs_close_names_its_key() {
    // The terminal look's dialog has no ×: its line says esc.
    for (look, tip) in [
        (Look::macos(), "Close esc"),
        (Look::standard(), "Close Esc"),
    ] {
        let mut harness = Harness::new();
        harness.set_look(look);
        harness.app.apply(Action::NewConnection);
        let name = look.label("Close");
        reads(&mut harness, &name, tip);
    }
}

#[test]
fn the_view_switch_names_the_key_of_each_view() {
    for (look, tip) in [
        (Look::macos(), "Structure ⌃⌘2"),
        (Look::standard(), "Structure Alt+2"),
    ] {
        let (mut harness, _, _) = covers_in(look);
        let tree = harness.settle();
        let at = bounds(&tree, "Structure", Role::Tab).expect("the Structure view's tab");
        let said = hover(&mut harness, at.center());
        assert!(said.iter().any(|label| label == tip), "{said:?}");
    }
}

#[test]
fn the_agents_button_names_its_key() {
    let (mut harness, _, _) = covers_in(Look::macos());
    reads(&mut harness, "Agents, Server off", "Agents ⌥⌘A");
}

#[test]
fn the_connections_button_names_its_key() {
    // The terminal look lowers the name, and the keymap writes its key.
    for (look, tip) in [
        (Look::macos(), "Connections ⌘O"),
        (Look::omarchy(), "connections ctrl+shift+c"),
    ] {
        let (mut harness, _, _) = covers_in(look);
        reads(&mut harness, "Connections", tip);
    }
}
