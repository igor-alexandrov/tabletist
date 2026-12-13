//! The Explain button, its menu and its keys, in both looks.

use egui::{Key, Modifiers};
use tabletist_db::Driver;
use tabletist_db::plan::Explain;

use crate::backend::Command as Sent;
use crate::model::{Action, ConnTabId, Dialog};
use crate::testing::{Harness, last_sent, node};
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

fn shows(harness: &mut Harness, text: &str) -> bool {
    let tree = harness.settle();
    harness.painted.iter().any(|(painted, _)| painted == text)
        || node(&tree, text, egui::accesskit::Role::Button).is_some()
}

#[test]
fn the_face_names_the_mode_picked_last_and_runs_it() {
    for look in Look::ALL {
        let (mut harness, _tab) = editor(look, "SELECT 1");
        let face = |name: &str| {
            if look.terminal {
                name.to_lowercase()
            } else {
                name.to_owned()
            }
        };
        assert!(
            shows(&mut harness, &face("Explain analyze")),
            "{}",
            look.name
        );
        harness.app.explain = Explain::Estimate;
        assert!(shows(&mut harness, &face("Explain")), "{}", look.name);
        harness.click(&face("Explain"));
        harness.settle();
        assert_eq!(sent_text(&harness), "EXPLAIN SELECT 1", "{}", look.name);
    }
}

#[test]
fn there_is_no_button_off_postgres() {
    for look in Look::ALL {
        let mut harness = Harness::new();
        harness.set_look(look);
        let _tab = harness.connect_fake();
        harness.press(Key::T, Modifiers::COMMAND);
        harness.settle();
        assert!(!harness.has("Explain analyze") && !harness.has("explain analyze"));
    }
}

#[test]
fn the_menu_opens_from_its_chevron_and_picks_by_click_and_by_key() {
    for look in Look::ALL {
        let (mut harness, _tab) = editor(look, "SELECT 1");
        let said = |text: &str| {
            if look.terminal {
                text.to_lowercase()
            } else {
                text.to_owned()
            }
        };
        harness.click(&said("Explain mode"));
        harness.settle();
        assert!(
            matches!(harness.app.dialog, Some(Dialog::ExplainMenu(_))),
            "{}",
            look.name
        );
        if look.terminal {
            assert!(shows(&mut harness, "runs it · rolled back"));
            assert!(shows(&mut harness, "estimates only · nothing runs"));
            // The notes stand in one column, after names of two widths.
            let left = |text: &str| harness.painted_rect(text).unwrap().left();
            let (first, second) = (
                left("runs it · rolled back"),
                left("estimates only · nothing runs"),
            );
            assert!((first - second).abs() < 0.5, "{first} and {second}");
            // j, then enter: the second row runs.
            harness.frame(vec![egui::Event::Text("j".into())]);
            harness.press(Key::Enter, Modifiers::NONE);
        } else {
            assert!(shows(
                &mut harness,
                "Runs it, measures time and rows, rolls it back."
            ));
            assert!(shows(&mut harness, "Estimates only. Nothing runs."));
            // As the look writes ⌘E: Windows' is Ctrl+E.
            let key = if look.name == Look::macos().name {
                "⌘E"
            } else {
                "Ctrl+E"
            };
            let foot = format!("{key} runs the one with the check.");
            assert!(shows(&mut harness, &foot), "{}", look.name);
            harness.click("Explain");
        }
        harness.settle();
        assert!(harness.app.dialog.is_none(), "{}", look.name);
        assert_eq!(harness.app.explain, Explain::Estimate, "{}", look.name);
        assert_eq!(sent_text(&harness), "EXPLAIN SELECT 1", "{}", look.name);
    }
}

#[test]
fn esc_closes_the_menu_and_runs_nothing() {
    for look in Look::ALL {
        let (mut harness, tab) = editor(look, "SELECT 1");
        let id = harness.app.workspace(tab).unwrap().active_tab.unwrap();
        harness
            .app
            .apply(Action::OpenExplainMenu { tab, sql_tab: id });
        harness.settle();
        let sent = harness.app.backend.sent.len();
        harness.press(Key::Escape, Modifiers::NONE);
        harness.settle();
        assert!(harness.app.dialog.is_none(), "{}", look.name);
        assert_eq!(harness.app.backend.sent.len(), sent, "{}", look.name);
    }
}

const ANALYZE: &str = include_str!("../../crates/tabletist-db/fixtures/plans/analyze.txt");
const ESTIMATE: &str = include_str!("../../crates/tabletist-db/fixtures/plans/estimate.txt");

