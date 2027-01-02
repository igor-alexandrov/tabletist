//! Moving a connection to another group and renaming a group, in the
//! Connections list: the rows' menus and the headings' on macOS and
//! Windows, `m` and `R` in the terminal look. What changes is saved.

use egui::accesskit::Role;
use egui::{Key, Modifiers};

use crate::connections::{ConnectionId, PasswordMode, SavedConnection};
use crate::env::Environment;
use crate::model::{Action, Dialog, Naming};
use crate::testing::{Harness, bounds};
use crate::theme::Look;

fn add(harness: &mut Harness, name: &str, group: Option<&str>, path: &str) -> ConnectionId {
    let saved = SavedConnection {
        id: ConnectionId::new(),
        name: name.into(),
        group: group.map(Into::into),
        environment: Environment::Local,
        read_only: None,
        password: PasswordMode::None,
        ssh_secret: PasswordMode::None,
        password_command: Vec::new(),
        onepassword: None,
        spec: tabletist_db::ConnectSpec::sqlite(path),
        agents: Default::default(),
    };
    let id = saved.id.clone();
    harness.app.connections.upsert(saved);
    id
}

/// Two connections that share a name, the Playground in Experiments, the
/// Scratch pad in Experiments too, and the Rails test. Returns the
/// Playground's and the Rails test's ids.
fn bookshop(look: Look) -> (Harness, ConnectionId, ConnectionId) {
    let mut harness = Harness::new();
    harness.set_look(look);
    add(&mut harness, "Bookshop", None, "/srv/bookshop_dev.db");
    add(&mut harness, "Bookshop", None, "/srv/bookshop_staging.db");
    let play = add(
        &mut harness,
        "Playground",
        Some("Experiments"),
        "/srv/playground.db",
    );
    add(
        &mut harness,
        "Scratch",
        Some("Experiments"),
        "/srv/scratch.db",
    );
    let test = add(&mut harness, "Rails test", None, "/srv/bookshop_test.db");
    harness.settle();
    (harness, play, test)
}

fn group_of(harness: &Harness, conn: &ConnectionId) -> Option<String> {
    harness.app.connections.get(conn).unwrap().group.clone()
}

/// How many times the app asked the backend to write `connections.toml`.
fn saves(harness: &Harness) -> usize {
    harness
        .app
        .backend
        .sent
        .iter()
        .filter(|command| {
            matches!(
                command,
                crate::backend::Command::Save {
                    file: crate::backend::StateFile::Connections { .. },
                    ..
                }
            )
        })
        .count()
}

fn select(harness: &mut Harness, conn: &ConnectionId) {
    let tab = harness.app.active_tab_id();
    harness.app.apply(Action::SelectConnection {
        tab,
        conn: Some(conn.clone()),
    });
    harness.settle();
}

/// Presses the letter `key`, which types `text`, as the list reads it.
fn letter(harness: &mut Harness, key: Key, text: &str) {
    crate::ui::tests::type_key(harness, key, text);
}

/// Types `text` as the keyboard does, one frame for it.
fn typed(harness: &mut Harness, text: &str) {
    harness.frame(vec![egui::Event::Text(text.into())]);
    harness.settle();
}

/// Replaces what the field with the keyboard holds with `text`.
fn type_over(harness: &mut Harness, text: &str) {
    harness.press(Key::A, Modifiers::COMMAND);
    typed(harness, text);
}

