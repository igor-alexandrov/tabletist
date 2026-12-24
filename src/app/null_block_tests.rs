//! Set NULL and Undo one cell over a rectangle of cells
//! (`docs/superpowers/specs/2026-12-08-row-delete-and-null-keys-design.md`,
//! changes 2 and 3), on the `users` table of the fixtures: `id` is the
//! key, `email` is NOT NULL, `meta` may be NULL.

use super::*;
use crate::model::{CellPos, ConnTabId, TabId};
use crate::testing::Harness;
use tabletist_db::{NewValue, Value};

fn at(row: usize, col: usize) -> CellPos {
    CellPos { row, col }
}

/// The `users` table, four rows, each `meta` holding a value.
fn users(harness: &mut Harness) -> (ConnTabId, TabId) {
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
    let id = harness
        .app
        .workspace(tab)
        .and_then(|workspace| workspace.active_tab)
        .expect("the table's tab is open");
    (tab, id)
}

fn object(harness: &Harness, tab: ConnTabId, id: TabId) -> &crate::model::ObjectTab {
    harness.app.workspace(tab).unwrap().object_tab(id).unwrap()
}

/// The pending cells, by row and column, each `true` where it is NULL.
fn pending(harness: &Harness, tab: ConnTabId, id: TabId) -> Vec<((usize, usize), bool)> {
    object(harness, tab, id)
        .edits
        .cells
        .iter()
        .map(|(key, cell)| (*key, matches!(cell.new, NewValue::Null)))
        .collect()
}

/// Puts the cursor on `from` and draws the rectangle to `to`, as Shift
/// with the arrows does.
fn rectangle(harness: &mut Harness, tab: ConnTabId, id: TabId, from: CellPos, to: CellPos) {
    harness.app.apply(Action::SelectCell {
        tab,
        id,
        cell: from,
    });
    harness.app.apply(Action::ExtendBy {
        tab,
        id,
        rows: to.row as isize - from.row as isize,
        cols: to.col as isize - from.col as isize,
    });
}

#[test]
fn null_is_set_in_every_cell_of_a_rectangle_its_column_takes() {
    let mut harness = Harness::new();
    let (tab, id) = users(&mut harness);
    // `email` and `meta` of rows 0 to 2: `email` takes no NULL.
    rectangle(&mut harness, tab, id, at(0, 1), at(2, 2));
    harness.app.apply(Action::SetNull { tab, id });
    assert_eq!(
        pending(&harness, tab, id),
        [((0, 2), true), ((1, 2), true), ((2, 2), true)]
    );
    // Some cell took a NULL: nothing is said of `email`.
    assert!(object(&harness, tab, id).edits.why.is_none());
    // The rectangle stands, for the undo.
    assert_eq!(object(&harness, tab, id).block_cells().len(), 6);
}

#[test]
fn a_rectangle_of_not_null_cells_says_why_on_the_cursor() {
    let mut harness = Harness::new();
    let (tab, id) = users(&mut harness);
    rectangle(&mut harness, tab, id, at(0, 1), at(2, 1));
    harness.app.apply(Action::SetNull { tab, id });
    assert!(pending(&harness, tab, id).is_empty());
    assert_eq!(
        object(&harness, tab, id).edits.why,
        Some((at(2, 1), crate::edit::Lock::NotNull))
    );
}

#[test]
fn a_cell_that_loaded_null_has_its_change_reverted() {
    let mut harness = Harness::new();
    let (tab, id) = harness.editable();
    // The fixture's `meta` is NULL from row 1 down. A value typed into
    // rows 1 and 2 is pending.
    for row in [1, 2] {
        harness.app.apply(Action::SelectCell {
            tab,
            id,
            cell: at(row, 2),
        });
        harness.app.apply(Action::EditCell {
            tab,
            id,
            cell: at(row, 2),
            start: crate::model::EditStart::Typed("{}".into()),
        });
        let then = crate::model::Advance::Stay;
        harness.app.apply(Action::CommitEdit { tab, id, then });
    }
    assert_eq!(pending(&harness, tab, id).len(), 2);
    // NULL over rows 0 to 2: row 0 becomes NULL, rows 1 and 2 go back.
    rectangle(&mut harness, tab, id, at(0, 2), at(2, 2));
    harness.app.apply(Action::SetNull { tab, id });
    assert_eq!(pending(&harness, tab, id), [((0, 2), true)]);
}

#[test]
fn a_field_of_the_row_panel_sets_its_own_cell_alone() {
    let mut harness = Harness::new();
    let (tab, id) = users(&mut harness);
    rectangle(&mut harness, tab, id, at(0, 2), at(2, 2));
    harness.app.apply(Action::SetFieldNull { tab, id });
    assert_eq!(pending(&harness, tab, id), [((2, 2), true)]);
}

#[test]
fn a_marked_row_in_the_rectangle_stays_marked() {
    let mut harness = Harness::new();
    let (tab, id) = users(&mut harness);
    harness.app.apply(Action::SelectCell {
        tab,
        id,
        cell: at(1, 2),
    });
    harness.app.apply(Action::DeleteRow { tab, id });
    assert!(object(&harness, tab, id).edits.deleted.contains_key(&1));
    rectangle(&mut harness, tab, id, at(0, 2), at(2, 2));
    harness.app.apply(Action::SetNull { tab, id });
    assert_eq!(pending(&harness, tab, id), [((0, 2), true), ((2, 2), true)]);
    assert!(object(&harness, tab, id).edits.deleted.contains_key(&1));
}

#[test]
fn undo_on_the_rectangle_takes_the_whole_null_back() {
    let mut harness = Harness::new();
    let (tab, id) = users(&mut harness);
    rectangle(&mut harness, tab, id, at(0, 1), at(2, 2));
    harness.app.apply(Action::SetNull { tab, id });
    assert_eq!(pending(&harness, tab, id).len(), 3);
    harness.app.apply(Action::RevertCell {
        tab,
        id,
        cell: None,
    });
    assert!(pending(&harness, tab, id).is_empty());
}

#[test]
fn undo_with_no_range_reverts_the_cursor_cell_alone() {
    let mut harness = Harness::new();
    let (tab, id) = users(&mut harness);
    rectangle(&mut harness, tab, id, at(0, 2), at(2, 2));
    harness.app.apply(Action::SetNull { tab, id });
    harness.app.apply(Action::SelectCell {
        tab,
        id,
        cell: at(1, 2),
    });
    harness.app.apply(Action::RevertCell {
        tab,
        id,
        cell: None,
    });
    assert_eq!(pending(&harness, tab, id), [((0, 2), true), ((2, 2), true)]);
}

#[test]
fn undo_on_the_rectangle_restores_a_marked_row_once() {
    let mut harness = Harness::new();
    let (tab, id) = users(&mut harness);
    harness.app.apply(Action::SelectCell {
        tab,
        id,
        cell: at(1, 2),
    });
    harness.app.apply(Action::DeleteRow { tab, id });
    // Two columns of the marked row are in the rectangle.
    rectangle(&mut harness, tab, id, at(0, 1), at(2, 2));
    harness.app.apply(Action::RevertCell {
        tab,
        id,
        cell: None,
    });
    assert!(object(&harness, tab, id).edits.deleted.is_empty());
}
