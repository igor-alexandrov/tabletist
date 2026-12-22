//! Review programmatic access, through AccessKit: what the files give
//! programs beyond what this computer approved is named and held, Keep
//! serves it, Turn off puts it back, and Settings › Agents opens it. In
//! both looks.

use crate::backend::{AgentsCommand, Command};
use crate::connections::{AgentAccess, ConnectionId};
use crate::model::{Action, Dialog, SettingsPane};
use crate::testing::Harness;
use crate::theme::Look;

fn looks() -> [Look; 2] {
    [Look::macos(), Look::omarchy()]
}

/// A window in `look` whose files give the Bookshop Read and turn
/// programmatic access on, as a hand or a sync might: none of it approved.
fn changed_outside(look: Look) -> (Harness, ConnectionId) {
    let mut harness = Harness::new();
    harness.set_look(look);
    let mut saved = crate::testing::fixture_connection();
    saved.name = "Bookshop".into();
    saved.agents.access = AgentAccess::Read;
    let id = saved.id.clone();
    harness.app.connections.upsert(saved);
    harness.app.settings.mcp_enabled = true;
    harness.app.check_agents();
    harness.app.serve_agents();
    harness.settle();
    (harness, id)
}

/// How many connections the agents' policy offered last.
fn offered(harness: &Harness) -> Option<usize> {
    harness
        .app
        .backend
        .sent
        .iter()
        .rev()
        .find_map(|command| match command {
            Command::Agents(AgentsCommand::Policy { connections, .. }) => Some(connections.len()),
            _ => None,
        })
}

#[test]
fn what_the_files_give_beyond_the_approval_is_held_and_named() {
    for look in looks() {
        let name = look.name;
        let (mut harness, id) = changed_outside(look);
        let saved = harness.app.connections.get(&id).unwrap().clone();
        assert_eq!(
            harness.app.agents_access(&saved),
            AgentAccess::Off,
            "{name}"
        );
        assert_eq!(offered(&harness).unwrap_or(0), 0, "{name}");
        harness.app.apply(Action::ReviewAccess);
        harness.settle();
        assert!(
            matches!(harness.app.dialog, Some(Dialog::AccessReview)),
            "{name}"
        );
        assert!(
            harness.has("Tabletist's files give programs more than this computer approved. Until you keep it, programs get none of it."),
            "{name}"
        );
        assert!(harness.has("Programmatic access is turned on."), "{name}");
        assert!(harness.has("Bookshop · dev · Read"), "{name}");
        assert!(harness.has("500 rows, 10 s"), "{name}");
        for button in ["Keep all", "Turn off", "Later"] {
            assert!(harness.has(button), "{name}: {button}");
        }
    }
}

#[test]
fn keep_all_serves_it_and_the_review_has_nothing_left() {
    for look in looks() {
        let name = look.name;
        let (mut harness, id) = changed_outside(look);
        harness.app.apply(Action::ReviewAccess);
        harness.click("Keep all");
        harness.settle();
        assert!(harness.app.dialog.is_none(), "{name}");
        let saved = harness.app.connections.get(&id).unwrap().clone();
        assert_eq!(
            harness.app.agents_access(&saved),
            AgentAccess::Read,
            "{name}"
        );
        assert_eq!(offered(&harness), Some(1), "{name}");
        assert!(harness.app.held_shown().is_empty(), "{name}");
        harness.app.apply(Action::ReviewAccess);
        assert!(
            harness.has("Nothing is waiting for your approval."),
            "{name}"
        );
    }
}

#[test]
fn turn_off_puts_the_files_back_to_what_was_approved() {
    for look in looks() {
        let name = look.name;
        let (mut harness, id) = changed_outside(look);
        harness.app.apply(Action::ReviewAccess);
        harness.click("Turn off");
        harness.settle();
        assert!(harness.app.dialog.is_none(), "{name}");
        assert!(
            harness.app.agents_held.is_empty(),
            "{name}: {:?}",
            harness.app.agents_held
        );
        let saved = harness.app.connections.get(&id).unwrap();
        assert_eq!(saved.agents.access, AgentAccess::Off, "{name}");
        assert!(!harness.app.settings.mcp_enabled, "{name}");
        assert_eq!(offered(&harness).unwrap_or(0), 0, "{name}");
    }
}

