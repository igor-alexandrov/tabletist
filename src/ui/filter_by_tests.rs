//! Filter by a cell's value: the grid's menu and its keys, and what they
//! do to the filter bar
//! (`docs/superpowers/specs/2026-12-13-filter-by-value-design.md`), on the
//! Bookshop's `book_covers`. What each engine makes of the values is
//! tested with `cell_filter`.

use egui::accesskit::Role;
use egui::{Key, Modifiers, Pos2};
use tabletist_db::{Filter, FilterOp};

use super::insert_audit_tests::{add, covers_in, select, set, type_key};
use crate::backend::Command;
use crate::model::{Action, ConnTabId, Dialog, FilterRow, ObjectTab, TabId};
use crate::testing::Harness;
use crate::theme::Look;

/// The columns of `book_covers` a test clicks in.
const KIND: usize = 2;
const IMAGE: usize = 3;

fn object(harness: &Harness, tab: ConnTabId, id: TabId) -> &ObjectTab {
    let workspace = harness.app.workspace(tab).unwrap();
    workspace.object_tab(id).unwrap()
}

fn filter(column: &str, op: FilterOp, value: &str) -> Filter {
    Filter {
        column: column.into(),
        op,
        value: value.into(),
    }
}

/// How many times the table's rows were asked for.
fn fetches(harness: &Harness) -> usize {
    let sent = harness.app.backend.sent.iter();
    sent.filter(|command| matches!(command, Command::FetchRows { .. }))
        .count()
}

/// A secondary click at `pos`, which opens the grid's menu.
fn secondary(harness: &mut Harness, pos: Pos2) {
    let button = |pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    harness.frame(vec![egui::Event::PointerMoved(pos)]);
    harness.frame(vec![button(true)]);
    harness.frame(vec![button(false)]);
    harness.settle();
}

/// Where the grid draws the text `text`.
fn drawn(harness: &Harness, text: &str) -> Pos2 {
    let rect = harness.painted_rect(text);
    rect.unwrap_or_else(|| panic!("{text} is not drawn"))
        .center()
}

/// The grid's filter rows that the open menu has, and whether each can be
/// picked.
fn offered(harness: &mut Harness) -> Vec<(String, bool)> {
    let tree = harness.settle();
    let mut rows: Vec<_> = tree
        .nodes
        .iter()
        .filter_map(|(_, node)| {
            let label = node.label()?.to_owned();
            let row = label.to_lowercase().starts_with("filter by ");
            row.then(|| (label, !node.is_disabled()))
        })
        .collect();
    // The tree's nodes come in no order.
    rows.sort();
    rows
}

/// The bar shows `filters`, and the table was asked for by them.
fn filtered(harness: &Harness, at: (ConnTabId, TabId), filters: &[Filter]) {
    let object = object(harness, at.0, at.1);
    assert_eq!(object.query.filters, filters);
    let rows: Vec<FilterRow> = filters.iter().map(FilterRow::of).collect();
    assert_eq!(object.filter.rows, rows);
    assert!(object.filter.open, "the bar shows the condition");
    let asked = harness.app.backend.sent.iter().rev();
    let asked = asked.filter_map(|command| match command {
        Command::FetchRows { query, .. } => Some(&query.filters),
        _ => None,
    });
    assert_eq!(asked.into_iter().next().map(Vec::as_slice), Some(filters));
}

#[test]
fn the_menu_filters_by_the_value_under_the_pointer_or_by_the_others() {
    for (row, op) in [
        ("Filter by kind = ebook", FilterOp::Eq),
        ("Filter by kind ≠ ebook", FilterOp::Ne),
    ] {
        let (mut harness, tab, id) = covers_in(Look::macos());
        select(&mut harness, tab, id, (0, 0));
        let pos = drawn(&harness, "ebook");
        secondary(&mut harness, pos);
        assert_eq!(
            offered(&mut harness),
            [
                ("Filter by kind = ebook".to_owned(), true),
                ("Filter by kind ≠ ebook".to_owned(), true),
            ]
        );
        harness.click(row);
        filtered(&harness, (tab, id), &[filter("kind", op, "ebook")]);
        // The bar takes the keyboard from nobody.
        harness.settle();
        assert!(!object(&harness, tab, id).filter.focus);
        assert!(harness.ctx.memory(|memory| memory.focused()).is_none());
        assert!(harness.has("Filter operator"));
    }
}

