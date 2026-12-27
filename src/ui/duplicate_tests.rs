//! Duplicating a row, checked against its spec
//! (`docs/superpowers/specs/2026-10-10-row-duplication-design.md`: "spec
//! N" below is a section of its Behavior, "test N" an entry of its Tests).
//! Only behaviour, names and words, on the Bookshop's `book_covers`. What
//! a copy holds cell by cell is tested where it is decided, in `edit.rs`.

use egui::accesskit::{Role, TreeUpdate};
use egui::{Key, Modifiers};
use tabletist_db::{IndexInfo, NewValue, ObjectKind, ObjectRef, RowPage, Structure};

use super::insert_audit_tests::{
    add, covers_as, covers_in, edits, painted, select, selected, set, type_key,
};
use crate::edit::{Cleared, Order, new_row};
use crate::model::{Action, CellPos, ConnTabId, Pane, TabId};
use crate::testing::Harness;
use crate::theme::Look;

/// The Bookshop's covers, writable, the grid holding the keyboard, their
/// structure and their page changed by `vary` before they load.
fn covers(
    look: Look,
    vary: impl FnOnce(&mut Structure, &mut RowPage),
) -> (Harness, ConnTabId, TabId) {
    let mut harness = Harness::new();
    harness.set_look(look);
    let tab = harness.connect_fake_as(false);
    harness.app.apply(Action::OpenObject {
        tab,
        object: ObjectRef::new("main", "book_covers"),
        kind: ObjectKind::Table,
        pin: true,
    });
    let mut structure = crate::testing::book_covers_structure();
    let mut page = crate::testing::book_covers_page(3);
    vary(&mut structure, &mut page);
    harness.answer_structure(structure);
    harness.answer_rows(page);
    let id = harness.app.workspace(tab).unwrap().active_tab.unwrap();
    harness.app.workspace_mut(tab).unwrap().pane = Pane::Grid;
    harness.settle();
    (harness, tab, id)
}

/// A unique index on `publisher_id` alone, as the Bookshop has it.
fn unique_publisher(structure: &mut Structure, _: &mut RowPage) {
    structure.indexes.push(IndexInfo {
        name: "book_covers_publisher_id_key".into(),
        columns: vec!["publisher_id".into()],
        key_columns: Some(vec!["publisher_id".into()]),
        unique: true,
        ..IndexInfo::default()
    });
}

/// What is set in the cell at `at` (row, column), pending.
fn value(harness: &Harness, tab: ConnTabId, id: TabId, at: (usize, usize)) -> Option<NewValue> {
    let cells = &edits(harness, tab, id).cells;
    cells.get(&at).map(|cell| cell.new.clone())
}

fn text(value: &str) -> Option<NewValue> {
    Some(NewValue::Text(value.into()))
}

/// The rows the grid shows, in its order: the page's three and the new
/// ones among them.
fn shown(harness: &Harness, tab: ConnTabId, id: TabId) -> Vec<usize> {
    let order = Order::of(&edits(harness, tab, id).added, 3);
    (0..order.len())
        .filter_map(|place| order.row(place))
        .collect()
}

/// The row of the newest new row.
fn newest(harness: &Harness, tab: ConnTabId, id: TabId) -> usize {
    let added = edits(harness, tab, id).added.iter();
    new_row(added.map(|new| new.id).max().expect("a new row"))
}

fn duplicate(harness: &mut Harness, tab: ConnTabId, id: TabId) {
    harness.app.apply(Action::DuplicateRow { tab, id });
}

/// Whether the tab holds a yanked row.
fn yanked(harness: &Harness, tab: ConnTabId, id: TabId) -> bool {
    let workspace = harness.app.workspace(tab).unwrap();
    workspace.object_tab(id).unwrap().yanked.is_some()
}

/// Test 17: Review SQL shows the copy as one `INSERT`, naming the columns
/// it holds and no other.
#[test]
fn review_shows_the_copy_as_one_insert_of_what_it_holds() {
    use super::insert_audit_tests::reviewed;
    let (mut harness, tab, id) = covers_in(Look::macos());
    select(&mut harness, tab, id, (1, 2));
    duplicate(&mut harness, tab, id);
    harness.click("Review SQL");
    harness.settle();
    let (statements, comments) = reviewed(&harness, tab, id);
    assert_eq!((statements.len(), comments), (1, 1), "{statements:?}");
    let named =
        r#"INSERT INTO "main"."book_covers" ("publisher_id", "kind", "created_at") VALUES ("#;
    assert!(statements[0].starts_with(named), "{statements:?}");
}

