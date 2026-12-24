//! The macOS and Windows looks' status bars name the pane that has the
//! keyboard, in a pill at their left end: the same after a click, F6 or a
//! shortcut, and none while a dialog has the keyboard (#378).

use egui::accesskit::Role;
use egui::{Key, Modifiers, Rect};
use tabletist_db::{Driver, ObjectKind, ObjectRef};

use super::ddl_tests::{book_covers as covers_ddl, covers, ddl_view, set_view};
use super::insert_audit_tests::{covers_in, select};
use super::pane_keys_tests::ran;
use crate::model::{Action, ConnTabId, ObjectView, Pane};
use crate::testing::{Harness, bookshop_objects, fixture_connection};
use crate::theme::Look;

/// The desktop looks: macOS and Windows.
const DESKTOP: [Look; 2] = [Look::macos(), Look::standard()];

/// The word in the status bar's pill, if the last frame painted one: the
/// text that stands on a fill of the selection's tone at the window's foot.
pub(super) fn pill(harness: &Harness) -> Option<String> {
    let foot = harness.size.y - 40.0;
    let selection = harness.app.palette.selection;
    let pills: Vec<Rect> = harness
        .fills
        .iter()
        .filter(|(rect, color)| *color == selection && rect.top() >= foot && rect.height() <= 20.5)
        .map(|(rect, _)| *rect)
        .collect();
    harness
        .text_rects
        .iter()
        .find(|(_, rect)| pills.iter().any(|pill| pill.contains_rect(*rect)))
        .map(|(text, _)| text.clone())
}

/// Whether the pill says `word`, once the frames have settled.
fn shows(harness: &mut Harness, word: &str) -> bool {
    harness.settle();
    pill(harness).as_deref() == Some(word)
}

/// Fails unless the pill says `word`, in `look`.
fn expect(harness: &mut Harness, look: Look, word: &str) {
    assert!(
        shows(harness, word),
        "{}: {word} expected, {:?} shown",
        look.name,
        pill(harness)
    );
}

/// A Bookshop connection in `look`, its `authors` table open with its
/// first page read.
fn authors(look: Look) -> (Harness, ConnTabId) {
    let mut harness = Harness::new();
    harness.set_look(look);
    let tab = harness.connect_with(fixture_connection(), bookshop_objects());
    harness.app.apply(Action::OpenObject {
        tab,
        object: ObjectRef::new("main", "authors"),
        kind: ObjectKind::Table,
        pin: true,
    });
    harness.answer_rows(crate::testing::page(3, false));
    harness.settle();
    (harness, tab)
}

/// What has the keyboard, as a screen reader has it: its name and role.
fn focused(harness: &mut Harness) -> (String, Role) {
    let tree = harness.settle();
    let role = tree
        .nodes
        .iter()
        .find(|(id, _)| *id == tree.focus)
        .map_or(Role::Unknown, |(_, node)| node.role());
    (super::tests::focused_name(&tree), role)
}

/// Steps with F6 until the keyboard is on the node `name` with `role`:
/// the grid is a group named Rows, the switch's tab another Rows.
fn reach(harness: &mut Harness, name: &str, role: Role) {
    let mut seen = vec![focused(harness)];
    while seen
        .last()
        .is_none_or(|last| last.0 != name || last.1 != role)
    {
        assert!(seen.len() <= 12, "{name} not reached: {seen:?}");
        harness.press(Key::F6, Modifiers::NONE);
        seen.push(focused(harness));
    }
}

/// Steps with F6 until the pill says `word`.
fn walk_to(harness: &mut Harness, word: &str) {
    let mut seen = vec![pill(harness)];
    while !shows(harness, word) {
        assert!(seen.len() <= 12, "{word} not reached: {seen:?}");
        harness.press(Key::F6, Modifiers::NONE);
        seen.push(pill(harness));
    }
}

/// A click at `pos`, as the pointer makes it.
fn click_at(harness: &mut Harness, pos: egui::Pos2) {
    press_at(harness, pos, egui::PointerButton::Primary);
}

/// A press and release of `button` at `pos`.
fn press_at(harness: &mut Harness, pos: egui::Pos2, button: egui::PointerButton) {
    let button = |pressed| egui::Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers: Modifiers::NONE,
    };
    harness.frame(vec![egui::Event::PointerMoved(pos)]);
    harness.frame(vec![button(true)]);
    harness.frame(vec![button(false)]);
    harness.settle();
}

/// A click on the first cell of the first row.
fn click_cell(harness: &mut Harness) {
    let tree = harness.settle();
    let at = crate::testing::bounds(&tree, "Row 1", Role::Button).expect("the row");
    let gutter = crate::ui::grid::gutter(&harness.app.look);
    click_at(harness, at.left_center() + egui::vec2(gutter + 10.0, 0.0));
}