/// In a larger selection the menu is of the cell that was clicked, not the
/// cursor's.
#[test]
fn the_menu_is_of_the_cell_clicked_in_a_selection() {
    let (mut harness, tab, id) = covers_in(Look::macos());
    select(&mut harness, tab, id, (0, 1));
    harness.press(Key::ArrowDown, Modifiers::SHIFT);
    harness.press(Key::ArrowDown, Modifiers::SHIFT);
    harness.press(Key::ArrowRight, Modifiers::SHIFT);
    let range = object(&harness, tab, id).range.clone();
    assert!(range.is_some());
    let pos = drawn(&harness, "ebook");
    secondary(&mut harness, pos);
    assert_eq!(object(&harness, tab, id).range, range);
    harness.click("Filter by kind = ebook");
    filtered(
        &harness,
        (tab, id),
        &[filter("kind", FilterOp::Eq, "ebook")],
    );
}

#[test]
fn a_rows_number_is_no_cell_to_filter_by() {
    let (mut harness, _, _) = covers_in(Look::macos());
    let tree = harness.settle();
    let row = crate::testing::bounds(&tree, "Row 2", Role::Button).expect("Row 2");
    secondary(&mut harness, row.left_center() + egui::vec2(6.0, 0.0));
    assert!(harness.has("Copy rows as TSV"));
    assert_eq!(offered(&mut harness), []);
}

#[test]
fn a_null_cell_filters_by_is_null_and_is_not_null() {
    for (other, op) in [(false, FilterOp::IsNull), (true, FilterOp::IsNotNull)] {
        let (mut harness, tab, id) = covers_in(Look::macos());
        assert!(object(&harness, tab, id).page().unwrap().rows[1][IMAGE].is_null());
        // The middle of the second row's `image_data`, under its header.
        let across = drawn(&harness, "image_data").x;
        let down = drawn(&harness, "ebook").y;
        secondary(&mut harness, Pos2::new(across, down));
        harness.click(if other {
            "Filter by image_data is not NULL"
        } else {
            "Filter by image_data is NULL"
        });
        filtered(&harness, (tab, id), &[filter("image_data", op, "")]);
    }
}

/// Filters `tab`'s table by the cell `at` and answers with the page it had.
fn by_key(harness: &mut Harness, (tab, id): (ConnTabId, TabId), at: (usize, usize), other: bool) {
    let page = object(harness, tab, id).rows.value.clone().unwrap();
    select(harness, tab, id, at);
    if harness.app.look.terminal {
        type_key(harness, Key::G, "g");
        if other {
            type_key(harness, Key::F, "F");
        } else {
            type_key(harness, Key::F, "f");
        }
    } else if other {
        let held = Modifiers {
            alt: true,
            ..Modifiers::COMMAND
        };
        harness.press(Key::F, held);
    } else {
        harness.press(Key::F, Modifiers::COMMAND | Modifiers::SHIFT);
    }
    if object(harness, tab, id).rows.is_loading() {
        harness.answer_rows(page);
    }
    harness.settle();
}

#[test]
fn the_keys_filter_by_the_cursors_cell_in_every_look() {
    for look in [Look::macos(), Look::standard(), Look::omarchy()] {
        let (mut harness, tab, id) = covers_in(look);
        by_key(&mut harness, (tab, id), (1, KIND), false);
        let kind = filter("kind", FilterOp::Eq, "ebook");
        filtered(&harness, (tab, id), std::slice::from_ref(&kind));
        // The rows keep the keys: the next one is the grid's too.
        by_key(&mut harness, (tab, id), (1, IMAGE), true);
        let image = filter("image_data", FilterOp::IsNotNull, "");
        filtered(&harness, (tab, id), &[kind, image]);
    }
}

