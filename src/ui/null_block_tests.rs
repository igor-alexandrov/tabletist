//! Set NULL and Undo one cell pressed over a rectangle of cells, in the
//! desktop looks (`docs/superpowers/specs/2026-12-08-row-delete-and-null-keys-design.md`).

use egui::{Key, Modifiers};
use tabletist_db::Value;

use super::insert_audit_tests::{edits, select, type_key};
use crate::model::{Action, ConnTabId, Pane, TabId};
use crate::testing::Harness;
use crate::theme::Look;

/// The `users` table, four rows, each `meta` holding a value, the grid
/// holding the keyboard.
fn users_in(look: Look) -> (Harness, ConnTabId, TabId) {
    let mut harness = Harness::new();
    harness.set_look(look);
    let tab = harness.connect_fake_as(false);
    harness.app.apply(Action::OpenObject {
        tab,
        object: tabletist_db::ObjectRef::new("main", "users"),
        kind: tabletist_db::ObjectKind::Table,
        pin: true,
    });
    harness.answer_structure(crate::fixtures::fixture_structure());
    let mut page = crate::fixtures::page(4, false);
    for row in &mut page.rows {
        row[2] = Value::Text(r#"{"plan":"pro"}"#.into());
    }
    harness.answer_rows(page);
    let id = harness.app.workspace(tab).unwrap().active_tab.unwrap();
    harness.app.workspace_mut(tab).unwrap().pane = Pane::Grid;
    harness.settle();
    (harness, tab, id)
}

/// The keys of this run: Set NULL, then Undo one cell.
const NULL: (Key, Modifiers) = (Key::Backspace, Modifiers::COMMAND);
const UNDO: (Key, Modifiers) = (Key::Z, Modifiers::COMMAND);

#[test]
fn the_null_key_sets_a_rectangle_and_undo_takes_it_back() {
    for look in [Look::standard(), Look::macos()] {
        let (mut harness, tab, id) = users_in(look);
        // `email` and `meta` of rows 0 to 2.
        select(&mut harness, tab, id, (0, 1));
        harness.press(Key::ArrowDown, Modifiers::SHIFT);
        harness.press(Key::ArrowDown, Modifiers::SHIFT);
        harness.press(Key::ArrowRight, Modifiers::SHIFT);
        harness.press(NULL.0, NULL.1);
        let nulls: Vec<(usize, usize)> = edits(&harness, tab, id).cells.keys().copied().collect();
        assert_eq!(nulls, [(0, 2), (1, 2), (2, 2)], "{}", look.name);
        assert!(edits(&harness, tab, id).deleted.is_empty(), "{}", look.name);
        harness.press(UNDO.0, UNDO.1);
        assert!(edits(&harness, tab, id).cells.is_empty(), "{}", look.name);
    }
}

/// Undo one cell pressed from a field of the row panel takes back that
/// field's cell alone, though a rectangle is still selected in the grid:
/// as Set NULL there sets it alone. In every look, with its own key.
#[test]
fn undo_from_a_field_of_the_row_panel_reverts_its_cell_alone() {
    for look in Look::ALL {
        let (mut harness, tab, id) = users_in(look);
        // `meta` of rows 0 to 2, set NULL, the cursor on row 2.
        harness.app.apply(Action::SelectCell {
            tab,
            id,
            cell: crate::model::CellPos { row: 0, col: 2 },
        });
        harness.app.apply(Action::ExtendBy {
            tab,
            id,
            rows: 2,
            cols: 0,
        });
        harness.app.apply(Action::SetNull { tab, id });
        assert_eq!(edits(&harness, tab, id).cells.len(), 3, "{}", look.name);
        // The keyboard on the panel's `meta` field.
        let workspace = harness.app.workspace_mut(tab).unwrap();
        workspace.object_tab_mut(id).unwrap().focus_field = Some(2);
        harness.settle();
        if look.terminal {
            type_key(&mut harness, Key::U, "u");
        } else {
            harness.press(UNDO.0, UNDO.1);
        }
        let left: Vec<(usize, usize)> = edits(&harness, tab, id).cells.keys().copied().collect();
        assert_eq!(left, [(0, 2), (1, 2)], "{}", look.name);
    }
}
