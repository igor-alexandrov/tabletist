//! The Explain button, its menu and its keys, in both looks.

use egui::{Key, Modifiers};
use tabletist_db::Driver;
use tabletist_db::plan::Explain;

use crate::backend::Command as Sent;
use crate::model::{ConnTabId, Dialog};
use crate::testing::{Harness, last_sent};
use crate::theme::Look;

/// A SQL editor on PostgreSQL in `look` with `text` typed, the script
/// holding the keyboard.
pub(crate) fn editor(look: Look, text: &str) -> (Harness, ConnTabId) {
    let mut harness = Harness::new();
    harness.set_look(look);
    let tab = harness.connect_fake();
    harness.app.workspace_mut(tab).unwrap().driver = Driver::Postgres;
    harness.press(Key::T, Modifiers::COMMAND);
    harness.frame(vec![egui::Event::Paste(text.into())]);
    harness.settle();
    (harness, tab)
}

/// The text of the newest run's one statement.
pub(crate) fn sent_text(harness: &Harness) -> String {
    match last_sent(&harness.app) {
        Sent::RunSql { statements, .. } => statements[0].text.clone(),
        other => panic!("expected RunSql, got {other:?}"),
    }
}

#[test]
fn the_explain_keys_run_it_and_open_the_menu() {
    // macOS: ⌘E the mode picked last, ⌥⌘E Explain analyze.
    let (mut harness, _tab) = editor(Look::macos(), "SELECT 1");
    harness.app.explain = Explain::Estimate;
    harness.press(Key::E, Modifiers::COMMAND);
    assert_eq!(sent_text(&harness), "EXPLAIN SELECT 1");
    harness.answer_sql(Ok(crate::testing::script_outcome(vec![])), None);
    harness.press(Key::E, Modifiers::COMMAND | Modifiers::ALT);
    assert_eq!(sent_text(&harness), "EXPLAIN (ANALYZE, BUFFERS) SELECT 1");
    // Omarchy: ctrl+e, and ctrl+shift+e opens the menu.
    let (mut harness, _tab) = editor(Look::omarchy(), "SELECT 1");
    harness.press(Key::E, Modifiers::CTRL);
    assert_eq!(sent_text(&harness), "EXPLAIN (ANALYZE, BUFFERS) SELECT 1");
    harness.answer_sql(Ok(crate::testing::script_outcome(vec![])), None);
    harness.press(Key::E, Modifiers::CTRL | Modifiers::SHIFT);
    harness.settle();
    assert!(matches!(harness.app.dialog, Some(Dialog::ExplainMenu(_))));
}
