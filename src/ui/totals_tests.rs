//! The totals of the selected numbers in the footers, checked against
//! `docs/superpowers/specs/2026-12-14-selection-totals-design.md`: a
//! table's grid and a SQL result's, in the desktop looks and in Omarchy's.
//! What the numbers come to is the core's to test.

use egui::accesskit::Role;
use egui::{Event, Key, Modifiers, PointerButton};
use tabletist_db::{
    ColumnMeta, ForeignKeyInfo, RowPage, StatementOutcome, Structure, Value, ValueKind,
};

use super::insert_audit_tests::{painted, select, set, type_key};
use crate::model::{Action, CellPos, ConnTabId, Pane, TabId};
use crate::testing::{Harness, bounds};
use crate::theme::Look;

const PRICE: usize = 3;
const STOCK: usize = 4;

fn desktop() -> [Look; 2] {
    [Look::standard(), Look::macos()]
}

/// Four books: a key, a foreign key, a title, a price (one has none) and a
/// stock.
fn books() -> RowPage {
    let meta = |name: &str, type_name: &str, kind| ColumnMeta {
        name: name.into(),
        type_name: type_name.into(),
        kind,
    };
    let row = |id: i64, price: Option<&str>, stock: i64| {
        vec![
            Value::Int(id),
            Value::Int(9_100_000_000_000_000_001),
            Value::Text(format!("Book {id}").into()),
            price.map_or(Value::Null, |price| Value::Text(price.into())),
            Value::Int(stock),
        ]
    };
    RowPage {
        positions: None,
        columns: vec![
            meta("id", "INTEGER", ValueKind::Numeric),
            meta("publisher_id", "INTEGER", ValueKind::Numeric),
            meta("title", "TEXT", ValueKind::Text),
            meta("price", "NUMERIC", ValueKind::Numeric),
            meta("stock", "INTEGER", ValueKind::Numeric),
        ],
        rows: vec![
            row(1, Some("1200.50"), 3),
            row(2, Some("12.25"), 5),
            row(3, None, 7),
            row(4, Some("27.25"), 9),
        ],
        has_more: false,
        ordered_by_key: true,
        elapsed: std::time::Duration::from_millis(2),
    }
}

fn structure() -> Structure {
    let columns = books().columns;
    Structure {
        columns: columns
            .into_iter()
            .map(|column| tabletist_db::ColumnInfo {
                nullable: column.name != "id",
                name: column.name,
                type_name: column.type_name,
                default: None,
                comment: None,
                allowed_values: None,
                generated: false,
                identity: false,
            })
            .collect(),
        primary_key: vec!["id".into()],
        foreign_keys: vec![ForeignKeyInfo {
            columns: vec!["publisher_id".into()],
            ref_schema: "main".into(),
            ref_table: "publishers".into(),
            ref_columns: vec!["id".into()],
            ..ForeignKeyInfo::default()
        }],
        ..Structure::default()
    }
}

/// The books' table, open in a window `width` wide, its structure there
/// where `described`.
fn table_in(look: Look, width: f32, described: bool) -> (Harness, ConnTabId, TabId) {
    let mut harness = Harness::with_size(egui::vec2(width, 800.0));
    harness.set_look(look);
    let tab = harness.connect_fake_as(false);
    harness.app.apply(Action::OpenObject {
        tab,
        object: tabletist_db::ObjectRef::new("main", "books"),
        kind: tabletist_db::ObjectKind::Table,
        pin: true,
    });
    if described {
        harness.answer_structure(structure());
    }
    harness.answer_rows(books());
    let workspace = harness.app.workspace_mut(tab).unwrap();
    workspace.pane = Pane::Grid;
    workspace.row_panel = false;
    let id = workspace.active_tab.unwrap();
    harness.settle();
    (harness, tab, id)
}

fn table(look: Look) -> (Harness, ConnTabId, TabId) {
    table_in(look, 1600.0, true)
}

/// The books as a SQL result.
fn result(look: Look) -> (Harness, ConnTabId, TabId) {
    result_in(look, 1600.0)
}

fn result_in(look: Look, width: f32) -> (Harness, ConnTabId, TabId) {
    let mut harness = Harness::with_size(egui::vec2(width, 800.0));
    harness.set_look(look);
    let tab = harness.connect_fake();
    let page = books();
    let outcome = StatementOutcome::Rows {
        columns: page.columns,
        rows: page.rows,
        truncated: false,
        origins: Vec::new(),
    };
    let id = super::tests::with_sql_outcome(&mut harness, tab, outcome);
    harness.app.workspace_mut(tab).unwrap().row_panel = false;
    harness.settle();
    (harness, tab, id)
}

