//! The Connections list by environment: the switch after the search
//! (macOS, Windows) and `g` (the terminal look) head the list by
//! environment, riskiest first, and the choice is kept in the settings.
//! Folding is kept per view.

use egui::accesskit::Role;
use egui::{Key, Modifiers};

use crate::connections::{ConnectionId, PasswordMode, SavedConnection};
use crate::env::Environment;
use crate::model::Action;
use crate::settings::ConnectionsBy;
use crate::testing::{Harness, bounds};
use crate::theme::Look;

fn looks() -> [Look; 2] {
    [Look::macos(), Look::omarchy()]
}

fn add(
    harness: &mut Harness,
    name: &str,
    group: Option<&str>,
    environment: Environment,
) -> ConnectionId {
    let saved = SavedConnection {
        id: ConnectionId::new(),
        name: name.into(),
        group: group.map(Into::into),
        environment,
        read_only: None,
        password: PasswordMode::None,
        ssh_secret: PasswordMode::None,
        password_command: Vec::new(),
        onepassword: None,
        spec: tabletist_db::ConnectSpec::sqlite(format!("/srv/{name}.db")),
        agents: Default::default(),
    };
    let id = saved.id.clone();
    harness.app.connections.upsert(saved);
    id
}

/// A dev, a production and a staging connection, the Playground in a
/// group named Production, and the Rails test with no environment.
fn bookshop(look: Look) -> Harness {
    let mut harness = Harness::new();
    harness.set_look(look);
    add(&mut harness, "Shop dev", None, Environment::Dev);
    add(&mut harness, "Shop prod", None, Environment::Production);
    add(&mut harness, "Shop staging", None, Environment::Staging);
    add(
        &mut harness,
        "Playground",
        Some("Production"),
        Environment::Local,
    );
    add(&mut harness, "Rails test", None, Environment::None);
    harness.settle();
    harness
}

/// The headings, top to bottom, among `titles`.
fn headings(harness: &mut Harness, titles: &[&str]) -> Vec<String> {
    let tree = harness.settle();
    let mut shown: Vec<(f32, String)> = titles
        .iter()
        .filter_map(|title| {
            let label = harness.app.look.label(title);
            Some((bounds(&tree, &label, Role::Button)?.top(), label))
        })
        .collect();
    shown.sort_by(|one, other| one.0.total_cmp(&other.0));
    shown.into_iter().map(|(_, title)| title).collect()
}

const ENVIRONMENTS: [&str; 5] = ["Production", "Staging", "Dev", "Local", "No environment"];

fn row_shown(harness: &mut Harness, name: &str) -> bool {
    let tree = harness.settle();
    bounds(&tree, name, Role::Button).is_some()
}

#[test]
fn the_switch_heads_the_list_by_environment_and_the_settings_keep_it() {
    for look in looks() {
        let mut harness = bookshop(look);
        let env = look.label(if look.terminal { "env" } else { "Environment" });
        harness.click(&env);
        assert_eq!(
            harness.app.settings.connections_by,
            ConnectionsBy::Environment,
            "{}",
            look.name
        );
        assert_eq!(
            headings(&mut harness, &ENVIRONMENTS),
            ENVIRONMENTS.map(|title| look.label(title)),
            "{}: riskiest first",
            look.name
        );
        // The file says so, and a start reads it.
        let text = &harness.app.settings_file.text;
        assert!(
            text.contains("[connections]\ngroup_by = \"environment\""),
            "{text}"
        );
        let read = crate::settings::Settings::from_toml(text).settings;
        assert_eq!(read.connections_by, ConnectionsBy::Environment);
        // And back.
        let groups = look.label(if look.terminal { "groups" } else { "Groups" });
        harness.click(&groups);
        assert_eq!(harness.app.settings.connections_by, ConnectionsBy::Groups);
        assert!(!harness.app.settings_file.text.contains("group_by"));
    }
}

