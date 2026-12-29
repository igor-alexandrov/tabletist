//! ClickHouse in the window, headless: its dialect has a name, and nothing
//! that writes or runs SQL is offered for it.

use egui::{Key, Modifiers};
use tabletist_db::Driver;

use crate::model::Action;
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
