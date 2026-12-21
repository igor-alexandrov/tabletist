//! The question before Explain analyze runs a statement that writes, in
//! both looks.

use egui::{Key, Modifiers};
use tabletist_db::{Driver, ScriptMode};

use crate::backend::Command as Sent;
use crate::model::Dialog;
use crate::testing::{Harness, bounds, node};
use crate::theme::Look;

/// An editor in `look` whose Explain analyze of an UPDATE was refused as
/// a write: the question is up. `read_only` opens the session read-only.
fn asked(look: Look, read_only: bool) -> Harness {
    asked_on(look, read_only, None)
}

/// As [`asked`], on PostgreSQL or, with a `mysql` version, on MySQL or
/// MariaDB, as the version says.
fn asked_on(look: Look, read_only: bool, mysql: Option<&str>) -> Harness {
    let mut harness = Harness::new();
    harness.set_look(look);
    let tab = harness.connect_fake_as(read_only);
    let workspace = harness.app.workspace_mut(tab).unwrap();
    match mysql {
        Some(version) => {
            workspace.driver = Driver::MySql;
            workspace.server_version.value = Some(version.into());
        }
        None => workspace.driver = Driver::Postgres,
    }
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

/// The one run sent since `from`, its statement's text and its mode.
/// Fails where none was sent, or more than one.
fn sent_since(harness: &Harness, from: usize) -> (String, ScriptMode) {
    let runs: Vec<(String, ScriptMode)> = harness.app.backend.sent[from..]
        .iter()
        .filter_map(|sent| match sent {
            Sent::RunSql {
                statements, mode, ..
            } => Some((statements[0].text.clone(), *mode)),
            _ => None,
        })
        .collect();
    match runs.as_slice() {
        [one] => one.clone(),
        many => panic!("expected one run, got {many:?}"),
    }
}

/// What each answer sends.
const ROLLED_BACK: &str = "EXPLAIN (ANALYZE, BUFFERS) UPDATE users SET name = 'x'";
const ESTIMATE: &str = "EXPLAIN UPDATE users SET name = 'x'";

/// Answers the question in `harness` with `answer`, and returns the one
/// run that sends.
fn answered(harness: &mut Harness, answer: impl FnOnce(&mut Harness)) -> (String, ScriptMode) {
    let from = harness.app.backend.sent.len();
    answer(harness);
    harness.settle();
    assert!(harness.app.dialog.is_none(), "{:?}", harness.app.dialog);
    sent_since(harness, from)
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
    let rolled_back = (ROLLED_BACK.to_owned(), ScriptMode::WriteRolledBack);
    let estimate = (ESTIMATE.to_owned(), ScriptMode::ReadOnly);
    let enter = |harness: &mut Harness| harness.press(Key::Enter, Modifiers::NONE);
    // macOS: the buttons, and Enter the primary one's, Run and roll back.
    let mut harness = asked(Look::macos(), false);
    let got = answered(&mut harness, |harness| harness.click("Run and roll back"));
    assert_eq!(got, rolled_back);
    let mut harness = asked(Look::macos(), false);
    let got = answered(&mut harness, |harness| {
        harness.click("Explain without running");
    });
    assert_eq!(got, estimate);
    let mut harness = asked(Look::macos(), false);
    assert_eq!(answered(&mut harness, enter), rolled_back);
    // Omarchy: enter, e, and each hint is its button.
    let mut harness = asked(Look::omarchy(), false);
    assert_eq!(answered(&mut harness, enter), rolled_back);
    let mut harness = asked(Look::omarchy(), false);
    let got = answered(&mut harness, |harness| {
        harness.frame(vec![egui::Event::Text("e".into())]);
    });
    assert_eq!(got, estimate);
    let mut harness = asked(Look::omarchy(), false);
    let got = answered(&mut harness, |harness| {
        harness.click("Explain without running");
    });
    assert_eq!(got, estimate);
    let mut harness = asked(Look::omarchy(), false);
    let got = answered(&mut harness, |harness| harness.click("Run and roll back"));
    assert_eq!(got, rolled_back);
    // Esc cancels in every look, and so does a click on Cancel: nothing
    // is sent.
    for look in Look::ALL {
        for cancel in [
            (|harness: &mut Harness| harness.press(Key::Escape, Modifiers::NONE))
                as fn(&mut Harness),
            |harness: &mut Harness| harness.click("Cancel"),
        ] {
            let mut harness = asked(look, false);
            let sent = harness.app.backend.sent.len();
            cancel(&mut harness);
            harness.settle();
            assert!(harness.app.dialog.is_none(), "{}", look.name);
            assert_eq!(harness.app.backend.sent.len(), sent, "{}", look.name);
        }
    }
}

#[test]
fn enter_answers_as_the_answer_that_has_the_keyboard() {
    // Tab to Cancel, then Enter: it cancels, in every look, and never
    // runs the write.
    for look in Look::ALL {
        let mut harness = asked(look, false);
        let mut on_cancel = false;
        for _ in 0..8 {
            harness.press(Key::Tab, Modifiers::NONE);
            let tree = harness.settle();
            let cancel = node(&tree, "Cancel", egui::accesskit::Role::Button);
            if cancel.is_some() && tree.focus == cancel.unwrap() {
                on_cancel = true;
                break;
            }
        }
        assert!(on_cancel, "{}: Tab never reached Cancel", look.name);
        let sent = harness.app.backend.sent.len();
        harness.press(Key::Enter, Modifiers::NONE);
        harness.settle();
        assert!(harness.app.dialog.is_none(), "{}", look.name);
        assert_eq!(harness.app.backend.sent.len(), sent, "{}", look.name);
    }
}

#[test]
fn a_long_statement_scrolls_and_leaves_the_answers_on_screen() {
    let long: String = (1..=80).map(|n| format!("  SET c{n} = {n},\n")).collect();
    let text = format!("UPDATE users\n{long}  name = 'x'");
    for look in Look::ALL {
        let mut harness = Harness::new();
        harness.set_look(look);
        let tab = harness.connect_fake_as(false);
        harness.app.workspace_mut(tab).unwrap().driver = Driver::Postgres;
        harness.press(Key::T, Modifiers::COMMAND);
        harness.frame(vec![egui::Event::Paste(text.clone())]);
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
        let tree = harness.settle();
        let cancel = bounds(&tree, "Cancel", egui::accesskit::Role::Button)
            .unwrap_or_else(|| panic!("{}: no Cancel", look.name));
        // The harness's window is 800 high, in points.
        assert!(cancel.bottom() <= 800.0, "{}: {cancel:?}", look.name);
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
        let got = answered(&mut harness, |harness| {
            harness.press(Key::Enter, Modifiers::NONE);
        });
        assert_eq!(got, (ESTIMATE.to_owned(), ScriptMode::ReadOnly), "{name}");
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

#[test]
fn mysql_s_question_offers_only_the_estimates() {
    for look in Look::ALL {
        let mut harness = asked_on(look, false, Some("MySQL 8.4.3"));
        let name = look.name;
        assert!(
            shows(&mut harness, &said(&look, "Explain it without running it?")),
            "{name}: {:?}",
            harness.painted
        );
        assert!(!harness.has("Run and roll back"), "{name}");
        if look.terminal {
            assert!(shows(
                &mut harness,
                "a rollback on mysql does not undo: myisam and other tables without transactions · auto_increment values it takes"
            ));
            assert!(shows(&mut harness, "enter explain without running"));
            assert!(!shows(&mut harness, "e explain without running"), "{name}");
        } else {
            assert!(shows(&mut harness, "A rollback on MySQL does not undo:"));
            assert!(shows(&mut harness, "AUTO_INCREMENT values it takes."));
        }
        // Enter shows MySQL's estimates; nothing is written.
        let got = answered(&mut harness, |harness| {
            harness.press(Key::Enter, Modifiers::NONE);
        });
        assert_eq!(
            got,
            (
                "EXPLAIN FORMAT=TREE UPDATE users SET name = 'x'".to_owned(),
                ScriptMode::ReadOnly
            ),
            "{name}"
        );
    }
}

#[test]
fn mysql_s_read_only_question_names_mysql() {
    for look in Look::ALL {
        let mut harness = asked_on(look, true, Some("MySQL 8.4.3"));
        let name = look.name;
        assert!(
            shows(&mut harness, &said(&look, "This connection is read-only")),
            "{name}"
        );
        assert!(
            shows(
                &mut harness,
                &said(
                    &look,
                    "MySQL refused this statement in a read-only transaction, so it writes. Explain analyze can't run it here."
                )
            ),
            "{name}: {:?}",
            harness.painted
        );
    }
}

#[test]
fn mariadb_s_question_offers_only_the_estimates() {
    for look in Look::ALL {
        let mut harness = asked_on(look, false, Some("MariaDB 11.4.2"));
        let name = look.name;
        assert!(
            shows(&mut harness, &said(&look, "Explain it without running it?")),
            "{name}: {:?}",
            harness.painted
        );
        assert!(
            shows(
                &mut harness,
                &said(
                    &look,
                    "MariaDB refused it in a read-only transaction, so it writes. Explain analyze won't run it: on MariaDB a rollback does not undo every write."
                )
            ),
            "{name}"
        );
        assert!(!harness.has("Run and roll back"), "{name}");
        if look.terminal {
            assert!(shows(
                &mut harness,
                "a rollback on mariadb does not undo: myisam, aria and other tables without transactions · auto_increment values it takes"
            ));
        } else {
            assert!(shows(&mut harness, "A rollback on MariaDB does not undo:"));
            assert!(shows(
                &mut harness,
                "Changes to MyISAM, Aria and other tables without transactions."
            ));
        }
        // Enter shows MariaDB's estimates; nothing is written.
        let got = answered(&mut harness, |harness| {
            harness.press(Key::Enter, Modifiers::NONE);
        });
        assert_eq!(
            got,
            (
                "EXPLAIN FORMAT=JSON UPDATE users SET name = 'x'".to_owned(),
                ScriptMode::ReadOnly
            ),
            "{name}"
        );
    }
}

#[test]
fn mariadb_s_read_only_question_names_mariadb() {
    for look in Look::ALL {
        let mut harness = asked_on(look, true, Some("MariaDB 11.4.2"));
        let name = look.name;
        assert!(
            shows(
                &mut harness,
                &said(
                    &look,
                    "MariaDB refused this statement in a read-only transaction, so it writes. Explain analyze can't run it here."
                )
            ),
            "{name}: {:?}",
            harness.painted
        );
    }
}