#[test]
fn g_switches_the_terminals_list_both_ways() {
    let mut harness = bookshop(Look::omarchy());
    crate::ui::tests::type_key(&mut harness, Key::G, "g");
    assert_eq!(
        harness.app.settings.connections_by,
        ConnectionsBy::Environment
    );
    assert!(row_shown(&mut harness, "Shop prod"));
    assert_eq!(headings(&mut harness, &["Production"]), ["production"]);
    crate::ui::tests::type_key(&mut harness, Key::G, "g");
    assert_eq!(harness.app.settings.connections_by, ConnectionsBy::Groups);
}

#[test]
fn a_group_named_production_and_the_production_environment_fold_apart() {
    for look in looks() {
        let mut harness = bookshop(look);
        let tab = harness.app.active_tab_id();
        // The group named Production, folded: the Playground goes.
        harness.app.apply(Action::FoldConnectionGroup {
            tab,
            group: "Production".into(),
        });
        assert!(!row_shown(&mut harness, "Playground"), "{}", look.name);
        harness
            .app
            .apply(Action::SetConnectionsBy(ConnectionsBy::Environment));
        // The environment is open: its row shows.
        assert!(row_shown(&mut harness, "Shop prod"), "{}", look.name);
        harness.app.apply(Action::FoldEnvironment {
            tab,
            environment: Environment::Production,
        });
        assert!(!row_shown(&mut harness, "Shop prod"), "{}", look.name);
        // Each view keeps its own.
        harness
            .app
            .apply(Action::SetConnectionsBy(ConnectionsBy::Groups));
        assert!(!row_shown(&mut harness, "Playground"), "{}", look.name);
        assert!(row_shown(&mut harness, "Shop prod"), "{}", look.name);
    }
}

#[test]
fn the_keys_move_in_the_order_the_environments_show() {
    let mut harness = bookshop(Look::omarchy());
    harness
        .app
        .apply(Action::SetConnectionsBy(ConnectionsBy::Environment));
    let tab = harness.app.active_tab_id();
    let mut order = Vec::new();
    for _ in 0..5 {
        harness
            .app
            .apply(Action::MovePickerSelection { tab, step: 1 });
        let selected = harness.app.picker_mut(tab).unwrap().selected.clone();
        let name = harness.app.connections.get(&selected.unwrap()).unwrap();
        order.push(name.name.clone());
    }
    assert_eq!(
        order,
        [
            "Shop prod",
            "Shop staging",
            "Shop dev",
            "Playground",
            "Rails test"
        ]
    );
}

#[test]
fn an_environments_heading_has_nothing_to_rename() {
    let mut harness = bookshop(Look::macos());
    harness
        .app
        .apply(Action::SetConnectionsBy(ConnectionsBy::Environment));
    let tree = harness.settle();
    let rect = bounds(&tree, "Local", Role::Button).expect("the Local heading");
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
    assert!(!harness.has("Rename group…"));
}

#[test]
fn deleting_a_row_under_a_folded_environment_unfolds_it() {
    let mut harness = bookshop(Look::omarchy());
    harness
        .app
        .apply(Action::SetConnectionsBy(ConnectionsBy::Environment));
    let tab = harness.app.active_tab_id();
    harness.app.apply(Action::FoldEnvironment {
        tab,
        environment: Environment::Production,
    });
    assert!(!row_shown(&mut harness, "Shop prod"));
    // The keys still reach it: the first row is production's.
    harness
        .app
        .apply(Action::MovePickerSelection { tab, step: 1 });
    let conn = harness
        .app
        .picker_mut(tab)
        .unwrap()
        .selected
        .clone()
        .unwrap();
    harness.app.apply(Action::AskDeleteConnection(conn.clone()));
    let picker = harness.app.picker_mut(tab).unwrap();
    assert_eq!(picker.deleting.as_ref(), Some(&conn));
    assert!(picker.folded_environments.is_empty());
    assert!(row_shown(&mut harness, "Shop prod"));
}