fn plan_rows(text: &str) -> tabletist_db::StatementOutcome {
    tabletist_db::StatementOutcome::Rows {
        columns: vec![tabletist_db::ColumnMeta {
            name: "QUERY PLAN".to_owned(),
            type_name: "text".to_owned(),
            kind: tabletist_db::ValueKind::Text,
        }],
        rows: text
            .lines()
            .map(|line| vec![tabletist_db::Value::Text(line.into())])
            .collect(),
        truncated: false,
        origins: Vec::new(),
    }
}

#[test]
fn a_run_from_the_button_is_named_by_its_mode() {
    for look in Look::ALL {
        let said = |text: &str| {
            if look.terminal {
                text.to_lowercase()
            } else {
                text.to_owned()
            }
        };
        let explain = if look.terminal {
            Modifiers::CTRL
        } else {
            Modifiers::COMMAND
        };
        let (mut harness, _tab) = editor(look, "SELECT 1");
        harness.press(Key::E, explain);
        harness.answer_sql(
            Ok(crate::testing::script_outcome(vec![plan_rows(ANALYZE)])),
            None,
        );
        // 14 ms: every fixture statement takes that long.
        assert!(
            shows(
                &mut harness,
                &said("Explain analyze · statement at line 1 · 14 ms · rolled back")
            ),
            "{}: {:?}",
            look.name,
            harness.painted
        );
        if look.terminal {
            assert!(
                shows(
                    &mut harness,
                    "ln 1:9 · explain analyze · 14 ms · rolled back"
                ),
                "{:?}",
                harness.painted
            );
        } else {
            assert!(
                shows(&mut harness, "Explain analyze · 14 ms · rolled back"),
                "{}: {:?}",
                look.name,
                harness.painted
            );
            assert!(shows(&mut harness, "Read-only"), "{}", look.name);
        }
        harness.app.explain = Explain::Estimate;
        harness.press(Key::E, explain);
        harness.answer_sql(
            Ok(crate::testing::script_outcome(vec![plan_rows(ESTIMATE)])),
            None,
        );
        assert!(
            shows(&mut harness, &said("Explain · statement at line 1 · 14 ms")),
            "{}: {:?}",
            look.name,
            harness.painted
        );
    }
}

#[test]
fn a_write_explained_before_the_ask_shows_postgres_words_and_no_card() {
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
    harness.app.apply(Action::SetSqlMode {
        tab,
        sql_tab: id,
        mode: crate::model::RunMode::ReadWrite,
    });
    harness.press(Key::E, Modifiers::COMMAND);
    harness.answer_sql(
        Ok(crate::testing::script_outcome(vec![
            crate::testing::refused_write(),
        ])),
        None,
    );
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
fn the_terminal_mode_line_says_menu_while_the_menu_is_open() {
    let (mut harness, tab) = editor(Look::omarchy(), "SELECT 1");
    let id = harness.app.workspace(tab).unwrap().active_tab.unwrap();
    harness
        .app
        .apply(Action::OpenExplainMenu { tab, sql_tab: id });
    assert!(shows(&mut harness, "MENU"), "{:?}", harness.painted);
    assert!(shows(&mut harness, "j/k move"), "{:?}", harness.painted);
}

#[test]
fn an_explains_error_is_placed_in_the_editors_statement() {
    // "EXPLAIN (ANALYZE, BUFFERS) " is 27 characters: PostgreSQL's 35 is
    // column 8 of the statement as the editor holds it.
    let failed = tabletist_db::StatementOutcome::Error {
        error: tabletist_db::Error::Query {
            code: Some("42703".into()),
            message: "column \"nope\" does not exist".into(),
            detail: None,
            hint: None,
            named: Box::default(),
        },
        position: Some(35),
    };
    for look in Look::ALL {
        let (mut harness, _tab) = editor(look, "SELECT nope");
        let explain = if look.terminal {
            Modifiers::CTRL
        } else {
            Modifiers::COMMAND
        };
        harness.press(Key::E, explain);
        harness.answer_sql(
            Ok(crate::testing::script_outcome(vec![failed.clone()])),
            None,
        );
        let tree = harness.settle();
        let labels = crate::testing::labels(&tree);
        assert!(
            labels
                .iter()
                .any(|label| label.starts_with("Line 1, col 8: column")),
            "{}: {labels:?}",
            look.name
        );
    }
}