// The desktop looks' key.

/// Test 1: a held Mod+D makes one copy. Its repeats are no presses.
#[test]
fn mod_d_makes_one_copy_however_long_it_is_held() {
    let (mut harness, tab, id) = covers_in(Look::macos());
    select(&mut harness, tab, id, (1, 2));
    let repeat = egui::Event::Key {
        key: Key::D,
        physical_key: None,
        pressed: true,
        repeat: true,
        modifiers: Modifiers::COMMAND,
    };
    harness.frame(vec![crate::testing::key(Key::D, Modifiers::COMMAND)]);
    for _ in 0..3 {
        harness.frame(vec![repeat.clone()]);
    }
    harness.frame(vec![crate::testing::release(Key::D, Modifiers::COMMAND)]);
    harness.settle();
    assert_eq!(edits(&harness, tab, id).added.len(), 1);
    // A second press is a second copy, of the copy the cursor is on.
    harness.press(Key::D, Modifiers::COMMAND);
    assert_eq!(edits(&harness, tab, id).added.len(), 2);
}

/// Test 19: Mod+Shift+D is Review SQL still, and makes no copy.
#[test]
fn mod_shift_d_is_review_sql_and_makes_no_copy() {
    let (mut harness, tab, id) = covers_in(Look::macos());
    set(&mut harness, tab, id, (1, 2), "audio");
    select(&mut harness, tab, id, (1, 2));
    harness.press(Key::D, Modifiers::COMMAND | Modifiers::SHIFT);
    assert!(edits(&harness, tab, id).reviewing);
    assert!(edits(&harness, tab, id).added.is_empty());
}

/// Spec 1: the key is the desktop looks', and copies the selected row:
/// with none selected it does nothing.
#[test]
fn mod_d_needs_a_row_and_is_not_the_terminals_key() {
    let (mut harness, tab, id) = covers_in(Look::omarchy());
    select(&mut harness, tab, id, (1, 2));
    harness.press(Key::D, Modifiers::COMMAND);
    assert!(edits(&harness, tab, id).added.is_empty(), "the terminal");
    let (mut harness, tab, id) = covers_in(Look::macos());
    assert_eq!(selected(&harness, tab, id), None);
    harness.press(Key::D, Modifiers::COMMAND);
    assert!(edits(&harness, tab, id).added.is_empty(), "no row");
    // Nor where no row is taken: a connection that opens read-only.
    let (mut harness, tab, id) = covers_as(Look::macos(), ObjectKind::Table, true);
    select(&mut harness, tab, id, (1, 2));
    harness.press(Key::D, Modifiers::COMMAND);
    assert!(edits(&harness, tab, id).added.is_empty(), "read-only");
}

/// Test 21: like Mod+N, the key does not ask what has the keyboard.
#[test]
fn mod_d_copies_with_the_keyboard_in_the_filters_field() {
    let (mut harness, tab, id) = covers_in(Look::macos());
    select(&mut harness, tab, id, (1, 2));
    harness.press(Key::F, Modifiers::COMMAND);
    assert!(harness.ctx.text_edit_focused(), "the filter's field");
    harness.press(Key::D, Modifiers::COMMAND);
    assert_eq!(edits(&harness, tab, id).added.len(), 1);
}

/// A click selects its cell when the grid is drawn, after the keys were
/// read: a Mod+D in the click's frame would copy the row the selection
/// leaves. It makes no copy, and the next press copies the clicked row.
#[test]
fn mod_d_in_the_frame_of_a_click_makes_no_copy() {
    let (mut harness, tab, id) = covers_in(Look::macos());
    select(&mut harness, tab, id, (0, 2));
    // The page's one `ebook`, in row 1.
    let at = harness.painted_rect("ebook").expect("its cell").center();
    let button = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    harness.frame(vec![egui::Event::PointerMoved(at)]);
    harness.frame(vec![
        button(true),
        button(false),
        crate::testing::key(Key::D, Modifiers::COMMAND),
    ]);
    harness.frame(vec![crate::testing::release(Key::D, Modifiers::COMMAND)]);
    harness.settle();
    assert!(edits(&harness, tab, id).added.is_empty());
    assert_eq!(selected(&harness, tab, id), Some((1, 2)), "the click");
    harness.press(Key::D, Modifiers::COMMAND);
    assert_eq!(edits(&harness, tab, id).added.len(), 1);
    let row = newest(&harness, tab, id);
    assert_eq!(value(&harness, tab, id, (row, 2)), text("ebook"));
}