/// A click on the tree's row of `name`.
fn click_tree_row(harness: &mut Harness, name: &str) {
    press_tree_row(harness, name, egui::PointerButton::Primary);
}

/// A press of `button` on the tree's row of `name`.
fn press_tree_row(harness: &mut Harness, name: &str, button: egui::PointerButton) {
    let tree = harness.settle();
    let row = crate::testing::tree_row(&tree, name).expect("the row");
    let (_, node) = tree.nodes.iter().find(|(id, _)| *id == row).unwrap();
    let at = node.bounds().expect("its bounds");
    let middle = ((at.y0 + at.y1) / 2.0) as f32;
    press_at(harness, egui::pos2(at.x0 as f32 + 40.0, middle), button);
}

/// The tree and the rows, each reached by F6 and by a click: the pill
/// says the same either way.
#[test]
fn f6_and_a_click_name_the_same_pane() {
    for look in DESKTOP {
        let (mut harness, _) = authors(look);
        reach(&mut harness, "Objects", Role::Tree);
        expect(&mut harness, look, "Tables");
        reach(&mut harness, "Rows", Role::Group);
        expect(&mut harness, look, "Data");
        // A right-click on a table's row: its menu is about the row, and
        // the tree has the keyboard once the menu is put away.
        press_tree_row(&mut harness, "authors", egui::PointerButton::Secondary);
        harness.press(Key::Escape, Modifiers::NONE);
        expect(&mut harness, look, "Tables");
        click_cell(&mut harness);
        expect(&mut harness, look, "Data");
        reach(&mut harness, "Objects", Role::Tree);
        expect(&mut harness, look, "Tables");
        // A click opens the table, and its rows have the keyboard.
        click_tree_row(&mut harness, "authors");
        expect(&mut harness, look, "Data");
    }
}

/// With the keyboard on a control between the panes, the pill names the
/// pane the shortcuts reach from it: on the switch's Rows tab after the
/// rows, the rows; on the table's tab after the tree, the tree.
#[test]
fn on_a_control_the_pill_names_where_the_shortcuts_go() {
    for look in DESKTOP {
        let (mut harness, tab) = authors(look);
        reach(&mut harness, "Rows", Role::Group);
        harness.press(Key::F6, Modifiers::SHIFT);
        assert_eq!(focused(&mut harness), ("Rows".to_string(), Role::Tab));
        assert_eq!(harness.app.workspace(tab).unwrap().pane, Pane::Grid);
        expect(&mut harness, look, "Data");
        reach(&mut harness, "Objects", Role::Tree);
        reach(&mut harness, "authors tab", Role::Button);
        assert_eq!(harness.app.workspace(tab).unwrap().pane, Pane::Tree);
        expect(&mut harness, look, "Tables");
    }
}

/// A cell being edited is the rows' own: the pill still says Data.
#[test]
fn a_cell_being_edited_counts_as_the_rows() {
    for look in DESKTOP {
        let (mut harness, tab, id) = covers_in(look);
        let cell = crate::model::CellPos { row: 0, col: 1 };
        let start = crate::model::EditStart::Value;
        harness.app.apply(Action::EditCell {
            tab,
            id,
            cell,
            start,
        });
        harness.settle();
        assert!(harness.ctx.text_edit_focused(), "{}", look.name);
        expect(&mut harness, look, "Data");
    }
}

/// The row panel's fields have the keyboard after Cmd+I on a row, and Esc
/// gives it back to the rows.
#[test]
fn the_row_panel_is_named_while_its_fields_have_the_keyboard() {
    for look in DESKTOP {
        let (mut harness, tab, id) = covers_in(look);
        select(&mut harness, tab, id, (0, 1));
        expect(&mut harness, look, "Data");
        harness.press(Key::I, Modifiers::COMMAND);
        expect(&mut harness, look, "Row panel");
        harness.press(Key::Escape, Modifiers::NONE);
        expect(&mut harness, look, "Data");
    }
}