#[test]
fn later_leaves_it_held_and_programs_without_it() {
    let (mut harness, id) = changed_outside(Look::macos());
    harness.app.apply(Action::ReviewAccess);
    harness.click("Later");
    harness.settle();
    assert!(harness.app.dialog.is_none());
    assert!(!harness.app.held_shown().is_empty());
    let saved = harness.app.connections.get(&id).unwrap().clone();
    assert_eq!(harness.app.agents_access(&saved), AgentAccess::Off);
}

#[test]
fn settings_agents_and_the_terminal_command_open_the_review() {
    let mut harness = Harness::with_size(egui::vec2(1920.0, 2400.0));
    harness.set_look(Look::macos());
    harness.app.apply(Action::ShowSettings);
    harness
        .app
        .apply(Action::ShowSettingsPane(SettingsPane::Agents));
    harness.settle();
    harness.click("Review programmatic access");
    harness.settle();
    assert!(matches!(harness.app.dialog, Some(Dialog::AccessReview)));
    // The terminal look: `:review`, from a connected window.
    let mut harness = Harness::new();
    harness.set_look(Look::omarchy());
    harness.connect_fake();
    super::tests::type_key(&mut harness, egui::Key::Colon, ":");
    super::tests::type_text(&mut harness, "review");
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    harness.settle();
    assert!(
        matches!(harness.app.dialog, Some(Dialog::AccessReview)),
        "{:?}",
        harness.app.dialog
    );
}

/// A long connection name wraps beside its Keep, never cut; with many
/// connections held in a small window the rows scroll and the buttons
/// stay in view.
#[test]
fn a_long_name_wraps_and_the_buttons_stay_in_a_small_window() {
    use egui::accesskit::Role;
    let size = egui::vec2(820.0, 460.0);
    let long = "Bookshop reporting replica for the finance team, read by the month-end close and its auditors";
    for look in looks() {
        let name = look.name;
        let mut harness = Harness::with_size(size);
        harness.set_look(look);
        for at in 0..8 {
            let mut saved = crate::testing::fixture_connection();
            saved.id = ConnectionId(format!("held-{at}"));
            saved.name = match at {
                0 => long.into(),
                _ => format!("Bookshop {at}"),
            };
            saved.agents.access = AgentAccess::Read;
            harness.app.connections.upsert(saved);
        }
        harness.app.settings.mcp_enabled = true;
        harness.app.check_agents();
        harness.app.serve_agents();
        harness.app.apply(Action::ReviewAccess);
        let tree = harness.settle();
        let row = format!("{long} · dev · Read");
        let shown = crate::testing::bounds(&tree, &row, Role::Label)
            .unwrap_or_else(|| panic!("{name}: {:?}", crate::testing::labels(&tree)));
        let keep = tree
            .nodes
            .iter()
            .filter(|(_, node)| node.role() == Role::Button && node.label() == Some("Keep"))
            .filter_map(|(_, node)| node.bounds())
            .map(|rect| {
                egui::Rect::from_min_max(
                    egui::pos2(rect.x0 as f32, rect.y0 as f32),
                    egui::pos2(rect.x1 as f32, rect.y1 as f32),
                )
            })
            .find(|keep| keep.y_range().intersects(shown.y_range()))
            .unwrap_or_else(|| panic!("{name}: no Keep beside it"));
        assert!(shown.right() <= keep.left(), "{name}: {shown:?} {keep:?}");
        assert!(shown.height() > keep.height(), "{name}: wrapped {shown:?}");
        for button in ["Keep all", "Turn off", "Later"] {
            let rect = crate::testing::bounds(&tree, button, Role::Button).unwrap();
            assert!(rect.bottom() <= size.y, "{name}: {button} {rect:?}");
        }
    }
}