/// Right-clicks the heading or row labelled `label`, by the pointer.
fn right_click(harness: &mut Harness, label: &str) {
    let tree = harness.settle();
    let rect = bounds(&tree, label, Role::Button)
        .unwrap_or_else(|| panic!("no {label}: {:?}", crate::testing::labels(&tree)));
    let pos = rect.left_center() + egui::vec2(60.0, 0.0);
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

/// The headings' tops, top to bottom, and which of `rows` is under each.
fn heading_of(harness: &mut Harness, row: &str) -> Option<String> {
    let tree = harness.settle();
    let row_top = bounds(&tree, row, Role::Button)?.top();
    let titles: Vec<String> = {
        let all: Vec<&SavedConnection> = harness.app.connections.connections.iter().collect();
        crate::connections::groups::groups(&all)
            .into_iter()
            .map(|group| group.title)
            .collect()
    };
    titles
        .into_iter()
        .filter_map(|title| Some((bounds(&tree, &title, Role::Button)?.top(), title)))
        .filter(|(top, _)| *top < row_top)
        .max_by(|one, other| one.0.total_cmp(&other.0))
        .map(|(_, title)| title)
}

#[test]
fn a_rows_menu_moves_it_to_a_group_and_the_rules_own_clears_it() {
    let (mut harness, play, _) = bookshop(Look::macos());
    let before = saves(&harness);
    harness.click("More actions for Playground");
    // The groups shown, and the one the rule would give it, its own ticked.
    for offered in ["Group Bookshop", "Group Experiments", "Group Local"] {
        assert!(harness.has(offered), "{offered}");
    }
    assert!(!harness.has("Group Remote"));
    harness.click("Group Bookshop");
    assert_eq!(group_of(&harness, &play).as_deref(), Some("Bookshop"));
    assert_eq!(saves(&harness), before + 1);
    harness.press(Key::Escape, Modifiers::NONE);
    assert_eq!(
        heading_of(&mut harness, "Playground").as_deref(),
        Some("Bookshop")
    );
    // Local is the rule's: chosen, the Playground has no group of its own.
    harness.click("More actions for Playground");
    harness.click("Group Local");
    assert_eq!(group_of(&harness, &play), None);
}

#[test]
fn new_group_in_a_rows_menu_opens_its_form_ready_to_name_one() {
    let (mut harness, play, _) = bookshop(Look::macos());
    harness.click("More actions for Playground");
    harness.click("New group…");
    let Some(Dialog::Connection(form)) = &harness.app.dialog else {
        panic!("the form opens");
    };
    assert_eq!(form.group_typed.as_deref(), Some(""));
    harness.settle();
    typed(&mut harness, "Side projects");
    harness.app.apply(Action::SaveConnection { connect: false });
    assert_eq!(group_of(&harness, &play).as_deref(), Some("Side projects"));
}

#[test]
fn a_named_headings_menu_renames_every_row_under_it() {
    let (mut harness, play, _) = bookshop(Look::macos());
    let scratch = harness
        .app
        .connections
        .connections
        .iter()
        .find(|saved| saved.name == "Scratch")
        .unwrap()
        .id
        .clone();
    // The rule's own headings have nothing to rename.
    right_click(&mut harness, "Local");
    assert!(!harness.has("Rename group…"));
    harness.press(Key::Escape, Modifiers::NONE);
    right_click(&mut harness, "Experiments");
    harness.click("Rename group…");
    // The title is a field with the keyboard, its words in it.
    let tab = harness.app.active_tab_id();
    let naming = harness.app.picker_mut(tab).unwrap().naming.clone().unwrap();
    assert_eq!(naming.what, Naming::Rename("Experiments".into()));
    assert!(harness.has("Group name"));
    type_over(&mut harness, "Side projects");
    harness.press(Key::Enter, Modifiers::NONE);
    assert!(harness.app.picker_mut(tab).unwrap().naming.is_none());
    assert_eq!(group_of(&harness, &play).as_deref(), Some("Side projects"));
    assert_eq!(
        group_of(&harness, &scratch).as_deref(),
        Some("Side projects")
    );
    assert_eq!(
        heading_of(&mut harness, "Scratch").as_deref(),
        Some("Side projects")
    );
}

#[test]
fn escape_in_a_headings_field_keeps_its_title() {
    let (mut harness, play, _) = bookshop(Look::macos());
    let before = saves(&harness);
    right_click(&mut harness, "Experiments");
    harness.click("Rename group…");
    type_over(&mut harness, "Side projects");
    harness.press(Key::Escape, Modifiers::NONE);
    let tab = harness.app.active_tab_id();
    assert!(harness.app.picker_mut(tab).unwrap().naming.is_none());
    assert_eq!(group_of(&harness, &play).as_deref(), Some("Experiments"));
    assert_eq!(saves(&harness), before);
    assert!(!harness.has("Group name"));
}

#[test]
fn m_moves_the_row_to_a_group_from_the_terminals_list() {
    let (mut harness, play, _) = bookshop(Look::omarchy());
    select(&mut harness, &play);
    letter(&mut harness, Key::M, "m");
    let Some(Dialog::GroupList(list)) = &harness.app.dialog else {
        panic!("m opens the list");
    };
    assert_eq!(list.titles, ["Bookshop", "Experiments", "Local"]);
    assert_eq!(list.current, "Experiments");
    // The cursor starts on its own group: k goes up to Bookshop.
    assert!(harness.has("new group…"));
    letter(&mut harness, Key::K, "k");
    harness.press(Key::Enter, Modifiers::NONE);
    assert!(harness.app.dialog.is_none());
    assert_eq!(group_of(&harness, &play).as_deref(), Some("Bookshop"));
}

#[test]
fn new_group_in_the_terminals_list_asks_in_the_status_line() {
    let (mut harness, _, test) = bookshop(Look::omarchy());
    select(&mut harness, &test);
    letter(&mut harness, Key::M, "m");
    // Past the groups: new group….
    for _ in 0..3 {
        letter(&mut harness, Key::J, "j");
    }
    harness.press(Key::Enter, Modifiers::NONE);
    assert!(harness.app.dialog.is_none());
    assert!(harness.has("new group:"));
    typed(&mut harness, "Clients");
    harness.press(Key::Enter, Modifiers::NONE);
    assert_eq!(group_of(&harness, &test).as_deref(), Some("Clients"));
    assert!(!harness.has("new group:"));
}

#[test]
fn r_renames_the_rows_group_in_the_status_line() {
    let (mut harness, play, _) = bookshop(Look::omarchy());
    select(&mut harness, &play);
    letter(&mut harness, Key::R, "R");
    assert!(harness.has("rename Experiments:"));
    type_over(&mut harness, "Side projects");
    harness.press(Key::Enter, Modifiers::NONE);
    assert_eq!(group_of(&harness, &play).as_deref(), Some("Side projects"));
    // Esc leaves it as it was.
    letter(&mut harness, Key::R, "R");
    type_over(&mut harness, "Other");
    harness.press(Key::Escape, Modifiers::NONE);
    assert_eq!(group_of(&harness, &play).as_deref(), Some("Side projects"));
}

#[test]
fn r_on_a_row_with_no_group_of_its_own_says_so() {
    let (mut harness, _, test) = bookshop(Look::omarchy());
    select(&mut harness, &test);
    letter(&mut harness, Key::R, "R");
    let tab = harness.app.active_tab_id();
    assert!(harness.app.picker_mut(tab).unwrap().naming.is_none());
    assert_eq!(
        crate::ui::toast::said(&harness.ctx).as_deref(),
        Some("Rails test has no group of its own to rename")
    );
}

#[test]
fn a_move_and_enter_in_one_frame_choose_the_row_moved_to() {
    let (mut harness, play, _) = bookshop(Look::omarchy());
    select(&mut harness, &play);
    letter(&mut harness, Key::M, "m");
    // `k` and Enter in one frame, as a fast typist sends them.
    harness.frame(vec![
        crate::testing::key(Key::K, Modifiers::NONE),
        egui::Event::Text("k".into()),
        crate::testing::key(Key::Enter, Modifiers::NONE),
    ]);
    harness.frame(vec![
        crate::testing::release(Key::K, Modifiers::NONE),
        crate::testing::release(Key::Enter, Modifiers::NONE),
    ]);
    harness.settle();
    assert!(harness.app.dialog.is_none());
    assert_eq!(group_of(&harness, &play).as_deref(), Some("Bookshop"));
}

#[test]
fn a_heading_the_rule_fills_in_part_is_not_renamed() {
    let (mut harness, _, _) = bookshop(Look::omarchy());
    // Put in Local by hand, beside the Rails test the rule put there.
    let reports = add(&mut harness, "Reports", Some("Local"), "/srv/reports.db");
    harness.settle();
    select(&mut harness, &reports);
    letter(&mut harness, Key::R, "R");
    let tab = harness.app.active_tab_id();
    assert!(harness.app.picker_mut(tab).unwrap().naming.is_none());
    assert_eq!(
        crate::ui::toast::said(&harness.ctx).as_deref(),
        Some("Local holds connections the list put there itself")
    );
    // Nor from its heading's menu on macOS.
    harness.set_look(Look::macos());
    right_click(&mut harness, "Local");
    assert!(!harness.has("Rename group…"));
}

#[test]
fn the_status_lines_field_stays_in_the_window_for_a_long_title() {
    let (mut harness, _, _) = bookshop(Look::omarchy());
    let tab = harness.app.active_tab_id();
    let long = "Experiments ".repeat(30);
    harness.app.apply(Action::NameGroup {
        tab,
        what: Naming::Rename(long.trim().into()),
    });
    let tree = harness.settle();
    let field = tree
        .nodes
        .iter()
        .find(|(_, node)| node.role() == Role::TextInput)
        .and_then(|(_, node)| node.bounds())
        .expect("the field");
    let window = harness.ctx.content_rect();
    assert!(
        f64::from(window.right()) - field.x0 >= 200.0,
        "{field:?} in {window:?}"
    );
}

#[test]
fn enter_then_a_move_in_one_frame_choose_the_row_shown() {
    let (mut harness, play, _) = bookshop(Look::omarchy());
    select(&mut harness, &play);
    letter(&mut harness, Key::M, "m");
    // Enter on Experiments, the Playground's own, then `k`, in one frame.
    harness.frame(vec![
        crate::testing::key(Key::Enter, Modifiers::NONE),
        crate::testing::key(Key::K, Modifiers::NONE),
        egui::Event::Text("k".into()),
    ]);
    harness.frame(vec![
        crate::testing::release(Key::Enter, Modifiers::NONE),
        crate::testing::release(Key::K, Modifiers::NONE),
    ]);
    harness.settle();
    assert!(harness.app.dialog.is_none());
    assert_eq!(group_of(&harness, &play).as_deref(), Some("Experiments"));
}

#[test]
fn a_search_that_hides_the_rules_rows_offers_no_rename() {
    let (mut harness, _, _) = bookshop(Look::macos());
    // Put in Local by hand, beside the Rails test the rule put there.
    add(&mut harness, "Reports", Some("Local"), "/srv/reports.db");
    let tab = harness.app.active_tab_id();
    harness.app.picker_mut(tab).unwrap().search = "reports".into();
    let tree = harness.settle();
    assert!(bounds(&tree, "Rails test", Role::Button).is_none());
    right_click(&mut harness, "Local");
    assert!(!harness.has("Rename group…"));
}

#[test]
fn a_search_leaves_a_row_under_its_heading_and_a_rename_where_it_shows() {
    let mut harness = Harness::new();
    harness.set_look(Look::macos());
    add(&mut harness, "Bookshop", None, "/srv/bookshop_dev.db");
    add(&mut harness, "Bookshop", None, "/srv/bookshop_staging.db");
    // Every row of Local put there by hand: Local is the person's.
    let reports = add(&mut harness, "Reports", Some("Local"), "/srv/reports.db");
    harness.settle();
    let tab = harness.app.active_tab_id();
    harness.app.picker_mut(tab).unwrap().search = "staging".into();
    // The Bookshop found stays under its shared name, not Local, so the
    // Local heading the search hides is not one it could be renamed under.
    let tree = harness.settle();
    let named = |label: &str| {
        tree.nodes
            .iter()
            .filter(|(_, node)| node.role() == Role::Button && node.label() == Some(label))
            .count()
    };
    // Its heading and its row.
    assert_eq!(named("Bookshop"), 2, "{:?}", crate::testing::labels(&tree));
    assert_eq!(named("Local"), 0);
    right_click(&mut harness, "Bookshop");
    assert!(!harness.has("Rename group…"));
    assert_eq!(group_of(&harness, &reports).as_deref(), Some("Local"));
}

#[test]
fn letters_right_after_r_are_the_names_not_the_lists() {
    let (mut harness, play, _) = bookshop(Look::omarchy());
    select(&mut harness, &play);
    // `R`, then `e` in the very next frame, before the status line's field
    // has taken the keyboard: `e` would open the connection's form.
    harness.frame(vec![
        crate::testing::key(Key::R, Modifiers::SHIFT),
        egui::Event::Text("R".into()),
    ]);
    harness.frame(vec![
        crate::testing::key(Key::E, Modifiers::NONE),
        egui::Event::Text("e".into()),
    ]);
    harness.frame(vec![crate::testing::release(Key::E, Modifiers::NONE)]);
    assert!(harness.app.dialog.is_none(), "e opened no form");
    let tab = harness.app.active_tab_id();
    assert!(harness.app.picker_mut(tab).unwrap().naming.is_some());
}

#[test]
fn a_name_that_writes_a_placeholder_is_said_as_it_is() {
    let (mut harness, _, _) = bookshop(Look::omarchy());
    let odd = add(&mut harness, "Test {group}", None, "/srv/odd.db");
    harness.settle();
    select(&mut harness, &odd);
    letter(&mut harness, Key::R, "R");
    assert_eq!(
        crate::ui::toast::said(&harness.ctx).as_deref(),
        Some("Test {group} has no group of its own to rename")
    );
}

#[test]
fn enter_on_a_blank_new_group_keeps_the_rows_group() {
    let (mut harness, play, _) = bookshop(Look::omarchy());
    let before = saves(&harness);
    select(&mut harness, &play);
    letter(&mut harness, Key::M, "m");
    // Experiments, Local, then new group….
    for _ in 0..2 {
        letter(&mut harness, Key::J, "j");
    }
    harness.press(Key::Enter, Modifiers::NONE);
    assert!(harness.has("new group:"));
    typed(&mut harness, "   ");
    harness.press(Key::Enter, Modifiers::NONE);
    assert!(!harness.has("new group:"));
    assert_eq!(group_of(&harness, &play).as_deref(), Some("Experiments"));
    assert_eq!(saves(&harness), before);
}