/// A JSON field's tree is the row panel's: the pill says Row panel while
/// the tree has the keys, and again once Esc gives them back to the field.
#[test]
fn the_row_panel_is_named_while_a_json_fields_tree_has_the_keys() {
    for look in DESKTOP {
        let (mut harness, tab, id) = super::tests::json_field(look, r#"{"plan":"pro"}"#);
        expect(&mut harness, look, "Row panel");
        harness.press(Key::ArrowRight, Modifiers::NONE);
        assert!(super::tests::in_tree(&harness, tab, id), "{}", look.name);
        expect(&mut harness, look, "Row panel");
        harness.press(Key::Escape, Modifiers::NONE);
        assert!(!super::tests::in_tree(&harness, tab, id), "{}", look.name);
        expect(&mut harness, look, "Row panel");
    }
}

/// The Structure view names itself.
#[test]
fn the_structure_view_is_named() {
    for look in DESKTOP {
        let (mut harness, tab, id) = covers_in(look);
        set_view(&mut harness, tab, id, ObjectView::Structure);
        expect(&mut harness, look, "Structure");
    }
}

/// Where the table's footer runs short of room the pill stays, and what
/// is selected gives way first.
#[test]
fn a_narrow_footer_keeps_the_pill_and_drops_the_selection_first() {
    for look in DESKTOP {
        for (width, kept) in [(1280.0, true), (1000.0, false)] {
            let mut harness = Harness::with_size(egui::vec2(width, 650.0));
            harness.set_look(look);
            let (tab, id) = harness.book_covers();
            select(&mut harness, tab, id, (0, 1));
            expect(&mut harness, look, "Data");
            let selected = harness
                .painted
                .iter()
                .any(|(text, _)| text == "1 row selected");
            assert_eq!(selected, kept, "{} at {width}", look.name);
            assert!(
                harness
                    .painted
                    .iter()
                    .any(|(text, _)| text.starts_with("Query")),
                "{} at {width}",
                look.name
            );
        }
    }
}

/// The pieces of text in the window's last `bar` points that overlap each
/// other or run past the window's edge, the pill counted as one piece.
fn overlaps(harness: &Harness, bar: f32) -> Vec<(String, String)> {
    overlaps_with(harness, bar, Vec::new())
}

/// [`overlaps`], with `more` pieces that draw no text (a button, a
/// spinner) counted too.
fn overlaps_with(harness: &Harness, bar: f32, more: Vec<(String, Rect)>) -> Vec<(String, String)> {
    let top = harness.size.y - bar;
    let foot = harness.size.y - 40.0;
    let selection = harness.app.palette.selection;
    let pill = harness
        .fills
        .iter()
        .find(|(rect, color)| *color == selection && rect.top() >= foot && rect.height() <= 20.5)
        .map(|(rect, _)| *rect);
    let mut pieces: Vec<(String, Rect)> = harness
        .text_rects
        .iter()
        .filter(|(text, rect)| rect.top() >= top - 1.0 && !text.trim().is_empty())
        .filter(|(_, rect)| pill.is_none_or(|pill| !pill.contains_rect(*rect)))
        .cloned()
        .collect();
    pieces.extend(pill.map(|pill| ("pill".to_string(), pill)));
    pieces.extend(more);
    let mut found = Vec::new();
    for (at, (a, a_rect)) in pieces.iter().enumerate() {
        for (b, b_rect) in &pieces[at + 1..] {
            let both = a_rect.intersect(*b_rect);
            if both.width() > 1.0 && both.height() > 1.0 {
                found.push((a.clone(), b.clone()));
            }
        }
        if a_rect.right() > harness.size.x + 0.5 {
            found.push((a.clone(), "the window's edge".to_string()));
        }
        if a_rect.left() < -0.5 {
            found.push((a.clone(), "the window's left edge".to_string()));
        }
    }
    found
}

/// A read-only table whose page has more rows and no order by key, with a
/// filter and a row selected: every note the footer has. From the
/// narrowest window up, with the row panel shut and open, nothing in the
/// footer overlaps.
#[test]
fn nothing_in_the_tables_footer_overlaps() {
    for look in DESKTOP {
        for panel in [false, true] {
            let mut harness = Harness::with_size(egui::vec2(1400.0, 650.0));
            harness.set_look(look);
            let (tab, id) = harness.book_covers();
            {
                let workspace = harness.app.workspace_mut(tab).unwrap();
                workspace.pane = Pane::Grid;
                workspace.access = tabletist_db::Access::ReadOnly;
                let object = workspace.object_tab_mut(id).unwrap();
                object.query.raw_where = Some("id > 0".into());
                let page = object.rows.value.as_mut().unwrap();
                page.has_more = true;
                page.ordered_by_key = false;
            }
            select(&mut harness, tab, id, (0, 1));
            if panel {
                harness.app.apply(Action::ToggleRowPanel(tab));
            }
            for width in (720..=1400).step_by(40) {
                harness.size = egui::vec2(width as f32, 650.0);
                harness.settle();
                let found = overlaps(&harness, 33.0);
                assert!(
                    found.is_empty(),
                    "{} at {width}, panel {panel}: {found:?}",
                    look.name
                );
            }
        }
    }
}

/// While a count runs, the footer's right end is the Cancel query button
/// and a spinner, not the time, and the selection gives way against them.
/// After a slow page, whose time is far wider than the button, the
/// selection stays wherever it fits beside the spinner and never runs into
/// it, from the narrowest window up, with the row panel shut and open.
#[test]
fn a_running_count_keeps_the_selection_where_it_fits_beside_its_cancel() {
    let selected = "1 row selected";
    for look in DESKTOP {
        for panel in [false, true] {
            let mut harness = Harness::with_size(egui::vec2(1400.0, 650.0));
            harness.set_look(look);
            let (tab, id) = harness.book_covers();
            {
                let workspace = harness.app.workspace_mut(tab).unwrap();
                workspace.pane = Pane::Grid;
                let object = workspace.object_tab_mut(id).unwrap();
                object.query.raw_where = Some("id > 0".into());
                let page = object.rows.value.as_mut().unwrap();
                page.has_more = true;
                page.elapsed = std::time::Duration::from_secs(123_456);
            }
            select(&mut harness, tab, id, (0, 1));
            if panel {
                harness.app.apply(Action::ToggleRowPanel(tab));
            }
            harness.app.apply(Action::CountRows {
                tab,
                object_tab: id,
            });
            let spinner = harness.ctx.global_style().spacing.interact_size.y;
            let (mut kept, mut dropped) = (false, false);
            for width in (720..=1400).rev().step_by(8) {
                harness.size = egui::vec2(width as f32, 650.0);
                let tree = harness.settle();
                let cancel = crate::testing::bounds(&tree, "Cancel query", Role::Button)
                    .expect("the Cancel query button");
                let spun = Rect::from_min_size(
                    egui::pos2(cancel.left() - 16.0 - spinner, cancel.top()),
                    egui::vec2(spinner, cancel.height()),
                );
                let bar = harness.size.y - 33.0;
                let in_bar = harness
                    .text_rects
                    .iter()
                    .filter(|(text, rect)| rect.top() >= bar - 1.0 && !text.trim().is_empty());
                let state = in_bar.clone().find(|(text, _)| text == selected);
                // Where the left side's text ends.
                let left = in_bar
                    .filter(|(text, rect)| text != selected && rect.left() < spun.left())
                    .map(|(_, rect)| rect.right())
                    .fold(f32::MIN, f32::max);
                let at = format!("{} at {width}, panel {panel}", look.name);
                match state {
                    Some((_, rect)) => {
                        kept = true;
                        assert!(
                            rect.right() <= spun.left() + 0.5 && rect.left() >= left,
                            "{at}: the selection {rect:?} runs into the spinner {spun:?}"
                        );
                    }
                    None => {
                        dropped = true;
                        // A 16 pt gap on each side of the selection.
                        let width = selected_width(&harness, look, selected);
                        assert!(
                            spun.left() - left < width + 32.0 + 1.0,
                            "{at}: the selection was dropped with {} pt for its {width}",
                            spun.left() - left - 32.0
                        );
                    }
                }
            }
            assert!(kept && dropped, "{}, panel {panel}", look.name);
        }
    }
}

/// How wide `text` is in the status bar's tone, in `look`.
fn selected_width(harness: &Harness, look: Look, text: &str) -> f32 {
    crate::ui::widgets::secondary(&look).width(&harness.ctx, look.faces, text)
}

/// A dialog takes the pill away; closing it brings back the one before.
#[test]
fn a_dialog_takes_the_pill_away() {
    for look in DESKTOP {
        let (mut harness, _) = authors(look);
        reach(&mut harness, "Rows", Role::Group);
        expect(&mut harness, look, "Data");
        super::tests::type_key(&mut harness, Key::Questionmark, "?");
        assert!(harness.app.dialog.is_some(), "{}", look.name);
        assert_eq!(pill(&harness), None, "{}", look.name);
        harness.press(Key::Escape, Modifiers::NONE);
        assert!(harness.app.dialog.is_none(), "{}", look.name);
        expect(&mut harness, look, "Data");
    }
}

/// The terminal look names the pane's keys on its status line instead:
/// it draws no pill.
#[test]
fn the_terminal_look_draws_no_pill() {
    let (mut harness, _, _) = covers_in(Look::omarchy());
    harness.settle();
    assert_eq!(pill(&harness), None);
}

/// The DDL view names itself on its own footer, and again once F6 brings
/// the keyboard from the tree to its text, which takes no keys from the
/// tree.
#[test]
fn the_ddl_view_is_named() {
    for look in DESKTOP {
        let (mut harness, _, _) = ddl_view(look, Driver::Postgres);
        expect(&mut harness, look, "DDL");
        reach(&mut harness, "Objects", Role::Tree);
        expect(&mut harness, look, "Tables");
        reach(&mut harness, "DDL of book_covers", Role::MultilineTextInput);
        expect(&mut harness, look, "DDL");
    }
}

/// A definition far taller than the view: its text's full rectangle runs
/// past the window's foot, and the keyboard in it still names the DDL.
#[test]
fn a_long_ddl_is_named_where_it_shows() {
    for look in DESKTOP {
        let (mut harness, tab, id) = covers(look, Driver::Postgres);
        set_view(&mut harness, tab, id, ObjectView::Ddl);
        let mut ddl = covers_ddl(Driver::Postgres);
        let columns: String = (0..400)
            .map(|at| format!("    note_{at} text,\n"))
            .collect();
        ddl.parts[0].statements[0] =
            format!("CREATE TABLE public.book_covers (\n{columns}    id integer NOT NULL\n);");
        harness.answer_ddl(Ok(ddl));
        harness.settle();
        reach(&mut harness, "Objects", Role::Tree);
        expect(&mut harness, look, "Tables");
        reach(&mut harness, "DDL of book_covers", Role::MultilineTextInput);
        expect(&mut harness, look, "DDL");
    }
}

/// A SQL editor's script is named while it has the keyboard, and its
/// result grid once F6 brings the keyboard there.
#[test]
fn the_script_and_its_results_are_named() {
    for look in DESKTOP {
        let (mut harness, _, _) = ran(look, "select * from book_covers");
        expect(&mut harness, look, "SQL editor");
        walk_to(&mut harness, "Results");
    }
}

/// The Agents tab names itself once shown, and the tree once it takes the
/// keys back.
#[test]
fn the_agents_tab_is_named() {
    for look in DESKTOP {
        let mut harness = Harness::new();
        harness.set_look(look);
        let tab = harness.connect_with(fixture_connection(), bookshop_objects());
        harness.app.apply(Action::ShowAgents(tab));
        expect(&mut harness, look, "Agents");
        reach(&mut harness, "Objects", Role::Tree);
        expect(&mut harness, look, "Tables");
    }
}

/// The start screen names itself while its search or a row of it has the
/// keyboard, and the tree while the tree has it.
#[test]
fn the_start_screen_is_named() {
    for look in DESKTOP {
        let mut harness = Harness::new();
        harness.set_look(look);
        harness.connect_with(fixture_connection(), bookshop_objects());
        reach(&mut harness, "Objects", Role::Tree);
        expect(&mut harness, look, "Tables");
        walk_to(&mut harness, "Start");
        reach(&mut harness, "Objects", Role::Tree);
        expect(&mut harness, look, "Tables");
    }
}

/// Every other desktop status bar, from the narrowest window up, in every
/// language: nothing in it overlaps or runs past the window's edge. Their
/// right ends give way where the room runs out.
#[test]
fn nothing_in_the_other_bars_overlaps() {
    let languages = [
        crate::i18n::Locale::English,
        crate::i18n::Locale::Russian,
        crate::i18n::Locale::BrazilianPortuguese,
    ];
    for look in DESKTOP {
        for locale in languages {
            let mut bars: Vec<(&str, Harness, f32)> = Vec::new();
            for driver in [Driver::Postgres, Driver::Sqlite] {
                let (harness, _, _) = ddl_view(look, driver);
                bars.push(("DDL", harness, 36.0));
            }
            let (harness, _, _) = ran(look, "select * from book_covers");
            bars.push(("SQL editor", harness, 33.0));
            let mut harness = Harness::new();
            harness.set_look(look);
            let tab = harness.connect_with(fixture_connection(), bookshop_objects());
            let mut agents = Harness::new();
            agents.set_look(look);
            let agents_tab = agents.connect_with(fixture_connection(), bookshop_objects());
            agents.app.apply(Action::ShowAgents(agents_tab));
            bars.push(("Agents", agents, 33.0));
            assert!(harness.app.workspace(tab).unwrap().on_start());
            bars.push(("Start", harness, 32.0));
            for (bar, mut harness, height) in bars {
                harness.app.locale = locale;
                for width in (720..=1400).step_by(40) {
                    harness.size = egui::vec2(width as f32, 650.0);
                    harness.settle();
                    let found = overlaps(&harness, height);
                    assert!(
                        found.is_empty(),
                        "{bar}, {} in {locale:?} at {width}: {found:?}",
                        look.name
                    );
                }
            }
        }
    }
}
