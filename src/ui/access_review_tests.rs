//! Review programmatic access, through AccessKit: what the files give
//! programs beyond what this computer approved is named and held, Keep
//! serves it, Turn off puts it back, and Settings › Agents & CLI opens it. In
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
pub(super) fn changed_outside(look: Look) -> (Harness, ConnectionId) {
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
            harness.has(&look.label("Tabletist's files give programs more than this computer approved. Until you keep it, programs get none of it.")),
            "{name}"
        );
        assert!(
            harness.has(&look.label("Programmatic access is turned on.")),
            "{name}"
        );
        assert!(
            harness.has(&format!("Bookshop · dev · {}", look.label("Read"))),
            "{name}"
        );
        assert!(harness.has("500 rows, 10 s"), "{name}");
        assert!(
            harness.has(&look.label("Review programmatic access")),
            "{name}"
        );
        for button in ["Keep", "Keep all", "Turn off", "Later"] {
            assert!(
                harness.painted_rect(&look.label(button)).is_some(),
                "{name}: {button}"
            );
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
            harness.has(&look.label("Nothing is waiting for your approval.")),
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
    // Turned on outside the app: it waits for the person.
    harness.app.settings.mcp_enabled = true;
    harness.app.check_agents();
    harness.app.apply(Action::ShowSettings);
    harness
        .app
        .apply(Action::ShowSettingsPane(SettingsPane::Agents));
    harness.settle();
    assert!(harness.has("1 change is waiting for your approval"));
    harness.click("Review");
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
        let row = format!("{long} · dev · {}", look.label("Read"));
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

/// A Postgres connection reached through SSH.
fn tunnelled() -> crate::connections::SavedConnection {
    let mut saved = crate::testing::fixture_connection();
    saved.spec = tabletist_db::ConnectSpec {
        driver: tabletist_db::Driver::Postgres,
        host: "db.internal".into(),
        port: 5432,
        user: "reader".into(),
        database: "bookshop".into(),
        ssh: Some(tabletist_db::SshSpec {
            host: "bastion.example.com".into(),
            port: Some(22),
            user: "deploy".into(),
            auth: tabletist_db::SshAuth::KeyFile {
                path: "/home/me/.ssh/id_shop".into(),
            },
        }),
        ..tabletist_db::ConnectSpec::default()
    };
    saved
}

#[test]
fn channel_binding_changes_are_visible_in_the_access_review() {
    use crate::connections::target::target;
    use crate::ui::access_review::{reaches, target_words};
    let locale = crate::i18n::Locale::English;
    let mut saved = tunnelled();
    assert!(!reaches(locale, &saved).contains("Channel binding"));
    saved.spec.channel_binding = tabletist_db::ChannelBinding::Require;
    let target = target(&saved, &[]).unwrap();
    for words in [reaches(locale, &saved), target_words(locale, &target)] {
        assert!(words.contains("Channel binding: require"));
    }
}

#[test]
fn an_ssh_route_that_changed_but_its_host_reads_otherwise_in_the_review() {
    use crate::connections::target::target;
    use crate::ui::access_review::target_words;
    let locale = crate::i18n::Locale::English;
    let words = |saved: &crate::connections::SavedConnection| {
        target_words(locale, &target(saved, &[]).unwrap())
    };
    let approved = tunnelled();
    let shown = words(&approved);
    assert!(shown.contains("deploy@bastion.example.com:22"), "{shown}");
    assert!(shown.contains("/home/me/.ssh/id_shop"), "{shown}");
    let changes: [fn(&mut tabletist_db::SshSpec); 4] = [
        |ssh| ssh.port = Some(2222),
        |ssh| ssh.user = "root".into(),
        |ssh| {
            ssh.auth = tabletist_db::SshAuth::KeyFile {
                path: "/home/me/.ssh/other".into(),
            }
        },
        |ssh| ssh.auth = tabletist_db::SshAuth::Agent,
    ];
    for change in changes {
        let mut moved = approved.clone();
        change(moved.spec.ssh.as_mut().unwrap());
        assert_ne!(target(&moved, &[]), target(&approved, &[]));
        assert_ne!(words(&moved), shown, "the review must show what changed");
    }
    // Where the passphrase comes from, too; never the secret itself.
    let mut asked = approved.clone();
    asked.ssh_secret = crate::connections::PasswordMode::Ask;
    assert_ne!(words(&asked), shown);
}

#[test]
fn a_sqlite_file_named_by_a_relative_path_is_held_and_says_why() {
    let mut saved = crate::testing::fixture_connection();
    saved.spec = tabletist_db::ConnectSpec::sqlite("shop.db");
    saved.agents.access = AgentAccess::Read;
    let held = [crate::agents_shown::Raised::Access {
        id: saved.id.clone(),
        to: AgentAccess::Read,
    }];
    let rows = crate::ui::access_review::rows(
        &held,
        std::slice::from_ref(&saved),
        &crate::approvals::Record::empty(),
        crate::i18n::Locale::English,
    );
    assert!(rows[0].reaches.contains("shop.db"), "{}", rows[0].reaches);
    assert!(
        rows[0].reaches.contains("relative path"),
        "{}",
        rows[0].reaches
    );
    // Keep gives it nothing: no target, no grant.
    let mut harness = Harness::new();
    harness.app.connections.upsert(saved.clone());
    harness.app.settings.mcp_enabled = true;
    harness.app.check_agents();
    assert!(harness.app.grants_for(&held).is_empty());
}

/// Both the connection's words and its target's name the engine as people
/// write it, never as the code spells it: `SQLite`, `PostgreSQL`.
#[test]
fn the_review_names_the_engine_as_people_write_it() {
    use crate::connections::target::target;
    use crate::ui::access_review::{reaches, target_words};
    let locale = crate::i18n::Locale::English;
    let mut sqlite = crate::testing::fixture_connection();
    sqlite.spec = tabletist_db::ConnectSpec::sqlite("/data/shop.db");
    for (saved, name) in [(sqlite, "SQLite"), (tunnelled(), "PostgreSQL")] {
        let found = target(&saved, &[]).unwrap();
        for words in [reaches(locale, &saved), target_words(locale, &found)] {
            assert!(words.starts_with(&format!("{name} · ")), "{words}");
        }
    }
    // One this version does not know is shown as the record writes it.
    let mut unknown = target(&tunnelled(), &[]).unwrap();
    unknown.driver = serde_json::json!("oracle");
    assert!(target_words(locale, &unknown).starts_with("oracle · "));
}