// The terminal look's keys.

fn yy(harness: &mut Harness) {
    type_key(harness, Key::Y, "y");
    type_key(harness, Key::Y, "y");
}

/// Test 2: `yy` then `p` puts a copy below the cursor's row, `P` above.
#[test]
fn yy_then_p_puts_a_copy_below_and_capital_p_above() {
    let (mut harness, tab, id) = covers_in(Look::omarchy());
    select(&mut harness, tab, id, (1, 2));
    yy(&mut harness);
    assert!(yanked(&harness, tab, id));
    type_key(&mut harness, Key::P, "p");
    let below = newest(&harness, tab, id);
    assert_eq!(shown(&harness, tab, id), [0, 1, below, 2]);
    select(&mut harness, tab, id, (0, 2));
    type_key(&mut harness, Key::P, "P");
    let above = newest(&harness, tab, id);
    assert_eq!(shown(&harness, tab, id), [above, 0, 1, below, 2]);
    for row in [below, above] {
        assert_eq!(value(&harness, tab, id, (row, 2)), text("ebook"));
    }
}

/// Test 12: `yy` puts the row on the system clipboard as TSV, as
/// Mod+Shift+C does, and the status line says the row was yanked.
#[test]
fn yy_puts_the_row_on_the_clipboard_and_says_so() {
    let (mut harness, tab, id) = covers_in(Look::omarchy());
    select(&mut harness, tab, id, (1, 2));
    type_key(&mut harness, Key::Y, "y");
    // The first is no key of its own: a cell is copied with `v y`.
    assert_eq!(harness.copied, None);
    assert!(!yanked(&harness, tab, id));
    type_key(&mut harness, Key::Y, "y");
    let row = harness.app.copy_text(true).expect("the row");
    assert!(row.contains('\t'), "{row:?}");
    assert_eq!(harness.copied, Some(row));
    let said = crate::ui::toast::said(&harness.ctx);
    assert_eq!(said.as_deref(), Some("row yanked"));
}

/// `yy` with a range standing (a Shift-click's, which moves do not hold)
/// puts the cursor's row alone on the clipboard, the row it yanks, and
/// none from a new row under the cursor.
#[test]
fn yy_with_a_range_standing_copies_the_cursors_row_alone() {
    let (mut harness, tab, id) = covers_in(Look::omarchy());
    select(&mut harness, tab, id, (0, 2));
    let alone = harness.app.copy_text(true).expect("the row");
    select(&mut harness, tab, id, (1, 2));
    let below = harness.app.copy_text(true).expect("the row below");
    // From the row below up to the first: the cursor's row is the first.
    harness.app.apply(Action::ExtendTo {
        tab,
        id,
        cell: CellPos { row: 0, col: 2 },
    });
    assert!(
        harness
            .app
            .copy_text(true)
            .is_some_and(|both| both.lines().count() == 2)
    );
    yy(&mut harness);
    assert!(yanked(&harness, tab, id));
    assert_eq!(harness.copied, Some(alone));
    assert_ne!(harness.copied, Some(below));
    // A new row under the cursor is no row of the page.
    harness.copied = None;
    let new = new_row(add(&mut harness, tab, id));
    set(&mut harness, tab, id, (new, 2), "audio");
    select(&mut harness, tab, id, (0, 2));
    harness.app.apply(Action::ExtendTo {
        tab,
        id,
        cell: CellPos { row: new, col: 2 },
    });
    assert!(harness.app.copy_text(true).is_some());
    yy(&mut harness);
    assert_eq!(harness.copied, None);
    // The new row is what was yanked, not the first row of before.
    type_key(&mut harness, Key::P, "p");
    let copy = newest(&harness, tab, id);
    assert_ne!(copy, new);
    assert_eq!(value(&harness, tab, id, (copy, 2)), text("audio"));
}

