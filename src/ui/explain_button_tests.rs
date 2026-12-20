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
    editor_on(Driver::Postgres, look, text)
}

/// [`editor`] on `driver`.
fn editor_on(driver: Driver, look: Look, text: &str) -> (Harness, ConnTabId) {
    let mut harness = Harness::new();
    harness.set_look(look);
    let tab = harness.connect_fake();
    harness.app.workspace_mut(tab).unwrap().driver = driver;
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
fn a_toolbar_too_narrow_for_any_shape_leaves_the_button_out() {
    // Narrower than the last shape the toolbar tries, the one without
    // the button: the button stays out rather than spill past the bar.
    for look in Look::ALL {
        let mut harness = Harness::with_size(egui::vec2(240.0, 600.0));
        harness.set_look(look);
        let _tab = harness.connect_fake();
        harness.press(Key::T, Modifiers::COMMAND);
        harness.settle();
        assert!(
            !harness.has("Explain") && !harness.has("explain"),
            "{}",
            look.name
        );
    }
}

#[test]
fn there_is_no_button_on_mysql() {
    for look in Look::ALL {
        let (mut harness, _tab) = editor_on(Driver::MySql, look, "SELECT 1");
        harness.settle();
        for face in ["Explain analyze", "Explain"] {
            assert!(!harness.has(face) && !harness.has(&face.to_lowercase()));
        }
        // Its keys send nothing either.
        let explain = if look.terminal {
            Modifiers::CTRL
        } else {
            Modifiers::COMMAND
        };
        harness.press(Key::E, explain);
        assert_eq!(runs(&harness), 0, "{}", look.name);
    }
}

#[test]
fn sqlite_s_button_has_one_mode_and_asks_for_the_query_plan() {
    for look in Look::ALL {
        let (mut harness, _tab) = editor_on(Driver::Sqlite, look, "SELECT 1");
        // Whatever PostgreSQL's menu picked last, the face is Explain.
        harness.app.explain = Explain::Analyze;
        let face = if look.terminal { "explain" } else { "Explain" };
        assert!(shows(&mut harness, face), "{}", look.name);
        assert!(
            !harness.has(&look.label("Explain analyze")),
            "{}",
            look.name
        );
        assert!(
            !harness.has(&look.label("Explain mode")),
            "no ▾ in {}",
            look.name
        );
        harness.click(face);
        harness.settle();
        assert_eq!(
            sent_text(&harness),
            "EXPLAIN QUERY PLAN SELECT 1",
            "{}",
            look.name
        );
        // A plan of SQLite's steps comes back, and Results says the run
        // was the button's Explain.
        harness.answer_sql(
            Ok(crate::testing::script_outcome(vec![
                crate::ui::plan_view_tests::sqlite_steps(),
            ])),
            None,
        );
        let said = look.label("Explain · statement at line 1 · 14 ms");
        assert!(
            shows(&mut harness, &said),
            "{}: {:?}",
            look.name,
            harness.painted
        );
        assert!(shows(&mut harness, &look.label("Steps")), "{}", look.name);
    }
}

#[test]
fn sqlite_s_keys_explain_and_say_there_is_no_explain_analyze() {
    // macOS: ⌘E explains, ⌥⌘E sends nothing and says why.
    let (mut harness, _tab) = editor_on(Driver::Sqlite, Look::macos(), "SELECT 1");
    harness.app.explain = Explain::Analyze;
    harness.press(Key::E, Modifiers::COMMAND);
    assert_eq!(sent_text(&harness), "EXPLAIN QUERY PLAN SELECT 1");
    harness.answer_sql(Ok(crate::testing::script_outcome(vec![])), None);
    harness.press(Key::E, Modifiers::COMMAND | Modifiers::ALT);
    assert_eq!(runs(&harness), 1);
    assert_eq!(
        crate::ui::toast::said(&harness.ctx).as_deref(),
        Some("SQLite has no Explain analyze")
    );
    // Omarchy: ctrl+e explains, and ctrl+shift+e opens no menu.
    let (mut harness, _tab) = editor_on(Driver::Sqlite, Look::omarchy(), "SELECT 1");
    harness.press(Key::E, Modifiers::CTRL);
    assert_eq!(sent_text(&harness), "EXPLAIN QUERY PLAN SELECT 1");
    harness.answer_sql(Ok(crate::testing::script_outcome(vec![])), None);
    harness.press(Key::E, Modifiers::CTRL | Modifiers::SHIFT);
    harness.settle();
    assert!(harness.app.dialog.is_none());
    assert_eq!(runs(&harness), 1);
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
fn the_mode_line_lets_menu_go_with_a_menu_replaced_by_another_dialog() {
    // New connection, from the Mac's menu bar or anything else, takes the
    // dialog's place without closing the menu first.
    let (mut harness, tab) = editor(Look::omarchy(), "SELECT 1");
    let id = harness.app.workspace(tab).unwrap().active_tab.unwrap();
    harness
        .app
        .apply(Action::OpenExplainMenu { tab, sql_tab: id });
    assert!(shows(&mut harness, "MENU"));
    harness.app.dialog = None;
    assert!(!shows(&mut harness, "MENU"), "{:?}", harness.painted);
    assert!(!shows(&mut harness, "j/k move"), "{:?}", harness.painted);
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

/// Ctrl+Alt as Windows reports it, which is AltGr there too.
const CTRL_ALT: Modifiers = Modifiers {
    alt: true,
    ctrl: true,
    shift: false,
    mac_cmd: false,
    command: true,
};

/// The runs sent so far.
fn runs(harness: &Harness) -> usize {
    let sent = harness.app.backend.sent.iter();
    sent.filter(|command| matches!(command, Sent::RunSql { .. }))
        .count()
}

#[test]
fn altgr_e_types_its_character_and_explains_nothing() {
    // Windows reports AltGr as Ctrl+Alt: AltGr+E types € on German and
    // French keyboards and ę on Polish ones, as the same frame's text.
    let (mut harness, tab) = editor(Look::standard(), "SELECT 1");
    let before = runs(&harness);
    harness.frame(vec![
        crate::testing::key(Key::E, CTRL_ALT),
        egui::Event::Text("€".into()),
    ]);
    harness.frame(vec![crate::testing::release(Key::E, CTRL_ALT)]);
    harness.settle();
    assert_eq!(runs(&harness), before);
    let workspace = harness.app.workspace(tab).unwrap();
    let id = workspace.active_tab.unwrap();
    assert_eq!(workspace.sql_tab(id).unwrap().text, "SELECT 1€");
    // On a keyboard where the chord types nothing, it is Explain analyze.
    harness.press(Key::E, CTRL_ALT);
    assert_eq!(sent_text(&harness), "EXPLAIN (ANALYZE, BUFFERS) SELECT 1€");
}

#[test]
fn the_menu_picks_the_row_it_shows_after_moves_in_one_frame() {
    // k on the first row stays on it, and j then goes to the second: the
    // menu's row is the second, and Enter picks it.
    let (mut harness, tab) = editor(Look::omarchy(), "SELECT 1");
    let id = harness.app.workspace(tab).unwrap().active_tab.unwrap();
    harness
        .app
        .apply(Action::OpenExplainMenu { tab, sql_tab: id });
    harness.settle();
    harness.frame(vec![
        egui::Event::Text("k".into()),
        egui::Event::Text("j".into()),
    ]);
    harness.settle();
    assert!(matches!(
        &harness.app.dialog,
        Some(Dialog::ExplainMenu(menu)) if menu.lit == 1
    ));
    harness.press(Key::Enter, Modifiers::NONE);
    harness.settle();
    assert_eq!(harness.app.explain, Explain::Estimate);
    assert_eq!(sent_text(&harness), "EXPLAIN SELECT 1");
}

#[test]
fn the_chevron_is_disabled_with_the_face() {
    // A read-write run in flight: a new run would cancel it, and neither
    // half of the button runs anything.
    for look in Look::ALL {
        let mut harness = Harness::new();
        harness.set_look(look);
        let tab = harness.connect_fake_as(false);
        harness.app.workspace_mut(tab).unwrap().driver = Driver::Postgres;
        harness.press(Key::T, Modifiers::COMMAND);
        harness.frame(vec![egui::Event::Paste(
            "DELETE FROM users WHERE id = 1".into(),
        )]);
        harness.settle();
        let id = harness.app.workspace(tab).unwrap().active_tab.unwrap();
        harness.app.apply(Action::SetSqlMode {
            tab,
            sql_tab: id,
            mode: crate::model::RunMode::ReadWrite,
        });
        harness.app.apply(Action::RunSql {
            tab,
            sql_tab: id,
            all: false,
        });
        let before = runs(&harness);
        let mode = if look.terminal {
            "explain mode"
        } else {
            "Explain mode"
        };
        let tree = harness.settle();
        let chevron = node(&tree, mode, egui::accesskit::Role::Button).unwrap();
        let (_, chevron) = tree.nodes.iter().find(|(id, _)| *id == chevron).unwrap();
        assert!(chevron.is_disabled(), "{}", look.name);
        harness.click(mode);
        harness.settle();
        assert!(harness.app.dialog.is_none(), "{}", look.name);
        // Nor does the menu's chord open it.
        harness
            .app
            .apply(Action::OpenExplainMenu { tab, sql_tab: id });
        assert!(harness.app.dialog.is_none(), "{}", look.name);
        assert_eq!(runs(&harness), before, "{}", look.name);
    }
}

#[test]
fn a_run_after_an_explain_is_named_as_any_run() {
    for look in Look::ALL {
        let chord = if look.terminal {
            Modifiers::CTRL
        } else {
            Modifiers::COMMAND
        };
        let (mut harness, _tab) = editor(look, "SELECT 1");
        harness.press(Key::E, chord);
        harness.answer_sql(
            Ok(crate::testing::script_outcome(vec![plan_rows(ANALYZE)])),
            None,
        );
        harness.press(Key::Enter, chord);
        assert_eq!(sent_text(&harness), "SELECT 1", "{}", look.name);
        harness.answer_sql(
            Ok(crate::testing::script_outcome(vec![
                crate::testing::rows_outcome(1),
            ])),
            None,
        );
        let said = if look.terminal {
            "statement at line 1 · 14 ms"
        } else {
            "Statement at line 1 · 14 ms"
        };
        assert!(
            shows(&mut harness, said),
            "{}: {:?}",
            look.name,
            harness.painted
        );
        // The button's face still names its mode, but no line names the
        // run by it.
        let painted = &harness.painted;
        assert!(
            !painted
                .iter()
                .any(|(text, _)| text.to_lowercase().contains("explain analyze ·")),
            "{}: {painted:?}",
            look.name
        );
    }
}

#[test]
fn an_explains_error_in_the_words_put_before_it_is_placed_at_its_line() {
    // PostgreSQL's 5 is in "EXPLAIN (ANALYZE, BUFFERS) ", which the
    // editor does not hold: the line is the statement's own.
    let failed = tabletist_db::StatementOutcome::Error {
        error: tabletist_db::Error::Query {
            code: Some("42601".into()),
            message: "syntax error".into(),
            detail: None,
            hint: None,
            named: Box::default(),
        },
        position: Some(5),
    };
    let (mut harness, _tab) = editor(Look::macos(), "\nSELECT 1");
    harness.press(Key::E, Modifiers::COMMAND);
    harness.answer_sql(Ok(crate::testing::script_outcome(vec![failed])), None);
    let tree = harness.settle();
    let labels = crate::testing::labels(&tree);
    assert!(
        labels
            .iter()
            .any(|label| label.starts_with("Line 2: syntax error")),
        "{labels:?}"
    );
}

#[test]
fn the_menu_hangs_under_its_button_its_rows_lit_across_it() {
    use egui::accesskit::Role;
    for look in Look::ALL {
        let (mut harness, _tab) = editor(look, "SELECT 1");
        let mode = if look.terminal {
            "explain mode"
        } else {
            "Explain mode"
        };
        let tree = harness.settle();
        let chevron = crate::testing::bounds(&tree, mode, Role::Button).unwrap();
        harness.click(mode);
        let tree = harness.settle();
        let menu = crate::testing::bounds(&tree, mode, Role::Label).unwrap();
        // Its right edge is the ▾'s, and it grows to the left.
        assert!(
            (menu.right() - chevron.right()).abs() < 1.0,
            "{}: {menu:?} under {chevron:?}",
            look.name
        );
        // As wide as its rows need, and no wider: the rows are lit
        // across it.
        let estimate = if look.terminal { "explain" } else { "Explain" };
        let row = crate::testing::bounds(&tree, estimate, Role::Button).unwrap();
        assert!(
            row.width() > menu.width() - 12.0,
            "{}: {row:?} in {menu:?}",
            look.name
        );
    }
}