/// A condition joins those of the bar, its raw WHERE too, and one that is
/// there already is not added again, nor anything read again for it.
#[test]
fn a_condition_joins_the_ones_set_and_is_not_added_twice() {
    let (mut harness, tab, id) = covers_in(Look::macos());
    let page = object(&harness, tab, id).rows.value.clone().unwrap();
    let typed = FilterRow {
        column: "id".into(),
        op: FilterOp::Gt,
        value: "0".into(),
    };
    let blank = FilterRow {
        column: "id".into(),
        op: FilterOp::Eq,
        value: String::new(),
    };
    let workspace = harness.app.workspace_mut(tab).unwrap();
    let bar = &mut workspace.object_tab_mut(id).unwrap().filter;
    bar.open = true;
    bar.rows = vec![typed, blank];
    bar.raw = true;
    bar.raw_text = "id < 100".into();
    harness.app.apply(Action::ApplyFilters {
        tab,
        object_tab: id,
    });
    harness.answer_rows(page);
    by_key(&mut harness, (tab, id), (1, KIND), false);
    let both = [
        filter("id", FilterOp::Gt, "0"),
        filter("kind", FilterOp::Eq, "ebook"),
    ];
    filtered(&harness, (tab, id), &both);
    let query = &object(&harness, tab, id).query;
    assert_eq!(query.raw_where.as_deref(), Some("id < 100"));
    let before = fetches(&harness);
    by_key(&mut harness, (tab, id), (1, KIND), false);
    filtered(&harness, (tab, id), &both);
    assert_eq!(fetches(&harness), before);
}

/// What was typed in a bar that is closed, and never applied, is not
/// applied unseen with the cell's condition.
#[test]
fn a_closed_bar_gives_what_the_table_is_filtered_by() {
    let (mut harness, tab, id) = covers_in(Look::macos());
    by_key(&mut harness, (tab, id), (1, KIND), false);
    let workspace = harness.app.workspace_mut(tab).unwrap();
    let bar = &mut workspace.object_tab_mut(id).unwrap().filter;
    bar.open = false;
    bar.rows[0].value = "audio".into();
    bar.raw = true;
    bar.raw_text = "id = 1".into();
    by_key(&mut harness, (tab, id), (1, IMAGE), false);
    let both = [
        filter("kind", FilterOp::Eq, "ebook"),
        filter("image_data", FilterOp::IsNull, ""),
    ];
    filtered(&harness, (tab, id), &both);
    assert_eq!(object(&harness, tab, id).query.raw_where, None);
}

/// With changes elsewhere in the table the question comes first, and the
/// condition is added once it is answered.
#[test]
fn pending_edits_are_asked_about_before_the_filter() {
    let (mut harness, tab, id) = covers_in(Look::macos());
    set(&mut harness, tab, id, (0, KIND), "audio");
    let before = fetches(&harness);
    by_key(&mut harness, (tab, id), (1, KIND), false);
    assert!(matches!(harness.app.dialog, Some(Dialog::Leave(_))));
    assert_eq!(fetches(&harness), before);
    assert!(object(&harness, tab, id).filter.rows.is_empty());
    assert!(object(&harness, tab, id).edits.holds());
    harness.app.apply(Action::LeaveStay);
    harness.settle();
    assert!(object(&harness, tab, id).edits.holds());
    assert!(object(&harness, tab, id).filter.rows.is_empty());
    by_key(&mut harness, (tab, id), (1, KIND), false);
    harness.app.apply(Action::LeaveDiscard);
    assert!(!object(&harness, tab, id).edits.holds());
    filtered(
        &harness,
        (tab, id),
        &[filter("kind", FilterOp::Eq, "ebook")],
    );
}

/// A cell whose change is not saved shows what the database does not hold:
/// the menu's rows say why they cannot be picked, and the key too.
#[test]
fn a_pending_cell_and_a_new_rows_are_refused_with_the_reason() {
    for look in [Look::macos(), Look::omarchy()] {
        let (mut harness, tab, id) = covers_in(look);
        let pos = drawn(&harness, "ebook");
        set(&mut harness, tab, id, (1, KIND), "audio");
        harness.settle();
        let before = fetches(&harness);
        secondary(&mut harness, pos);
        let rows = offered(&mut harness);
        assert_eq!(rows.len(), 2, "{rows:?}");
        assert!(rows.iter().all(|(_, picks)| !picks), "{rows:?}");
        assert!(rows[0].0.to_lowercase().ends_with("kind = …"), "{rows:?}");
        harness.press(Key::Escape, Modifiers::NONE);
        let said = |harness: &Harness| {
            let said = crate::ui::toast::said(&harness.ctx);
            said.expect("a reason").to_lowercase()
        };
        by_key(&mut harness, (tab, id), (1, KIND), false);
        assert_eq!(said(&harness), "save or discard this cell's change first");
        let new = crate::edit::new_row(add(&mut harness, tab, id));
        by_key(&mut harness, (tab, id), (new, KIND), true);
        assert_eq!(said(&harness), "this row is not saved yet");
        assert_eq!(fetches(&harness), before);
        assert!(harness.app.dialog.is_none());
        assert!(object(&harness, tab, id).filter.rows.is_empty());
    }
}