/// Spec 2: a new row is yanked like any other, and the clipboard is left
/// alone: it is no row of the page, and Mod+Shift+C copies none either.
#[test]
fn yy_on_a_new_row_yanks_it_and_leaves_the_clipboard_alone() {
    let (mut harness, tab, id) = covers_in(Look::omarchy());
    let new = new_row(add(&mut harness, tab, id));
    set(&mut harness, tab, id, (new, 2), "audio");
    select(&mut harness, tab, id, (new, 2));
    yy(&mut harness);
    assert!(yanked(&harness, tab, id));
    assert_eq!(harness.copied, None);
    let said = crate::ui::toast::said(&harness.ctx);
    assert_eq!(said.as_deref(), Some("row yanked"));
    // And it is put as it was yanked.
    type_key(&mut harness, Key::P, "p");
    let copy = newest(&harness, tab, id);
    assert_ne!(copy, new);
    assert_eq!(value(&harness, tab, id, (copy, 2)), text("audio"));
}

/// Spec 2: a `y` that is not followed by another yanks nothing, and `p`
/// with nothing yanked adds no row.
#[test]
fn one_y_yanks_nothing_and_p_puts_nothing_then() {
    let (mut harness, tab, id) = covers_in(Look::omarchy());
    select(&mut harness, tab, id, (1, 2));
    type_key(&mut harness, Key::Y, "y");
    type_key(&mut harness, Key::J, "j");
    type_key(&mut harness, Key::Y, "y");
    assert!(!yanked(&harness, tab, id));
    type_key(&mut harness, Key::P, "p");
    assert!(edits(&harness, tab, id).added.is_empty());
    // With no row selected there is nothing to yank, and nothing is said.
    let (mut harness, tab, id) = covers_in(Look::omarchy());
    yy(&mut harness);
    assert!(!yanked(&harness, tab, id));
    assert_eq!(crate::ui::toast::said(&harness.ctx), None);
}

/// Test 21: `yy` yanks with the keys on a field of a loaded row's panel,
/// whose footer names the key.
#[test]
fn yy_yanks_from_a_field_of_the_row_panel() {
    let (mut harness, tab, id) = covers_in(Look::omarchy());
    select(&mut harness, tab, id, (1, 2));
    harness.press(Key::L, Modifiers::CTRL);
    harness.settle();
    let field = crate::ui::row_panel::focused_field(&harness.ctx, tab, id, 5);
    assert!(field.is_some(), "a field of the panel has the keyboard");
    yy(&mut harness);
    assert!(yanked(&harness, tab, id));
}

/// Test 13: on a connection that opens read-only a row is yanked, for the
/// clipboard, and `p` puts nothing.
#[test]
fn p_puts_nothing_where_no_row_is_taken() {
    let (mut harness, tab, id) = covers_as(Look::omarchy(), ObjectKind::Table, true);
    select(&mut harness, tab, id, (1, 2));
    yy(&mut harness);
    assert!(yanked(&harness, tab, id));
    type_key(&mut harness, Key::P, "p");
    assert!(edits(&harness, tab, id).added.is_empty());
}

/// With the review open a `Y` after a `y` is no second `y` that yanks the
/// row. Pressed again it is the SQL's: it copies the statements and says so.
#[test]
fn y_then_capital_y_with_the_review_open_yanks_nothing_and_the_capital_copies_the_sql() {
    let (mut harness, tab, id) = covers_in(Look::omarchy());
    set(&mut harness, tab, id, (1, 2), "audio");
    select(&mut harness, tab, id, (1, 2));
    let show = true;
    harness.app.apply(Action::ReviewEdits { tab, id, show });
    harness.settle();
    assert!(edits(&harness, tab, id).reviewing);
    // The first waits and copies nothing, with the panel open too. The
    // capital is no second `y`: it ends the wait, as any letter that is no
    // part of a key does, and is the panel's own when it is pressed again.
    type_key(&mut harness, Key::Y, "y");
    type_key(&mut harness, Key::Y, "Y");
    assert_eq!(harness.copied, None);
    assert!(!yanked(&harness, tab, id));
    type_key(&mut harness, Key::Y, "Y");
    let review = harness.app.review_whole(tab, id).expect("the SQL");
    let sql = crate::ui::review::text(&review, harness.app.locale);
    assert!(sql.contains("UPDATE"), "{sql:?}");
    assert_eq!(harness.copied, Some(sql));
    let said = crate::ui::toast::said(&harness.ctx);
    assert_eq!(said.as_deref(), Some("Copied SQL"));
    assert!(!yanked(&harness, tab, id));
}

