//! ClickHouse in the window, headless: its dialect has a name, and nothing
//! that writes or runs SQL is offered for it.

use egui::{Key, Modifiers};
use tabletist_db::Driver;

use crate::backend::Command;
use crate::connections::PasswordMode;
use crate::model::{Action, Dialog};
use crate::testing::Harness;

#[test]
fn sql_is_not_offered_on_clickhouse_though_it_has_a_dialect() {
    let mut harness = Harness::new();
    let tab = harness.connect_fake();
    assert!(harness.app.has_sql(tab));
    // No session of it opens yet, so a window is made one by hand.
    let workspace = harness.app.workspace_mut(tab).unwrap();
    workspace.driver = Driver::ClickHouse;
    assert!(workspace.driver.dialect().is_some());
    let tabs = workspace.tabs.len();
    assert!(!harness.app.has_sql(tab));
    assert!(harness.app.workspace(tab).unwrap().sql_writes().is_err());
    for action in [Action::NewSqlTab(tab), Action::ShowHistory(tab)] {
        harness.app.apply(action);
    }
    harness.press(Key::T, Modifiers::COMMAND);
    assert_eq!(harness.app.workspace(tab).unwrap().tabs.len(), tabs);
}

/// After it connects nothing is asked: no version, no zone, no tree.
#[test]
fn nothing_is_listed_on_clickhouse_after_it_connects() {
    let mut harness = Harness::new();
    let tab = harness.connect_fake();
    harness.app.workspace_mut(tab).unwrap().driver = Driver::ClickHouse;
    let sent = harness.app.backend.sent.len();
    harness.app.after_connect(tab);
    assert_eq!(harness.app.backend.sent.len(), sent);
}

/// A connection the file holds is refused on Connect before its password
/// is read from the keyring or asked for.
#[test]
fn connecting_to_clickhouse_reads_and_asks_for_no_password() {
    for password in [PasswordMode::Keyring, PasswordMode::Ask] {
        let mut harness = Harness::new();
        let (spec, _) =
            tabletist_db::ConnectSpec::from_url("clickhouse://reader@ch.example.com").unwrap();
        let mut saved = crate::fixtures::fixture_connection();
        saved.spec = spec;
        saved.password = password;
        let conn = saved.id.clone();
        harness.app.connections.upsert(saved);
        let tab = harness.app.active_tab_id();
        harness.app.apply(Action::Connect { tab, conn });
        assert!(harness.app.dialog.is_none(), "{password:?}");
        let sent = &harness.app.backend.sent;
        assert!(
            !sent
                .iter()
                .any(|command| matches!(command, Command::LoadSecret { .. })),
            "{password:?}"
        );
        // The backend's connect is what refuses it.
        assert!(
            matches!(sent.last(), Some(Command::Connect { .. })),
            "{password:?}"
        );
    }
}

/// The dialog has no fields for one yet, so its URL changes nothing there.
#[test]
fn a_clickhouse_url_leaves_the_dialog_as_it_was() {
    let mut harness = Harness::new();
    harness.app.apply(Action::NewConnection);
    let Some(Dialog::Connection(form)) = &mut harness.app.dialog else {
        panic!("the connection dialog is not open");
    };
    let before = (form.driver, form.host.clone(), form.port.clone());
    form.url_mode = true;
    form.url = "clickhouse://reader:PRIVATE@ch.example.com/bookshop".into();
    harness.app.apply(Action::ApplyUrl);
    let Some(Dialog::Connection(form)) = &harness.app.dialog else {
        panic!("the connection dialog closed");
    };
    let said = form.message.as_deref().unwrap();
    assert!(said.contains("cannot be opened yet") && !said.contains("PRIVATE"));
    assert_eq!((form.driver, form.host.clone(), form.port.clone()), before);
    assert!(form.url_mode && form.password.is_empty());
}
