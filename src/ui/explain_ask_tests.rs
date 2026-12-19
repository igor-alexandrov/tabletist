//! The question before Explain analyze runs a statement that writes, in
//! both looks.

use egui::{Key, Modifiers};
use tabletist_db::{Driver, ScriptMode};

use crate::backend::Command as Sent;
use crate::model::Dialog;
use crate::testing::{Harness, last_sent};
use crate::theme::Look;

/// An editor in `look` whose Explain analyze of an UPDATE was refused as
/// a write: the question is up. `read_only` opens the session read-only.
fn asked(look: Look, read_only: bool) -> Harness {
    let mut harness = Harness::new();
    harness.set_look(look);
    let tab = harness.connect_fake_as(read_only);
    harness.app.workspace_mut(tab).unwrap().driver = Driver::Postgres;
    harness.press(Key::T, Modifiers::COMMAND);
    harness.frame(vec![egui::Event::Paste(
        "UPDATE users SET name = 'x'".into(),
    )]);
    harness.settle();
    let explain = if look.terminal {
        Modifiers::CTRL
    } else {
        Modifiers::COMMAND
    };
    harness.press(Key::E, explain);
    harness.answer_sql(
        Ok(crate::testing::script_outcome(vec![
            crate::testing::refused_write(),
        ])),
        None,
    );
    harness.settle();
    assert!(
        matches!(harness.app.dialog, Some(Dialog::ExplainWrite(_))),
        "{}: {:?}",
        look.name,
        harness.app.dialog
    );
    harness
}

/// Whether `text` is painted, or names a node.
fn shows(harness: &mut Harness, text: &str) -> bool {
    harness.settle();
    harness.painted.iter().any(|(painted, _)| painted == text) || harness.has(text)
}

fn sent_mode(harness: &Harness) -> ScriptMode {
    match last_sent(&harness.app) {
        Sent::RunSql { mode, .. } => *mode,
        other => panic!("expected RunSql, got {other:?}"),
    }
}

/// `text` as `look` writes our own words.
fn said(look: &Look, text: &str) -> String {
    if look.terminal {
        text.to_lowercase()
    } else {
        text.to_owned()
    }
}

#[test]
fn the_question_says_what_a_rollback_does_not_undo() {
    for look in Look::ALL {
        let mut harness = asked(look, false);
        let name = look.name;
        assert!(
            shows(
                &mut harness,
                &said(&look, "Run this statement to measure it?")
            ),
            "{name}: {:?}",
            harness.painted
        );
        assert!(shows(&mut harness, "UPDATE users SET name = 'x'"), "{name}");
        if look.terminal {
            assert!(shows(
                &mut harness,
                "a rollback does not undo: sequences it advances · what its triggers do outside the database · row locks while it runs"
            ));
            assert!(shows(&mut harness, "ASK"), "{:?}", harness.painted);
            assert!(shows(&mut harness, "enter run and roll back"));
            assert!(shows(&mut harness, "e explain without running"));
            assert!(shows(&mut harness, "esc cancel"));
            assert!(
                harness
                    .painted
                    .iter()
                    .any(|(painted, _)| painted.ends_with("explain analyze · asking")),
                "{:?}",
                harness.painted
            );
        } else {
            for line in [
                "Sequences it advances stay advanced.",
                "What its triggers do outside the database stays done.",
                "The rows it changes stay locked while it runs.",
            ] {
                assert!(shows(&mut harness, line), "{name}: {line}");
            }
            assert!(shows(&mut harness, "Explain analyze · asking"), "{name}");
            assert!(shows(&mut harness, "Read-only"), "{name}");
        }
        assert!(
            shows(
                &mut harness,
                &said(
                    &look,
                    "Explain analyze · statement at line 1 · waiting for your answer"
                )
            ),
            "{name}: {:?}",
            harness.painted
        );
        assert!(
            shows(&mut harness, &said(&look, "Nothing has run yet.")),
            "{name}"
        );
    }
}