// A first key that waits, in the terminal look. A key another reader takes
// before the letters are read (an arrow) ends its wait as a letter does.

/// `y`, Down, `y` yanks nothing: the second `y` is a first again, and no
/// row is put on the clipboard.
#[test]
fn an_arrow_between_two_ys_ends_the_wait_of_the_first() {
    let (mut harness, tab, id) = covers_in(Look::omarchy());
    // `kind` of the first cover is `print`, of the second `ebook`.
    select(&mut harness, tab, id, (0, 2));
    type_key(&mut harness, Key::Y, "y");
    harness.press(Key::ArrowDown, Modifiers::NONE);
    assert_eq!(selected(&harness, tab, id), Some((1, 2)));
    type_key(&mut harness, Key::Y, "y");
    assert_eq!(harness.copied, None);
    assert!(!yanked(&harness, tab, id));
    assert_eq!(crate::ui::toast::said(&harness.ctx), None);
}

/// `d`, Down, `d` on two new rows drops neither: the `d` on the second is
/// no second `d` of `dd`.
#[test]
fn an_arrow_between_two_ds_ends_the_wait_of_the_first() {
    let (mut harness, tab, id) = covers_in(Look::omarchy());
    let first = new_row(add(&mut harness, tab, id));
    let second = new_row(add(&mut harness, tab, id));
    // The second went under the first, at the top.
    assert_eq!(shown(&harness, tab, id), [first, second, 0, 1, 2]);
    select(&mut harness, tab, id, (first, 2));
    type_key(&mut harness, Key::D, "d");
    harness.press(Key::ArrowDown, Modifiers::NONE);
    assert_eq!(selected(&harness, tab, id), Some((second, 2)));
    type_key(&mut harness, Key::D, "d");
    assert_eq!(edits(&harness, tab, id).added.len(), 2);
    // The next is its second, and drops the row the cursor is on.
    type_key(&mut harness, Key::D, "d");
    assert_eq!(shown(&harness, tab, id), [first, 0, 1, 2]);
}

// The row panel's footer.

/// Whether the control named `name`, of the kind `role`, can be used, and
/// what it says of itself where it cannot.
pub(super) fn control(harness: &mut Harness, name: &str, role: Role) -> (bool, Option<String>) {
    let tree = harness.settle();
    let found = crate::testing::node(&tree, name, role);
    let found = found.unwrap_or_else(|| panic!("no {name}"));
    let (_, node) = tree.nodes.iter().find(|(node, _)| *node == found).unwrap();
    (!node.is_disabled(), node.description().map(str::to_owned))
}

/// Whether the button `name` can be pressed, and what it says of itself
/// where it cannot.
pub(super) fn button(harness: &mut Harness, name: &str) -> (bool, Option<String>) {
    control(harness, name, Role::Button)
}

/// Test 14: Duplicate makes a copy of the panel's row. Delete can be
/// pressed beside it (`delete_tests.rs` holds what it does).
#[test]
fn the_panels_duplicate_makes_a_copy() {
    for look in [Look::standard(), Look::macos()] {
        let (mut harness, tab, id) = covers_in(look);
        select(&mut harness, tab, id, (1, 2));
        assert!(button(&mut harness, "Duplicate").0, "{}", look.name);
        assert_eq!(
            button(&mut harness, "Delete"),
            (true, None),
            "{}",
            look.name
        );
        harness.click("Duplicate");
        assert_eq!(edits(&harness, tab, id).added.len(), 1, "{}", look.name);
        let row = newest(&harness, tab, id);
        assert_eq!(value(&harness, tab, id, (row, 2)), text("ebook"));
    }
}

/// Test 13: where no row is taken Duplicate cannot be pressed and says
/// why, in Add row's words.
#[test]
fn the_panels_duplicate_says_why_no_copy_can_be_made() {
    for (kind, read_only, why) in [
        (ObjectKind::Table, true, "This connection opens read-only"),
        (ObjectKind::View, false, "Views cannot be edited"),
    ] {
        let (mut harness, tab, id) = covers_as(Look::macos(), kind, read_only);
        select(&mut harness, tab, id, (1, 2));
        let duplicate = button(&mut harness, "Duplicate");
        assert_eq!(duplicate, (false, Some(why.to_owned())));
        harness.click("Duplicate");
        assert!(edits(&harness, tab, id).added.is_empty(), "{why}");
    }
}