/// A visual selection holds the keys back, as it does what acts on a cell.
#[test]
fn a_visual_selection_holds_the_keys_back() {
    let (mut harness, tab, id) = covers_in(Look::omarchy());
    select(&mut harness, tab, id, (1, KIND));
    type_key(&mut harness, Key::V, "v");
    type_key(&mut harness, Key::G, "g");
    type_key(&mut harness, Key::F, "f");
    assert!(object(&harness, tab, id).filter.rows.is_empty());
}

/// Types `typed` in one frame.
fn letters(harness: &mut Harness, typed: &[(Key, &str)]) {
    harness.settle();
    let events = typed.iter().flat_map(|(key, text)| {
        let press = crate::testing::key(*key, Modifiers::NONE);
        [press, egui::Event::Text((*text).into())]
    });
    harness.frame(events.collect());
    harness.settle();
}

/// Keys that come in one frame with a move or an edit filter by nothing:
/// the cell the frame leaves is not the one they were typed at, and one it
/// changes no longer holds what it did. On their own they filter.
#[test]
fn keys_that_share_a_frame_with_a_move_or_an_edit_filter_nothing() {
    let (g, f) = ((Key::G, "g"), (Key::F, "f"));
    for first in [(Key::J, "j"), (Key::X, "x")] {
        let (mut harness, tab, id) = covers_in(Look::omarchy());
        select(&mut harness, tab, id, (1, KIND));
        let before = fetches(&harness);
        letters(&mut harness, &[first, g, f]);
        assert!(
            object(&harness, tab, id).filter.rows.is_empty(),
            "{first:?}"
        );
        assert!(harness.app.dialog.is_none(), "{first:?}");
        assert_eq!(fetches(&harness), before, "{first:?}");
    }
    let (mut harness, tab, id) = covers_in(Look::omarchy());
    select(&mut harness, tab, id, (1, KIND));
    letters(&mut harness, &[g, f]);
    filtered(
        &harness,
        (tab, id),
        &[filter("kind", FilterOp::Eq, "ebook")],
    );
}

/// An edit typed after them in the same frame comes after the filter, as
/// it would in the next one: the filter is of the cell they were typed at,
/// and the edit finds no cell, since the page it was of is gone. With
/// other edits pending the question stands, and the edit changes nothing
/// under it.
#[test]
fn an_edit_after_the_filter_in_one_frame_changes_nothing() {
    let x = (Key::X, "x");
    for (f, op) in [((Key::F, "f"), FilterOp::Eq), ((Key::F, "F"), FilterOp::Ne)] {
        let (mut harness, tab, id) = covers_in(Look::omarchy());
        select(&mut harness, tab, id, (1, KIND));
        letters(&mut harness, &[(Key::G, "g"), f, x]);
        filtered(&harness, (tab, id), &[filter("kind", op, "ebook")]);
        assert!(!object(&harness, tab, id).edits.holds());
        assert!(harness.app.dialog.is_none());

        let (mut harness, tab, id) = covers_in(Look::omarchy());
        set(&mut harness, tab, id, (0, KIND), "audio");
        select(&mut harness, tab, id, (1, KIND));
        letters(&mut harness, &[(Key::G, "g"), f, x]);
        assert!(matches!(harness.app.dialog, Some(Dialog::Leave(_))));
        let pending: Vec<_> = object(&harness, tab, id).edits.cells.keys().collect();
        assert_eq!(pending, [&(0, KIND)]);
    }
}