/// Selects the cells from `from` to `to`, as a drag does.
fn drag(
    harness: &mut Harness,
    tab: ConnTabId,
    id: TabId,
    from: (usize, usize),
    to: (usize, usize),
) {
    select(harness, tab, id, from);
    let cell = CellPos {
        row: to.0,
        col: to.1,
    };
    harness.app.apply(Action::ExtendTo { tab, id, cell });
    harness.settle();
}

/// Whether the footer says nothing of any totals.
fn silent(harness: &Harness) -> bool {
    let totals = ["Sum ", "Avg ", "Min ", "Max ", "sum ", "avg "];
    !harness
        .painted
        .iter()
        .any(|(text, _)| totals.iter().any(|total| text.starts_with(total)))
}

#[track_caller]
fn says(harness: &Harness, pieces: &[&str]) {
    for piece in pieces {
        assert!(painted(harness, piece), "{piece}: {:?}", harness.painted);
    }
}

#[test]
fn a_tables_footer_says_what_the_selected_numbers_come_to() {
    for look in desktop() {
        let (mut harness, tab, id) = table(look);
        // One cell is its own sum.
        select(&mut harness, tab, id, (0, STOCK));
        assert!(silent(&harness), "{:?}", harness.painted);
        drag(&mut harness, tab, id, (0, STOCK), (3, STOCK));
        says(
            &harness,
            &[
                "4 rows × 1 column selected",
                "Sum 24",
                "Avg 6",
                "Min 3",
                "Max 9",
            ],
        );
        assert!(!painted(&harness, "4 of 4 cells"));
        // A NULL is skipped, and said.
        drag(&mut harness, tab, id, (0, PRICE), (3, PRICE));
        says(
            &harness,
            &[
                "Sum 1,240.00",
                "3 of 4 cells",
                "Avg 413.3333",
                "Min 12.25",
                "Max 1,200.50",
            ],
        );
        // The keys of whole rows do not count, nor does a key alone.
        harness.press(Key::Space, Modifiers::SHIFT);
        says(
            &harness,
            &["4 rows selected", "Sum 1,264.00", "7 of 20 cells"],
        );
        drag(&mut harness, tab, id, (0, 0), (3, 1));
        assert!(silent(&harness), "{:?}", harness.painted);
        drag(&mut harness, tab, id, (0, 2), (3, 2));
        assert!(silent(&harness), "{:?}", harness.painted);
    }
}

#[test]
fn a_change_not_yet_saved_counts_as_it_reads() {
    let (mut harness, tab, id) = table(Look::macos());
    set(&mut harness, tab, id, (2, STOCK), "10");
    drag(&mut harness, tab, id, (0, STOCK), (3, STOCK));
    says(&harness, &["Sum 27", "Max 10"]);
}

#[test]
fn no_sum_of_ids_shows_before_the_keys_are_known() {
    let (mut harness, tab, id) = table_in(Look::macos(), 1600.0, false);
    drag(&mut harness, tab, id, (0, 0), (3, STOCK));
    assert!(silent(&harness), "{:?}", harness.painted);
    harness.answer_structure(structure());
    harness.settle();
    says(&harness, &["Sum 1,264.00"]);
}

#[test]
fn the_structure_view_says_no_totals() {
    let (mut harness, tab, id) = table(Look::macos());
    drag(&mut harness, tab, id, (0, STOCK), (3, STOCK));
    let workspace = harness.app.workspace_mut(tab).unwrap();
    workspace.object_tab_mut(id).unwrap().view = crate::model::ObjectView::Structure;
    harness.settle();
    assert!(silent(&harness), "{:?}", harness.painted);
}

/// Clicks the footer's button that reads `name`.
fn click(harness: &mut Harness, name: &str) {
    let tree = harness.settle();
    let pos = bounds(&tree, name, Role::Button)
        .unwrap_or_else(|| panic!("no button {name}"))
        .center();
    let button = |pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    harness.frame(vec![Event::PointerMoved(pos)]);
    harness.frame(vec![button(true)]);
    harness.frame(vec![button(false)]);
}