/// Spec 1: what keeps a row's fields from being edited does not keep it
/// from being copied. A table without a key takes a copy.
#[test]
fn a_row_that_cannot_be_edited_can_still_be_copied() {
    let keyless = |structure: &mut Structure, _: &mut RowPage| structure.primary_key.clear();
    let (mut harness, tab, id) = covers(Look::macos(), keyless);
    select(&mut harness, tab, id, (1, 2));
    assert!(button(&mut harness, "Duplicate").0);
    // Delete has its own words for the row's reason.
    let (pressable, why) = button(&mut harness, "Delete");
    assert!(!pressable);
    let no_key = "book_covers has no primary key, so rows can't be deleted here";
    assert_eq!(why.as_deref(), Some(no_key));
    harness.click("Duplicate");
    assert_eq!(edits(&harness, tab, id).added.len(), 1);
}

/// Spec 2: the terminal look's footer names `yy p` as a key that works
/// where a copy can be made, and `dd` beside it where the row can be
/// deleted. A key that works is text, not a button: the cell is nothing
/// to press. One that waits says why, in the terminal's lower case.
#[test]
fn the_terminals_footer_names_yy_p_as_a_key_that_works() {
    let (mut harness, tab, id) = covers_in(Look::omarchy());
    select(&mut harness, tab, id, (1, 2));
    let works = control(&mut harness, "yy p duplicate", Role::Label);
    assert_eq!(works, (true, None));
    let tree = harness.settle();
    let pressed = crate::testing::node(&tree, "yy p duplicate", Role::Button);
    assert_eq!(pressed, None, "no button to press");
    let said = |why: &str| (false, Some(why.to_owned()));
    let delete = control(&mut harness, "dd delete", Role::Label);
    assert_eq!(delete, (true, None));
    let (mut harness, tab, id) = covers_as(Look::omarchy(), ObjectKind::Table, true);
    select(&mut harness, tab, id, (1, 2));
    let duplicate = button(&mut harness, "yy p duplicate");
    assert_eq!(duplicate, said("this connection opens read-only"));
    // The row's own reason, as the panel's first line says it.
    let delete = button(&mut harness, "dd delete");
    assert_eq!(delete, said("read-only connection"));
}

// The copy's form.

/// Where the label that starts with `start` is.
fn label_place(tree: &TreeUpdate, start: &str) -> Option<egui::Rect> {
    let labels = crate::testing::labels(tree);
    let name = labels.iter().find(|label| label.starts_with(start))?;
    crate::testing::bounds(tree, name, Role::Label)
}

/// Test 15: the form of a copy says what it was made as, in both looks,
/// above its fields, and goes on saying it as the row is filled in.
#[test]
fn the_copys_form_says_what_it_was_made_as() {
    let line = "Copied: kind, image_data, created_at. \
                Cleared: id (identity), publisher_id (unique).";
    for look in Look::ALL {
        let (mut harness, tab, id) = covers(look, unique_publisher);
        select(&mut harness, tab, id, (1, 2));
        duplicate(&mut harness, tab, id);
        harness.app.apply(Action::CancelEdit { tab, id });
        let tree = harness.settle();
        let said = crate::testing::bounds(&tree, &look.label(line), Role::Label);
        let said = said.unwrap_or_else(|| panic!("{}: no line", look.name));
        // Above every field: a field's label starts with its column's
        // name, whatever the look says after it.
        for column in ["id", "publisher_id", "kind", "image_data", "created_at"] {
            let field = label_place(&tree, &format!("{column} · "));
            let field = field.unwrap_or_else(|| panic!("{}: no {column}", look.name));
            assert!(said.bottom() <= field.top(), "{}: {column}", look.name);
        }
        let row = newest(&harness, tab, id);
        set(&mut harness, tab, id, (row, 1), "9100000000000000007");
        assert!(harness.has(&look.label(line)), "{}: filled in", look.name);
        // An added row's form says nothing of the kind.
        let (mut harness, tab, id) = covers(look, unique_publisher);
        add(&mut harness, tab, id);
        let tree = harness.settle();
        let labels = crate::testing::labels(&tree);
        let form = "book_covers · not saved";
        assert!(labels.iter().any(|label| label == form), "{}", look.name);
        let copied = look.label("Copied:");
        assert!(
            !labels.iter().any(|label| label.starts_with(&copied)),
            "{}",
            look.name
        );
    }
}