#[test]
fn each_answer_does_what_it_says_by_click_and_by_key() {
    // macOS: the buttons.
    let mut harness = asked(Look::macos(), false);
    harness.click("Run and roll back");
    harness.settle();
    assert_eq!(sent_mode(&harness), ScriptMode::WriteRolledBack);
    assert!(harness.app.dialog.is_none());
    let mut harness = asked(Look::macos(), false);
    harness.click("Explain without running");
    harness.settle();
    assert_eq!(sent_mode(&harness), ScriptMode::ReadOnly);
    // Enter is the primary button's, Run and roll back.
    let mut harness = asked(Look::macos(), false);
    harness.press(Key::Enter, Modifiers::NONE);
    harness.settle();
    assert_eq!(sent_mode(&harness), ScriptMode::WriteRolledBack);
    // Omarchy: enter, e, and each hint is its button.
    let mut harness = asked(Look::omarchy(), false);
    harness.press(Key::Enter, Modifiers::NONE);
    harness.settle();
    assert_eq!(sent_mode(&harness), ScriptMode::WriteRolledBack);
    let mut harness = asked(Look::omarchy(), false);
    harness.frame(vec![egui::Event::Text("e".into())]);
    harness.settle();
    assert_eq!(sent_mode(&harness), ScriptMode::ReadOnly);
    let mut harness = asked(Look::omarchy(), false);
    harness.click("Explain without running");
    harness.settle();
    assert_eq!(sent_mode(&harness), ScriptMode::ReadOnly);
    // Esc cancels in every look, and nothing is sent.
    for look in Look::ALL {
        let mut harness = asked(look, false);
        let sent = harness.app.backend.sent.len();
        harness.press(Key::Escape, Modifiers::NONE);
        harness.settle();
        assert!(harness.app.dialog.is_none(), "{}", look.name);
        assert_eq!(harness.app.backend.sent.len(), sent, "{}", look.name);
    }
}

#[test]
fn a_read_only_connection_is_offered_only_the_estimates() {
    for look in Look::ALL {
        let mut harness = asked(look, true);
        let name = look.name;
        assert!(
            shows(&mut harness, &said(&look, "This connection is read-only")),
            "{name}: {:?}",
            harness.painted
        );
        assert!(!harness.has("Run and roll back"), "{name}");
        if look.terminal {
            assert!(shows(&mut harness, "enter explain without running"));
        }
        // Two hints of one answer are one button: egui would flag the
        // second as a widget drawn twice.
        assert!(
            !harness
                .painted
                .iter()
                .any(|(painted, _)| painted.contains("widget ID")),
            "{name}: {:?}",
            harness.painted
        );
        // Enter is Explain without running here.
        harness.press(Key::Enter, Modifiers::NONE);
        harness.settle();
        assert!(harness.app.dialog.is_none(), "{name}");
        assert_eq!(sent_mode(&harness), ScriptMode::ReadOnly, "{name}");
    }
}

#[test]
fn a_refusal_while_another_dialog_is_open_shows_postgres_words_and_no_card() {
    // On a connection that writes, in a Read-write tab: the card would
    // offer to run it again to write, which would commit the UPDATE.
    let mut harness = Harness::new();
    harness.set_look(Look::macos());
    let tab = harness.connect_fake_as(false);
    harness.app.workspace_mut(tab).unwrap().driver = Driver::Postgres;
    harness.press(Key::T, Modifiers::COMMAND);
    harness.frame(vec![egui::Event::Paste(
        "UPDATE users SET name = 'x'".into(),
    )]);
    harness.settle();
    let id = harness.app.workspace(tab).unwrap().active_tab.unwrap();
    harness.app.apply(crate::model::Action::SetSqlMode {
        tab,
        sql_tab: id,
        mode: crate::model::RunMode::ReadWrite,
    });
    harness.press(Key::E, Modifiers::COMMAND);
    harness.app.dialog = Some(Dialog::About);
    harness.answer_sql(
        Ok(crate::testing::script_outcome(vec![
            crate::testing::refused_write(),
        ])),
        None,
    );
    assert!(matches!(harness.app.dialog, Some(Dialog::About)));
    harness.app.dialog = None;
    // PostgreSQL's words are in Messages.
    assert!(shows(
        &mut harness,
        "cannot execute UPDATE in a read-only transaction"
    ));
    for offer in [
        "Run in a read-write transaction",
        "Allow writes in this tab",
        "Edit connection",
    ] {
        assert!(!harness.has(offer), "{offer}");
    }
}