#[test]
fn a_click_on_a_number_copies_it_ungrouped() {
    let (mut harness, tab, id) = table(Look::macos());
    drag(&mut harness, tab, id, (0, PRICE), (3, PRICE));
    click(&mut harness, "Sum 1,240.00");
    assert_eq!(harness.copied.as_deref(), Some("1240.00"));
    let said = crate::ui::toast::said(&harness.ctx);
    assert_eq!(said.as_deref(), Some("Copied 1240.00"));
    // The selection stands.
    harness.settle();
    says(&harness, &["4 rows × 1 column selected"]);

    let (mut harness, tab, id) = result(Look::standard());
    drag(&mut harness, tab, id, (0, PRICE), (3, PRICE));
    click(&mut harness, "Max 1,200.50");
    assert_eq!(harness.copied.as_deref(), Some("1200.50"));
}

#[test]
fn the_sql_editors_footer_says_the_size_and_the_totals() {
    for look in desktop() {
        let (mut harness, tab, id) = result(look);
        select(&mut harness, tab, id, (0, STOCK));
        assert!(silent(&harness), "{:?}", harness.painted);
        drag(&mut harness, tab, id, (0, PRICE), (3, PRICE));
        says(
            &harness,
            &[
                "4 rows × 1 column selected",
                "Sum 1,240.00",
                "3 of 4 cells",
                "Avg 413.3333",
            ],
        );
        // What the footer said before is still there.
        says(&harness, &["4 rows · 14 ms", "Read-only · rolled back"]);
        // A result does not say that a column is a key.
        drag(&mut harness, tab, id, (0, 0), (3, 0));
        says(&harness, &["Sum 10"]);
        // Under the Messages no row shows.
        harness.app.apply(Action::SetResultPane {
            tab,
            sql_tab: id,
            pane: crate::model::ResultPane::Messages,
        });
        harness.settle();
        assert!(silent(&harness), "{:?}", harness.painted);
        assert!(!painted(&harness, "4 rows × 1 column selected"));
    }
}

/// A window 1280 wide with the sidebar and the row panel open: the sum is
/// there, and what else the footer says makes the room.
#[test]
fn the_sum_shows_beside_an_open_row_panel() {
    for look in desktop() {
        let (mut harness, tab, id) = table_in(look, 1280.0, true);
        harness.app.workspace_mut(tab).unwrap().row_panel = true;
        drag(&mut harness, tab, id, (0, PRICE), (3, PRICE));
        says(&harness, &["4 rows × 1 column selected", "Sum 1,240.00"]);
        assert!(!painted(&harness, "Query 2 ms"));
        // Text has no totals: the time is back.
        drag(&mut harness, tab, id, (0, 2), (3, 2));
        says(&harness, &["4 rows × 1 column selected", "Query 2 ms"]);

        let (mut harness, tab, id) = result_in(look, 1280.0);
        harness.app.workspace_mut(tab).unwrap().row_panel = true;
        drag(&mut harness, tab, id, (0, PRICE), (3, PRICE));
        says(&harness, &["4 rows · 14 ms", "Sum 1,240.00"]);
        assert!(!painted(&harness, "Read-only · rolled back"));
        drag(&mut harness, tab, id, (0, 2), (3, 2));
        says(&harness, &["4 rows · 14 ms", "Read-only · rolled back"]);
    }
}

#[test]
fn omarchys_status_line_says_them_of_a_visual_selection() {
    let (mut harness, tab, id) = table(Look::omarchy());
    select(&mut harness, tab, id, (0, PRICE));
    type_key(&mut harness, Key::V, "v");
    assert!(silent(&harness), "{:?}", harness.painted);
    for _ in 0..3 {
        type_key(&mut harness, Key::J, "j");
    }
    // Numbers are plain in this look, and its words lower case.
    let said = "sum 1240.00 · 3 of 4 cells · avg 413.3333 · min 12.25 · max 1200.50";
    says(&harness, &["-- VISUAL --", "4 rows × 1 column", said]);
    // The keys are still there where they fit.
    says(&harness, &["y copy tsv · gy copy as · esc normal"]);
    harness.press(Key::Escape, Modifiers::NONE);
    assert!(silent(&harness), "{:?}", harness.painted);

    let (mut harness, tab, id) = result(Look::omarchy());
    harness.app.workspace_mut(tab).unwrap().pane = Pane::Grid;
    harness.leave_editor();
    select(&mut harness, tab, id, (0, STOCK));
    type_key(&mut harness, Key::V, "v");
    type_key(&mut harness, Key::J, "j");
    says(&harness, &["sum 8 · avg 4 · min 3 · max 5"]);
}

/// Where the room runs out the totals go from the end, and the sum last;
/// nothing is drawn over anything else.
#[test]
fn a_narrow_footer_drops_the_totals_from_the_end() {
    for look in [Look::standard(), Look::macos(), Look::omarchy()] {
        narrowed(look, |look, width| table_in(look, width, true));
    }
    for look in desktop() {
        narrowed(look, result_in);
    }
}