// What a copy's cleared cell says.

/// Test 16: a cell of a copy that a save needs a value in, and that was
/// cleared for holding what no other row may, says so: in the grid's cell
/// and in the form's field, to the eye and to a screen reader. An added
/// row's cell of the same column says only that it is required.
#[test]
fn a_copys_cleared_cell_says_it_is_required_and_unique() {
    let both = "required · unique";
    let field = "publisher_id, INTEGER, required · unique";
    let said = |harness: &mut Harness, label: &str| {
        let tree = harness.settle();
        let labels = crate::testing::labels(&tree);
        labels.iter().any(|found| found.starts_with(label))
    };
    // How many pieces of the last frame are `text`.
    let times = |harness: &Harness, text: &str| {
        let pieces = harness.painted.iter();
        pieces.filter(|(piece, _)| piece == text).count()
    };
    for look in Look::ALL {
        let (mut harness, tab, id) = covers(look, unique_publisher);
        select(&mut harness, tab, id, (1, 2));
        duplicate(&mut harness, tab, id);
        harness.app.apply(Action::CancelEdit { tab, id });
        harness.settle();
        // The grid's cell in the desktop looks, the form's field in all.
        assert!(painted(&harness, both), "{}", look.name);
        // Each says it once: the terminal's cell asks in its header.
        let places = if look.terminal { 1 } else { 2 };
        assert_eq!(times(&harness, both), places, "{}", look.name);
        assert!(said(&mut harness, field), "{}", look.name);
        // The terminal's status line names what the rows lack together,
        // as it did.
        if look.terminal {
            assert!(painted(&harness, "publisher_id required"));
            assert!(!painted(&harness, "publisher_id required · unique"));
        }
        // An added row beside the copy: the form is the added row's now,
        // and each row's cell says what is asked of its own row.
        let added = new_row(add(&mut harness, tab, id));
        let on = selected(&harness, tab, id).map(|at| at.0);
        assert_eq!(on, Some(added), "{}", look.name);
        // `required · unique`: the copy's cell, in the looks whose grid
        // says it. `required`: the added row's field, and its cell there.
        let (of_copy, of_added) = if look.terminal { (0, 1) } else { (1, 2) };
        assert_eq!(times(&harness, both), of_copy, "{}", look.name);
        assert_eq!(times(&harness, "required"), of_added, "{}", look.name);
        // An added row: required, and no more.
        let (mut harness, tab, id) = covers(look, unique_publisher);
        add(&mut harness, tab, id);
        harness.settle();
        assert!(!painted(&harness, both), "{}", look.name);
        assert!(painted(&harness, "required"), "{}", look.name);
        assert!(!said(&mut harness, field), "{}", look.name);
        let plain = "publisher_id, INTEGER, required";
        assert!(said(&mut harness, plain), "{}", look.name);
        // A copy of a new row no publisher is set in: the copy needs one,
        // and cleared none. A column that was not cleared is required as
        // ever, and one cleared as the database's own asks nothing.
        let (mut harness, tab, id) = covers_in(look);
        let first = new_row(add(&mut harness, tab, id));
        select(&mut harness, tab, id, (first, 2));
        duplicate(&mut harness, tab, id);
        harness.app.apply(Action::CancelEdit { tab, id });
        harness.settle();
        let copy = newest(&harness, tab, id);
        assert_ne!(copy, first, "{}", look.name);
        let now = edits(&harness, tab, id);
        let made = now.added.iter().find_map(|new| new.made.as_ref());
        let cleared = &made.expect("made as a copy").cleared;
        assert_eq!(*cleared, [("id".to_owned(), Cleared::Identity)]);
        assert_eq!(value(&harness, tab, id, (copy, 1)), None);
        // The form is the copy's.
        let on = selected(&harness, tab, id).map(|at| at.0);
        assert_eq!(on, Some(copy), "{}", look.name);
        assert!(painted(&harness, "required"), "{}", look.name);
        assert!(!painted(&harness, both), "{}", look.name);
        assert!(said(&mut harness, plain), "{}", look.name);
        assert!(!said(&mut harness, field), "{}", look.name);
    }
}