fn narrowed(look: Look, open: impl Fn(Look, f32) -> (Harness, ConnTabId, TabId)) {
    let mut seen = std::collections::BTreeSet::new();
    // Omarchy's line has room for them until it is narrower: its keys go
    // first.
    let narrowest = if look.terminal { 400 } else { 560 };
    for width in (narrowest..=1600).rev().step_by(40) {
        let (mut harness, tab, id) = open(look, width as f32);
        select(&mut harness, tab, id, (0, STOCK));
        if look.terminal {
            type_key(&mut harness, Key::V, "v");
        }
        drag_on(&mut harness, tab, id, (3, STOCK));
        let shown = ["Sum 24", "Avg 6", "Min 3", "Max 9"].map(|total| {
            let total = look.label(total);
            let mut texts = harness.painted.iter();
            texts.any(|(text, _)| text.split(" · ").any(|piece| piece == total))
        });
        let count = shown.iter().filter(|shown| **shown).count();
        let at = format!("{} at {width}", look.name);
        assert!(shown[..count].iter().all(|shown| *shown), "{at}: {shown:?}");
        seen.insert(count);
        apart(&harness, 800.0 - 24.0, &at);
    }
    let name = look.name;
    assert!(seen.contains(&4) && seen.len() > 1, "{name}: {seen:?}");
}

/// Extends the selection to `to`.
fn drag_on(harness: &mut Harness, tab: ConnTabId, id: TabId, to: (usize, usize)) {
    let cell = CellPos {
        row: to.0,
        col: to.1,
    };
    harness.app.apply(Action::ExtendTo { tab, id, cell });
    harness.settle();
}

/// No two texts painted under `top` stand on one another.
#[track_caller]
fn apart(harness: &Harness, top: f32, at: &str) {
    let mut texts: Vec<&(String, egui::Rect)> = harness
        .text_rects
        .iter()
        .filter(|(text, rect)| rect.top() > top && !text.trim().is_empty())
        .collect();
    texts.sort_by(|a, b| a.1.left().total_cmp(&b.1.left()));
    for pair in texts.windows(2) {
        assert!(
            pair[0].1.right() <= pair[1].1.left() + 1.0,
            "{at}: {pair:?}"
        );
    }
}

/// Ids whose foreign key nobody declared make a long sum: it takes neither
/// the size's place nor, beyond the sum itself, that of Omarchy's keys.
#[test]
fn a_long_sum_takes_no_place_from_the_size() {
    let long = |look| {
        let (mut harness, tab, id) = result_in(look, 1280.0);
        let workspace = harness.app.workspace_mut(tab).unwrap();
        workspace.pane = Pane::Grid;
        workspace.row_panel = !look.terminal;
        harness.leave_editor();
        select(&mut harness, tab, id, (0, 1));
        if look.terminal {
            type_key(&mut harness, Key::V, "v");
        }
        drag_on(&mut harness, tab, id, (3, 2));
        harness
    };
    for look in desktop() {
        says(&long(look), &["4 rows × 2 columns selected"]);
    }
    let harness = long(Look::omarchy());
    says(
        &harness,
        &[
            "4 rows × 2 columns",
            "sum 36400000000000000004 · 4 of 8 cells",
        ],
    );
}

#[test]
fn a_sum_of_some_cells_never_stands_without_saying_so() {
    use crate::ui::totals::{fit, pieces};
    let totals = crate::totals::Totals {
        sum: "10".into(),
        average: "5".into(),
        smallest: "4".into(),
        largest: "6".into(),
        numbers: 2,
        cells: 3,
    };
    let harness = Harness::new();
    let paint = crate::ui::Paint::of(&harness.app);
    let kept = |room: f32| {
        let mut made = pieces(&totals, paint, &harness.app.settings);
        fit(&mut made, room, 1.0, |text| text.chars().count() as f32);
        made.into_iter().map(|piece| piece.text).collect::<Vec<_>>()
    };
    // "Sum 10" is 6 wide, "2 of 3 cells" 12, "Avg 5" 5, with 1 after each.
    assert!(kept(6.0).is_empty() && kept(19.0).is_empty());
    assert_eq!(kept(20.0), ["Sum 10", "2 of 3 cells"]);
    assert_eq!(kept(26.0), ["Sum 10", "2 of 3 cells", "Avg 5"]);
    assert_eq!(kept(99.0).len(), 5);
}
