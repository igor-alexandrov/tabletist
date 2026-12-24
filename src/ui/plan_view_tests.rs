//! The plan view in Results: a typed EXPLAIN's plan as a tree.

use crate::plan_view::PlanKey;
use egui::accesskit::Role;
use egui::{Key, Modifiers};
use tabletist_db::{ColumnMeta, Driver, StatementOutcome, Value, ValueKind};

use crate::i18n::Locale;
use crate::model::{Action, ConnTabId, SqlTab};
use crate::settings::Language;
use crate::testing::{Harness, labels, node, script_outcome};
use crate::theme::Look;
use crate::ui::tests::type_keys;

const ANALYZE: &str = include_str!("../../crates/tabletist-db/fixtures/plans/analyze.txt");
const ESTIMATE: &str = include_str!("../../crates/tabletist-db/fixtures/plans/estimate.txt");
const DUCKDB_ANALYZE: &str =
    include_str!("../../crates/tabletist-db/fixtures/plans/duckdb_analyze.json");
const DUCKDB_ESTIMATE: &str =
    include_str!("../../crates/tabletist-db/fixtures/plans/duckdb_estimate.json");

/// DuckDB's answer to `EXPLAIN (FORMAT JSON)`: its key and its JSON.
fn duckdb_rows(key: &str, text: &str) -> StatementOutcome {
    let column = |name: &str| ColumnMeta {
        name: name.to_owned(),
        type_name: "VARCHAR".to_owned(),
        kind: ValueKind::Text,
    };
    StatementOutcome::Rows {
        columns: vec![column("explain_key"), column("explain_value")],
        rows: vec![vec![Value::Text(key.into()), Value::Text(text.into())]],
        truncated: false,
        origins: Vec::new(),
    }
}

/// A SQL editor on a Files connection in `look` that ran a typed EXPLAIN
/// and got DuckDB's `plan`, with Results holding the keys.
fn ran_duckdb(look: Look, plan: StatementOutcome) -> (Harness, ConnTabId) {
    let (mut harness, tab) = explained_on(Harness::new(), Driver::Files, look, plan);
    harness.leave_editor();
    harness.app.apply(Action::GridKeys(tab));
    harness.settle();
    (harness, tab)
}

fn plan_rows(text: &str, truncated: bool) -> StatementOutcome {
    StatementOutcome::Rows {
        columns: vec![ColumnMeta {
            name: "QUERY PLAN".to_owned(),
            type_name: "text".to_owned(),
            kind: ValueKind::Text,
        }],
        rows: text
            .lines()
            .map(|line| vec![Value::Text(line.into())])
            .collect(),
        truncated,
        origins: Vec::new(),
    }
}

/// A SQL editor on PostgreSQL in `look` that ran a typed EXPLAIN and got
/// `plan`, with Results holding the keys.
fn ran(look: Look, plan: StatementOutcome) -> (Harness, ConnTabId) {
    ran_in(Harness::new(), look, plan)
}

/// [`ran`] in the window of `harness`.
fn ran_in(harness: Harness, look: Look, plan: StatementOutcome) -> (Harness, ConnTabId) {
    let (mut harness, tab) = explained(harness, look, plan);
    // The script lets the keyboard go, and Results take it.
    harness.leave_editor();
    harness.app.apply(Action::GridKeys(tab));
    harness.settle();
    (harness, tab)
}

/// A SQL editor on PostgreSQL in `look`, in the window of `harness`, that
/// ran a typed EXPLAIN and got `plan`: the script keeps the keyboard.
fn explained(harness: Harness, look: Look, plan: StatementOutcome) -> (Harness, ConnTabId) {
    explained_on(harness, Driver::Postgres, look, plan)
}

/// [`explained`] on a connection of `driver`: its engine's plans are read.
fn explained_on(
    mut harness: Harness,
    driver: Driver,
    look: Look,
    plan: StatementOutcome,
) -> (Harness, ConnTabId) {
    harness.set_look(look);
    let tab = harness.connect_fake();
    harness.app.workspace_mut(tab).unwrap().driver = driver;
    harness.press(Key::T, Modifiers::COMMAND);
    harness.frame(vec![egui::Event::Paste("EXPLAIN ANALYZE SELECT 1".into())]);
    harness.settle();
    harness.press(Key::Enter, Modifiers::COMMAND);
    harness.answer_sql(Ok(script_outcome(vec![plan])), None);
    harness.settle();
    (harness, tab)
}

fn sql(harness: &Harness, tab: ConnTabId) -> &SqlTab {
    harness
        .app
        .workspace(tab)
        .unwrap()
        .active_sql_tab()
        .unwrap()
}

/// Whether `text` is drawn: painted as one run of text, or a label node.
fn shows(harness: &mut Harness, text: &str) -> bool {
    let tree = harness.settle();
    let painted = harness.painted.iter().any(|(painted, _)| painted == text);
    painted || node(&tree, text, Role::Label).is_some()
}

#[test]
fn a_plan_draws_as_a_tree_in_place_of_the_grid() {
    for look in Look::ALL {
        let (mut harness, _tab) = ran(look, plan_rows(ANALYZE, false));
        let said = |text: &str| {
            if look.terminal {
                text.to_lowercase()
            } else {
                text.to_owned()
            }
        };
        for text in [
            "Seq Scan".to_owned(),
            "on book_covers c".to_owned(),
            "Hash Join".to_owned(),
            said("Plan · statement at line 1 · 14 ms"),
            "92% of time".to_owned(),
            "152× off".to_owned(),
            "1,187 ms".to_owned(),
            said("1 fast operation inside"),
        ] {
            assert!(
                shows(&mut harness, &text),
                "{text} in {}: {:?}",
                look.name,
                labels(&harness.settle())
            );
        }
        // The folded Hash's child is not drawn; no grid row is.
        assert!(!shows(&mut harness, "on publishers p"), "{}", look.name);
        // A grid row number is a button: `has` reads every node's name.
        assert!(!harness.has("Row 1"), "{}", look.name);
    }
}

#[test]
fn a_plain_explain_is_weighed_by_cost() {
    for look in Look::ALL {
        let (mut harness, _tab) = ran(look, plan_rows(ESTIMATE, false));
        let said = |text: &str| {
            if look.terminal {
                text.to_lowercase()
            } else {
                text.to_owned()
            }
        };
        for text in [
            said("Total cost"),
            if look.terminal {
                "estimates only, nothing ran · explain analyze measures".to_owned()
            } else {
                "Estimates only: nothing ran.".to_owned()
            },
            "99.9% of cost".to_owned(),
            said("1 cheap operation inside"),
        ] {
            assert!(shows(&mut harness, &text), "{text} in {}", look.name);
        }
    }
}

#[test]
fn the_keys_walk_fold_and_open_the_tree() {
    let (mut harness, tab) = ran(Look::macos(), plan_rows(ANALYZE, false));
    for _ in 0..4 {
        harness.press(Key::ArrowDown, Modifiers::NONE);
    }
    assert_eq!(sql(&harness, tab).plan_view.cursor, 4);
    harness.press(Key::ArrowRight, Modifiers::NONE);
    assert!(shows(&mut harness, "on publishers p"), "→ opens the Hash");
    harness.press(Key::ArrowLeft, Modifiers::NONE);
    assert!(!shows(&mut harness, "on publishers p"), "← folds it");
    harness.press(Key::ArrowUp, Modifiers::NONE);
    harness.press(Key::Enter, Modifiers::NONE);
    assert_eq!(sql(&harness, tab).plan_view.details, Some(3));
    assert!(shows(&mut harness, "Rows Removed by Filter"));
}

#[test]
fn the_omarchy_letters_walk_the_tree() {
    let (mut harness, tab) = ran(Look::omarchy(), plan_rows(ANALYZE, false));
    type_keys(&mut harness, "G");
    assert_eq!(sql(&harness, tab).plan_view.cursor, 4);
    type_keys(&mut harness, "l");
    assert!(shows(&mut harness, "on publishers p"));
    type_keys(&mut harness, "gg");
    assert_eq!(sql(&harness, tab).plan_view.cursor, 0);
    type_keys(&mut harness, "jjj");
    assert_eq!(sql(&harness, tab).plan_view.cursor, 3);
    // `za` folds the Hash Join under the cursor, and opens it again.
    assert!(shows(&mut harness, "Seq Scan"));
    type_keys(&mut harness, "kza");
    assert!(!shows(&mut harness, "on book_covers c"), "za folds it");
    type_keys(&mut harness, "za");
    assert!(shows(&mut harness, "on book_covers c"), "za opens it");
    type_keys(&mut harness, "h");
    assert!(!shows(&mut harness, "on book_covers c"), "h folds it");
    type_keys(&mut harness, "r");
    assert!(sql(&harness, tab).plan_view.raw);
    type_keys(&mut harness, "t");
    assert!(!sql(&harness, tab).plan_view.raw);
}

#[test]
fn raw_shows_postgres_s_text_and_copy_takes_all_of_it() {
    for look in Look::ALL {
        let (mut harness, tab) = ran(look, plan_rows(ANALYZE, false));
        let id = sql(&harness, tab).id;
        harness.app.apply(Action::PlanKey {
            tab,
            id,
            key: PlanKey::Raw,
        });
        harness.settle();
        let drawn = harness
            .painted
            .iter()
            .any(|(painted, _)| painted.contains("Planning Time: 3.104 ms"));
        assert!(drawn, "{}", look.name);
        harness.copied = None;
        if look.terminal {
            type_keys(&mut harness, "yy");
        } else {
            // ⌘C comes as the window's copy event.
            harness.copy(false);
        }
        assert_eq!(
            harness.copied.as_deref(),
            Some(ANALYZE.trim_end()),
            "{}",
            look.name
        );
    }
}

#[test]
fn a_cut_plan_shows_its_rows_and_says_why() {
    let (mut harness, _tab) = ran(Look::macos(), plan_rows(ANALYZE, true));
    assert!(harness.has("Row 1"));
    assert!(
        harness.has("Plan cut at 24 lines. Show all reads it as a tree."),
        "{:?}",
        labels(&harness.settle())
    );
}

/// Clicks the pointer at `at`.
fn click_at(harness: &mut Harness, at: egui::Pos2) {
    let press = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    harness.frame(vec![egui::Event::PointerMoved(at)]);
    harness.frame(vec![press(true)]);
    harness.frame(vec![press(false)]);
    harness.settle();
}

#[test]
fn a_narrow_pane_keeps_the_marks() {
    for look in Look::ALL {
        let narrow = Harness::with_size(egui::vec2(900.0, 800.0));
        let (mut harness, _tab) = ran_in(narrow, look, plan_rows(ANALYZE, false));
        assert!(shows(&mut harness, "1,187 ms"), "{}", look.name);
        for mark in ["92% of time", "152× off"] {
            let tree = harness.settle();
            assert!(
                node(&tree, mark, Role::Label).is_some(),
                "{mark} in {}: {:?}",
                look.name,
                labels(&tree)
            );
            // And painted whole, not cut off by the numbers.
            let painted = if look.terminal {
                format!("[{mark}]")
            } else {
                mark.to_owned()
            };
            let whole = harness
                .clipped_text
                .iter()
                .any(|(text, rect, clip)| *text == painted && clip.contains_rect(*rect));
            assert!(whole, "{mark} in {}", look.name);
        }
    }
}

#[test]
fn a_click_on_a_line_moves_the_cursor_there() {
    for look in Look::ALL {
        let (mut harness, tab) = ran(look, plan_rows(ANALYZE, false));
        harness.click("Hash Join");
        assert_eq!(sql(&harness, tab).plan_view.cursor, 2, "{}", look.name);
        assert!(
            !shows(&mut harness, "on publishers p"),
            "a click on the line folds nothing"
        );
    }
}

#[test]
fn a_click_on_a_branch_s_twisty_opens_and_folds_it() {
    let (mut harness, tab) = ran(Look::omarchy(), plan_rows(ANALYZE, false));
    harness.settle();
    let folded = harness.painted_rect("▸").expect("the Hash's twisty");
    click_at(&mut harness, folded.center());
    assert_eq!(sql(&harness, tab).plan_view.cursor, 4);
    assert!(shows(&mut harness, "on publishers p"), "the click opens it");
    click_at(&mut harness, folded.center());
    assert!(
        !shows(&mut harness, "on publishers p"),
        "and folds it again"
    );
}

#[test]
fn copy_plan_copies_all_of_postgres_s_text() {
    let (mut harness, _tab) = ran(Look::macos(), plan_rows(ANALYZE, false));
    harness.copied = None;
    harness.click("Copy plan");
    assert_eq!(harness.copied.as_deref(), Some(ANALYZE.trim_end()));
}

#[test]
fn the_tree_and_raw_control_shows_the_text() {
    for look in Look::ALL {
        let (mut harness, tab) = ran(look, plan_rows(ANALYZE, false));
        let raw = if look.terminal { "raw" } else { "Raw" };
        let tree = harness.settle();
        let segment = node(&tree, raw, Role::RadioButton)
            .unwrap_or_else(|| panic!("{raw} in {}: {:?}", look.name, labels(&tree)));
        harness.frame(vec![egui::Event::AccessKitActionRequest(
            egui::accesskit::ActionRequest {
                target_tree: egui::accesskit::TreeId::ROOT,
                target_node: segment,
                action: egui::accesskit::Action::Click,
                data: None,
            },
        )]);
        harness.settle();
        assert!(sql(&harness, tab).plan_view.raw, "{}", look.name);
        let drawn = harness
            .painted
            .iter()
            .any(|(painted, _)| painted.contains("Planning Time: 3.104 ms"));
        assert!(drawn, "{}", look.name);
    }
}

#[test]
fn the_terminal_bar_says_the_plan_s_keys() {
    let (mut harness, _tab) = ran(Look::omarchy(), plan_rows(ANALYZE, false));
    assert!(shows(&mut harness, "t tree · r raw · yy copy plan"));
}

#[test]
fn the_status_line_says_a_plan_not_its_lines() {
    let (mut harness, _tab) = ran(Look::macos(), plan_rows(ANALYZE, false));
    assert!(
        harness.has("Plan · 14 ms"),
        "{:?}",
        labels(&harness.settle())
    );
    assert!(!harness.has("24 rows · 14 ms"));
    assert!(
        !shows(&mut harness, "Results 24"),
        "no count beside Results"
    );
}

#[test]
fn a_click_where_a_leaf_s_twisty_would_be_picks_the_line() {
    for look in Look::ALL {
        let (mut harness, tab) = ran(look, plan_rows(ANALYZE, false));
        let scan = harness.painted_rect("Seq Scan").expect("the leaf's line");
        click_at(
            &mut harness,
            egui::pos2(scan.left() - 10.0, scan.center().y),
        );
        let view = &sql(&harness, tab).plan_view;
        assert_eq!(view.cursor, 3, "{}", look.name);
        assert!(view.flipped.is_empty(), "{}: nothing folds", look.name);
    }
}

#[test]
fn a_click_on_a_macos_chevron_opens_and_folds_its_branch() {
    let (mut harness, tab) = ran(Look::macos(), plan_rows(ANALYZE, false));
    let hash = harness.painted_rect("Hash").expect("the Hash's line");
    let chevron = egui::pos2(hash.left() - 10.0, hash.center().y);
    click_at(&mut harness, chevron);
    assert_eq!(sql(&harness, tab).plan_view.cursor, 4);
    assert!(shows(&mut harness, "on publishers p"), "the click opens it");
    click_at(&mut harness, chevron);
    assert!(
        !shows(&mut harness, "on publishers p"),
        "and folds it again"
    );
}

#[test]
fn the_tree_and_raw_control_gives_way_in_a_narrow_bar() {
    for look in Look::ALL {
        let mut gave_way = false;
        let window = Harness::with_size(egui::vec2(640.0, 800.0));
        let (mut harness, _tab) = ran_in(window, look, plan_rows(ANALYZE, false));
        for width in (640..=1400).step_by(40) {
            harness.size.x = width as f32;
            let tree = harness.settle();
            let messages = if look.terminal {
                "messages"
            } else {
                "Messages"
            };
            let tabs_end = harness.painted_rect(messages).map(|rect| rect.right());
            // The switch's group has no bounds of its own: its left end is
            // its Tree segment's, the radio level with its Raw.
            let (tree_word, raw_word) = if look.terminal {
                ("tree", "raw")
            } else {
                ("Tree", "Raw")
            };
            let raw = crate::testing::bounds(&tree, raw_word, Role::RadioButton);
            let switch = node(&tree, "Plan view", Role::RadioGroup).and_then(|_| {
                let raw = raw?;
                tree.nodes
                    .iter()
                    .filter(|(_, found)| {
                        found.role() == Role::RadioButton && found.label() == Some(tree_word)
                    })
                    .filter_map(|(_, found)| found.bounds())
                    .map(|rect| {
                        egui::Rect::from_min_max(
                            egui::pos2(rect.x0 as f32, rect.y0 as f32),
                            egui::pos2(rect.x1 as f32, rect.y1 as f32),
                        )
                    })
                    .find(|rect| (rect.center().y - raw.center().y).abs() < 1.0)
            });
            if let (Some(switch), Some(tabs_end)) = (switch, tabs_end) {
                assert!(
                    switch.left() >= tabs_end,
                    "{} at {width}: the switch over the tabs",
                    look.name
                );
            }
            // What gives way first is still there while the switch is not:
            // the Copy plan button, or the terminal's keys.
            let first = if look.terminal {
                harness
                    .painted
                    .iter()
                    .any(|(text, _)| text == "t tree · r raw · yy copy plan")
            } else {
                node(&tree, "Copy plan", Role::Button).is_some()
            };
            if look.terminal {
                // The keys go before the switch.
                assert!(!first || switch.is_some(), "{} at {width}", look.name);
                gave_way |= switch.is_some() && !first;
            } else {
                gave_way |= first && switch.is_none();
            }
        }
        assert!(gave_way, "{}: the switch never gave way", look.name);
    }
}

#[test]
fn the_terminal_status_line_says_plan() {
    let (mut harness, _tab) = ran(Look::omarchy(), plan_rows(ANALYZE, false));
    harness.settle();
    let said = harness
        .painted
        .iter()
        .any(|(text, _)| text.contains(" · plan · 14 ms"));
    assert!(
        said,
        "{:?}",
        harness
            .painted
            .iter()
            .map(|(text, _)| text)
            .collect::<Vec<_>>()
    );
}

#[test]
fn enter_opens_details_and_not_the_row_panel() {
    for look in Look::ALL {
        let (mut harness, tab) = ran(look, plan_rows(ANALYZE, false));
        let panel = |harness: &Harness| harness.app.workspace(tab).unwrap().row_panel;
        let before = panel(&harness);
        harness.press(Key::Enter, Modifiers::NONE);
        assert_eq!(
            sql(&harness, tab).plan_view.details,
            Some(0),
            "{}",
            look.name
        );
        assert_eq!(panel(&harness), before, "{}", look.name);
        let tree = harness.settle();
        assert!(
            node(&tree, "Row panel", Role::Group).is_none(),
            "{}: {:?}",
            look.name,
            labels(&tree)
        );
    }
}

#[test]
fn ctrl_j_takes_the_keys_from_the_script_to_the_plan_and_ctrl_k_back() {
    let (mut harness, tab) = explained(Harness::new(), Look::omarchy(), plan_rows(ANALYZE, false));
    assert!(harness.ctx.text_edit_focused(), "the script has the keys");
    harness.press(Key::J, Modifiers::CTRL);
    harness.settle();
    assert!(!harness.ctx.text_edit_focused(), "the script let them go");
    let pane = harness.app.workspace(tab).unwrap().pane;
    assert_eq!(pane, crate::model::Pane::Grid);
    type_keys(&mut harness, "j");
    assert_eq!(sql(&harness, tab).plan_view.cursor, 1);
    harness.press(Key::K, Modifiers::CTRL);
    harness.settle();
    assert!(harness.ctx.text_edit_focused(), "back in the script");
}

#[test]
fn a_click_on_a_line_takes_the_keys_from_the_script() {
    for look in Look::ALL {
        let (mut harness, tab) = explained(Harness::new(), look, plan_rows(ANALYZE, false));
        assert!(harness.ctx.text_edit_focused(), "{}", look.name);
        harness.click("Hash Join");
        assert!(!harness.ctx.text_edit_focused(), "{}", look.name);
        harness.press(Key::ArrowDown, Modifiers::NONE);
        assert_eq!(sql(&harness, tab).plan_view.cursor, 3, "{}", look.name);
    }
}

/// What the terminal look's status line paints, left to right.
fn status_line(harness: &Harness) -> Vec<String> {
    let top = harness.size.y - crate::ui::workspace::STATUS_LINE;
    let mut on: Vec<&(String, egui::Rect)> = harness
        .text_rects
        .iter()
        .filter(|(_, rect)| rect.top() >= top)
        .collect();
    on.sort_by(|a, b| a.1.left().total_cmp(&b.1.left()));
    on.into_iter().map(|(text, _)| text.clone()).collect()
}

#[test]
fn ctrl_shift_e_opens_the_explain_menu_from_the_plan_too() {
    // As `ctrl+e` explains from there: the keys away from the script.
    let (mut harness, _tab) = explained(Harness::new(), Look::omarchy(), plan_rows(ANALYZE, false));
    harness.press(Key::J, Modifiers::CTRL);
    harness.settle();
    assert!(!harness.ctx.text_edit_focused());
    harness.press(Key::E, Modifiers::CTRL | Modifiers::SHIFT);
    harness.settle();
    assert!(matches!(
        harness.app.dialog,
        Some(crate::model::Dialog::ExplainMenu(_))
    ));
}

#[test]
fn the_terminal_status_line_has_a_plan_mode_of_its_own() {
    let (mut harness, _tab) = explained(Harness::new(), Look::omarchy(), plan_rows(ANALYZE, false));
    // The script's line offers the way down to the plan.
    let line = status_line(&harness);
    assert!(line.iter().any(|on| on == "ctrl+j results"), "{line:?}");
    assert!(!line.iter().any(|on| on == "PLAN"), "{line:?}");
    harness.press(Key::J, Modifiers::CTRL);
    harness.settle();
    let tree = [
        "PLAN",
        "enter details",
        "r raw",
        "yy copy plan",
        "ctrl+k editor",
    ];
    let line = status_line(&harness);
    assert!(line.starts_with(&tree.map(String::from)), "{line:?}");
    type_keys(&mut harness, "r");
    let raw = ["PLAN", "t tree", "yy copy plan", "ctrl+k editor"];
    let line = status_line(&harness);
    assert!(line.starts_with(&raw.map(String::from)), "{line:?}");
}

#[test]
fn a_plan_with_the_keys_is_named_results() {
    let (mut harness, tab) = ran(Look::macos(), plan_rows(ANALYZE, false));
    harness.settle();
    let workspace = harness.app.workspace(tab).unwrap();
    let named = crate::ui::pane_hints::Named::of(&harness.ctx, tab, workspace);
    assert_eq!(named, Some(crate::ui::pane_hints::Named::Results));
    let pill = crate::ui::keyboard_pane_tests::pill(&harness);
    assert_eq!(pill.as_deref(), Some("Results"));
}

#[test]
fn a_row_selected_before_the_plan_opens_no_row_panel() {
    for look in Look::ALL {
        let (mut harness, tab) = ran(look, plan_rows(ANALYZE, false));
        let id = sql(&harness, tab).id;
        let workspace = harness.app.workspace_mut(tab).unwrap();
        workspace.row_panel = false;
        let selection = Some(crate::model::CellPos { row: 0, col: 0 });
        workspace.sql_tab_mut(id).unwrap().selection = selection;
        assert!(sql(&harness, tab).selection.is_some());
        assert!(
            sql(&harness, tab).selected_row().is_none(),
            "no row under a plan"
        );
        let panel = |harness: &Harness| harness.app.workspace(tab).unwrap().row_panel;
        harness.press(Key::Enter, Modifiers::NONE);
        assert_eq!(
            sql(&harness, tab).plan_view.details,
            Some(0),
            "{}",
            look.name
        );
        assert!(
            !panel(&harness),
            "{}: Enter leaves the panel shut",
            look.name
        );
        // Nor does the chord that shows the panel find a row to show.
        let held = if look.terminal {
            Modifiers::CTRL | Modifiers::SHIFT
        } else {
            Modifiers::COMMAND | Modifiers::SHIFT
        };
        harness.press(Key::R, held);
        assert!(!panel(&harness), "{}: the chord leaves it shut", look.name);
    }
}

/// Drags along the first line of the raw view's text: part of it is
/// selected.
fn select_raw_part(harness: &mut Harness) {
    let text = harness
        .painted_rect(ANALYZE.trim_end())
        .expect("the plan's text");
    let from = egui::pos2(text.left() + 2.0, text.top() + 6.0);
    let to = egui::pos2(text.left() + 60.0, text.top() + 6.0);
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    harness.frame(vec![egui::Event::PointerMoved(from)]);
    harness.frame(vec![button(from, true)]);
    harness.frame(vec![egui::Event::PointerMoved(to)]);
    harness.frame(vec![button(to, false)]);
    harness.settle();
}

/// Whether `copied` is part of the plan's first line, not all of it.
fn a_part(copied: Option<&str>) -> bool {
    copied.is_some_and(|copied| {
        !copied.is_empty() && copied.len() < 40 && ANALYZE.starts_with(copied)
    })
}

#[test]
fn yy_copies_the_raw_text_selected_as_the_copy_chord_does() {
    let (mut harness, tab) = ran(Look::omarchy(), plan_rows(ANALYZE, false));
    type_keys(&mut harness, "r");
    assert!(sql(&harness, tab).plan_view.raw);
    select_raw_part(&mut harness);
    harness.copied = None;
    type_keys(&mut harness, "yy");
    assert!(a_part(harness.copied.as_deref()), "{:?}", harness.copied);
}

#[test]
fn command_c_copies_the_raw_text_selected() {
    let (mut harness, tab) = ran(Look::macos(), plan_rows(ANALYZE, false));
    harness.press(Key::Num2, CONTROL_CMD);
    assert!(sql(&harness, tab).plan_view.raw);
    select_raw_part(&mut harness);
    harness.copied = None;
    harness.copy(false);
    assert!(a_part(harness.copied.as_deref()), "{:?}", harness.copied);
}

#[test]
fn command_c_in_the_tree_copies_the_whole_plan() {
    let (mut harness, tab) = ran(Look::macos(), plan_rows(ANALYZE, false));
    assert!(!sql(&harness, tab).plan_view.raw);
    harness.copied = None;
    harness.copy(false);
    assert_eq!(harness.copied.as_deref(), Some(ANALYZE.trim_end()));
}

/// ⌃⌘ as a Mac reports it: Control, and the command key by both names.
const CONTROL_CMD: Modifiers = Modifiers {
    alt: false,
    ctrl: true,
    shift: false,
    mac_cmd: true,
    command: true,
};

#[test]
fn the_view_chords_switch_tree_and_raw() {
    // ⌃⌘ on macOS; Alt on Windows, where Ctrl with a digit goes to a
    // connection's window.
    for (look, held) in [
        (Look::macos(), CONTROL_CMD),
        (Look::standard(), Modifiers::ALT),
    ] {
        let (mut harness, tab) = ran(look, plan_rows(ANALYZE, false));
        harness.press(Key::Num2, held);
        assert!(sql(&harness, tab).plan_view.raw, "{}", look.name);
        harness.press(Key::Num1, held);
        assert!(!sql(&harness, tab).plan_view.raw, "{}", look.name);
    }
}

#[test]
fn the_pane_keys_give_the_plan_the_keys() {
    let (mut harness, tab) = ran(Look::omarchy(), plan_rows(ANALYZE, false));
    let pane = |harness: &Harness| harness.app.workspace(tab).unwrap().pane;
    harness.press(Key::H, Modifiers::CTRL);
    assert_eq!(pane(&harness), crate::model::Pane::Tree);
    harness.press(Key::L, Modifiers::CTRL);
    assert_eq!(pane(&harness), crate::model::Pane::Grid);
    type_keys(&mut harness, "j");
    assert_eq!(sql(&harness, tab).plan_view.cursor, 1);
}

#[test]
fn f6_gives_the_plan_the_keys() {
    let (mut harness, tab) = ran(Look::macos(), plan_rows(ANALYZE, false));
    let pane = |harness: &Harness| harness.app.workspace(tab).unwrap().pane;
    harness.app.apply(Action::GiveTreeKeys(tab));
    harness.settle();
    assert_eq!(pane(&harness), crate::model::Pane::Tree);
    let mut presses = 0;
    // The script is a stop of its own on the way, and takes the keys as
    // a field does.
    while pane(&harness) != crate::model::Pane::Grid || harness.ctx.text_edit_focused() {
        assert!(presses < 12, "F6 never reached the plan");
        harness.press(Key::F6, Modifiers::NONE);
        presses += 1;
    }
    harness.press(Key::ArrowDown, Modifiers::NONE);
    assert_eq!(sql(&harness, tab).plan_view.cursor, 1);
}

#[test]
fn a_click_on_the_raw_text_takes_the_keys_from_the_script() {
    for look in Look::ALL {
        let (mut harness, tab) = explained(Harness::new(), look, plan_rows(ANALYZE, false));
        let id = sql(&harness, tab).id;
        harness.app.apply(Action::PlanKey {
            tab,
            id,
            key: PlanKey::Raw,
        });
        harness.settle();
        assert!(harness.ctx.text_edit_focused(), "{}", look.name);
        let text = harness
            .painted_rect(ANALYZE.trim_end())
            .expect("the plan's text");
        click_at(&mut harness, text.left_top() + egui::vec2(20.0, 6.0));
        assert!(!harness.ctx.text_edit_focused(), "{}", look.name);
        let pane = harness.app.workspace(tab).unwrap().pane;
        assert_eq!(pane, crate::model::Pane::Grid, "{}", look.name);
        // The view's own keys work from there: back to the tree.
        if look.terminal {
            type_keys(&mut harness, "t");
        } else if look.name == Look::macos().name {
            harness.press(Key::Num1, CONTROL_CMD);
        } else {
            harness.press(Key::Num1, Modifiers::ALT);
        }
        assert!(!sql(&harness, tab).plan_view.raw, "{}", look.name);
    }
}

/// What has the keyboard, as a screen reader has it: its name and role.
fn focused(harness: &mut Harness) -> (String, Role) {
    let tree = harness.settle();
    let role = tree
        .nodes
        .iter()
        .find(|(id, _)| *id == tree.focus)
        .map_or(Role::Unknown, |(_, node)| node.role());
    (super::tests::focused_name(&tree), role)
}

#[test]
fn tab_passes_the_plan_s_lines_by() {
    for look in Look::ALL {
        let (mut harness, tab) = ran(look, plan_rows(ANALYZE, false));
        harness.click("Hash Join");
        let stop = ("Plan".to_owned(), Role::Group);
        assert_eq!(focused(&mut harness), stop, "{}", look.name);
        // The plan is one stop, as the Structure view is: Tab leaves it
        // for the next stop, and lands on none of its lines.
        harness.press(Key::Tab, Modifiers::NONE);
        let next = focused(&mut harness);
        assert_ne!(next, stop, "{}", look.name);
        assert_ne!(next.1, Role::TreeItem, "{}: {next:?}", look.name);
        // Shift+Tab comes back to it, and the arrows walk the plan again.
        harness.press(Key::Tab, Modifiers::SHIFT);
        assert_eq!(focused(&mut harness), stop, "{}", look.name);
        harness.press(Key::ArrowDown, Modifiers::NONE);
        assert_eq!(sql(&harness, tab).plan_view.cursor, 3, "{}", look.name);
        // And from the stop before it, Tab lands on the plan, not a line.
        harness.press(Key::Tab, Modifiers::SHIFT);
        assert_ne!(focused(&mut harness), stop, "{}", look.name);
        harness.press(Key::Tab, Modifiers::NONE);
        assert_eq!(focused(&mut harness), stop, "{}", look.name);
        harness.press(Key::ArrowDown, Modifiers::NONE);
        assert_eq!(sql(&harness, tab).plan_view.cursor, 4, "{}", look.name);
    }
}

/// Where the plan view stands: its stop's bounds, by its name in English
/// or in Russian.
fn pane(harness: &mut Harness) -> egui::Rect {
    let tree = harness.settle();
    ["Plan", "План"]
        .into_iter()
        .find_map(|name| crate::testing::bounds(&tree, name, Role::Group))
        .expect("the plan's stop")
}

/// The view's summary strip and footer, in `pane`.
fn strip_and_footer(look: &Look, pane: egui::Rect) -> (egui::Rect, egui::Rect) {
    let (summary, _, _, footer) = crate::ui::plan_view::heights(look);
    (
        egui::Rect::from_min_max(pane.min, egui::pos2(pane.right(), pane.top() + summary)),
        egui::Rect::from_min_max(egui::pos2(pane.left(), pane.bottom() - footer), pane.max),
    )
}

/// Every piece of text the last frame painted in `band`'s height, left
/// to right.
fn painted_in(harness: &Harness, band: egui::Rect) -> Vec<(String, egui::Rect)> {
    let mut texts: Vec<(String, egui::Rect)> = harness
        .text_rects
        .iter()
        .filter(|(_, rect)| band.y_range().contains(rect.center().y))
        .filter(|(_, rect)| rect.right() > band.left() && rect.left() < band.right())
        .cloned()
        .collect();
    texts.sort_by(|a, b| a.1.left().total_cmp(&b.1.left()));
    texts
}

/// A plan in `look` and `locale`, in a window `width` wide.
fn narrow(look: Look, locale: Locale, width: f32, plan: &str) -> (Harness, ConnTabId) {
    let mut window = Harness::with_size(egui::vec2(width, 800.0));
    window
        .app
        .change_settings(|settings| settings.language = Language::Fixed(locale));
    ran_in(window, look, plan_rows(plan, false))
}

/// Asserts that the texts painted in `band` stand inside `pane`: `what`
/// says where.
fn inside(harness: &Harness, band: egui::Rect, pane: egui::Rect, what: &str) {
    let texts = painted_in(harness, band);
    for (text, rect) in &texts {
        assert!(
            rect.left() >= pane.left() - 0.5 && rect.right() <= pane.right() + 0.5,
            "{text:?} at {rect:?} past {pane:?}: {what}"
        );
    }
}

/// Asserts that the texts painted in the one line `band` stand apart,
/// none over the next.
fn apart(harness: &Harness, band: egui::Rect, what: &str) {
    for pair in painted_in(harness, band).windows(2) {
        assert!(
            pair[0].1.right() <= pair[1].1.left() + 0.5,
            "{pair:?}: {what}"
        );
    }
}

#[test]
fn narrow_windows_keep_the_summary_and_footer_words_inside_the_view() {
    for look in Look::ALL {
        for locale in [Locale::English, Locale::Russian] {
            for plan in [ANALYZE, ESTIMATE] {
                for width in [900.0, 760.0, 640.0] {
                    let what = format!("{} {locale:?} {width}", look.name);
                    let (mut harness, tab) = narrow(look, locale, width, plan);
                    let pane = pane(&mut harness);
                    let (strip, footer) = strip_and_footer(&look, pane);
                    inside(&harness, strip, pane, &what);
                    inside(&harness, footer, pane, &what);
                    apart(&harness, footer, &what);
                    // The raw text's footer too, which the terminal has not.
                    if look.terminal {
                        continue;
                    }
                    let id = sql(&harness, tab).id;
                    harness.app.apply(Action::PlanKey {
                        tab,
                        id,
                        key: PlanKey::Raw,
                    });
                    harness.settle();
                    assert!(!painted_in(&harness, footer).is_empty(), "{what}");
                    inside(&harness, footer, pane, &what);
                    apart(&harness, footer, &what);
                }
            }
        }
    }
}

#[test]
fn the_footer_note_is_whole_sentences_or_ends_with_an_ellipsis() {
    for look in Look::ALL {
        for locale in [Locale::English, Locale::Russian] {
            let (mut harness, _tab) = narrow(look, locale, 1600.0, ANALYZE);
            for width in [1600.0, 1280.0, 900.0, 760.0, 640.0] {
                harness.size.x = width;
                let pane = pane(&mut harness);
                let (_, footer) = strip_and_footer(&look, pane);
                let note = crate::ui::plan_view::tree_note(
                    &look,
                    locale,
                    true,
                    tabletist_db::plan::Engine::Postgres,
                );
                let second = note.second.as_deref().unwrap_or_default();
                let both = format!("{}{}{second}", note.first, note.joint);
                // The note is the footer's text that begins as it does, if
                // the keys left it room.
                let painted = painted_in(&harness, footer)
                    .into_iter()
                    .map(|(text, _)| text)
                    .find(|text| {
                        let kept = text.strip_suffix('…').unwrap_or(text);
                        !kept.is_empty() && both.starts_with(kept)
                    });
                // A wide window has room for it; only a narrow one may
                // leave it out.
                let wide = width == 1600.0 && locale == Locale::English;
                let Some(painted) = painted else {
                    assert!(!wide, "no note in a wide footer: {}", look.name);
                    continue;
                };
                let cut = painted
                    .strip_suffix('…')
                    .is_some_and(|kept| note.first.starts_with(kept));
                assert!(
                    painted == both || painted == note.first || cut,
                    "{painted:?}: {} {locale:?} {width}",
                    look.name,
                );
                // And painted whole: none of it cut off where it stops.
                let whole = harness
                    .clipped_text
                    .iter()
                    .any(|(text, rect, clip)| *text == painted && clip.contains_rect(*rect));
                assert!(whole, "{painted:?}: {} {locale:?} {width}", look.name);
                // With the room, all of it.
                if wide {
                    assert_eq!(painted, both, "{}", look.name);
                }
            }
        }
    }
}

#[test]
fn a_long_detail_value_wraps_inside_the_view() {
    for look in Look::ALL {
        let (mut harness, tab) = narrow(look, Locale::English, 900.0, ANALYZE);
        for _ in 0..3 {
            harness.press(Key::ArrowDown, Modifiers::NONE);
        }
        harness.press(Key::Enter, Modifiers::NONE);
        assert_eq!(
            sql(&harness, tab).plan_view.details,
            Some(3),
            "{}",
            look.name
        );
        let pane = pane(&mut harness);
        let filter = "((kind = 'ebook'::text) AND (created_at >= (now() - '90 days'::interval)))";
        let value = harness
            .painted_rect(filter)
            .unwrap_or_else(|| panic!("the Filter in {}", look.name));
        let one_line = harness
            .painted_rect("Rows Removed by Filter")
            .expect("a name")
            .height();
        assert!(
            value.height() > 1.5 * one_line,
            "{value:?} on one line in {}",
            look.name
        );
        assert!(
            value.right() <= pane.right() - 16.0 + 0.5,
            "{value:?} past {pane:?} in {}",
            look.name
        );
    }
}

#[test]
fn opening_details_near_the_bottom_brings_them_into_view() {
    for look in Look::ALL {
        let (mut harness, tab) = ran(look, plan_rows(ANALYZE, false));
        // The Hash, the last line, at the foot of a short Results.
        for _ in 0..4 {
            harness.press(Key::ArrowDown, Modifiers::NONE);
        }
        assert_eq!(sql(&harness, tab).plan_view.cursor, 4, "{}", look.name);
        harness.press(Key::Enter, Modifiers::NONE);
        // A scroll lands two frames after it is asked.
        harness.settle();
        harness.settle();
        let pane = pane(&mut harness);
        let (_, header, _, footer) = crate::ui::plan_view::heights(&look);
        let (strip, _) = strip_and_footer(&look, pane);
        let body = egui::Rect::from_min_max(
            egui::pos2(pane.left(), strip.bottom() + header),
            egui::pos2(pane.right(), pane.bottom() - footer),
        );
        // The Hash's last property's value.
        let last = harness
            .painted_rect("shared hit=32")
            .unwrap_or_else(|| panic!("the Hash's Buffers in {}", look.name));
        assert!(
            body.contains_rect(last),
            "{last:?} outside {body:?} in {}",
            look.name
        );
    }
}

#[test]
fn gg_on_the_first_line_scrolled_away_from_brings_it_back() {
    let look = Look::omarchy();
    // A short window: the Hash's details make the tree taller than its room.
    let window = Harness::with_size(egui::vec2(1280.0, 560.0));
    let (mut harness, tab) = ran_in(window, look, plan_rows(ANALYZE, false));
    type_keys(&mut harness, "G");
    harness.press(Key::Enter, Modifiers::NONE);
    type_keys(&mut harness, "gg");
    harness.settle();
    harness.settle();
    assert_eq!(sql(&harness, tab).plan_view.cursor, 0);
    let pane = pane(&mut harness);
    let (_, header, _, footer) = crate::ui::plan_view::heights(&look);
    let (strip, _) = strip_and_footer(&look, pane);
    let body = egui::Rect::from_min_max(
        egui::pos2(pane.left(), strip.bottom() + header),
        egui::pos2(pane.right(), pane.bottom() - footer),
    );
    let seen = |harness: &Harness| {
        harness
            .painted_rect("Sort")
            .is_some_and(|sort| body.contains_rect(sort))
    };
    assert!(seen(&harness), "the root after gg");
    // The wheel takes the root out of view; the cursor stays on it.
    for _ in 0..10 {
        harness.frame(vec![
            egui::Event::PointerMoved(body.center()),
            egui::Event::MouseWheel {
                source: egui::MouseWheelSource::Unknown,
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, -400.0),
                modifiers: Modifiers::NONE,
                phase: egui::TouchPhase::Move,
            },
        ]);
    }
    // The wheel's scroll eases out over frames.
    harness.finish_animations();
    assert!(!seen(&harness), "the wheel scrolled the root away");
    assert_eq!(sql(&harness, tab).plan_view.cursor, 0);
    type_keys(&mut harness, "gg");
    // A scroll lands two frames after it is asked.
    harness.settle();
    harness.settle();
    assert!(seen(&harness), "gg brings the root back");
}

#[test]
fn a_narrow_footer_drops_the_least_wanted_keys_first() {
    for look in [Look::macos(), Look::omarchy()] {
        // Least wanted first.
        let order: &[&str] = if look.terminal {
            &["gg/G first, last", "za fold"]
        } else {
            &["raw", "fold, open"]
        };
        let mut dropped = false;
        for width in [1600.0, 1280.0, 900.0, 760.0, 640.0] {
            let (mut harness, _tab) = narrow(look, Locale::English, width, ANALYZE);
            let pane = pane(&mut harness);
            let (_, footer) = strip_and_footer(&look, pane);
            let painted: Vec<String> = painted_in(&harness, footer)
                .into_iter()
                .map(|(text, _)| text)
                .collect();
            let shows = |hint: &str| painted.iter().any(|text| text.contains(hint));
            // A hint goes only after those less wanted than it.
            for pair in order.windows(2) {
                assert!(
                    shows(pair[1]) || !shows(pair[0]),
                    "{} goes before {}: {painted:?} at {width} in {}",
                    pair[1],
                    pair[0],
                    look.name
                );
            }
            // Moving stays.
            assert!(shows("move"), "{painted:?} at {width} in {}", look.name);
            dropped |= !shows(order[0]);
        }
        assert!(dropped, "nothing dropped in {}", look.name);
    }
}

#[test]
fn a_group_key_s_summary_is_worded_in_the_app_s_language() {
    let plan = tabletist_db::plan::Plan::from_text(ANALYZE).unwrap();
    let summary = |locale| crate::ui::plan_view::summary_of(&plan, 1, locale);
    assert_eq!(summary(Locale::English), "by p.name");
    assert_eq!(summary(Locale::Russian), "по p.name");
    assert_eq!(summary(Locale::BrazilianPortuguese), "por p.name");
    // What a node reads stays PostgreSQL's own words.
    assert_eq!(
        crate::ui::plan_view::summary_of(&plan, 3, Locale::Russian),
        "on book_covers c"
    );
}

/// An Append over `count` scans: as many lines, none of them folded.
fn wide_plan(count: usize) -> String {
    let mut text =
        "Append  (cost=0.00..1.00 rows=1 width=4) (actual time=0.0..9000.0 rows=1 loops=1)\n"
            .to_owned();
    for at in 0..count {
        text.push_str(&format!(
            "  ->  Seq Scan on books_{at}  (cost=0.00..1.00 rows=1 width=4) (actual time=0.0..1.0 rows=1 loops=1)\n"
        ));
    }
    text
}

fn lines_built(tree: &egui::accesskit::TreeUpdate) -> usize {
    tree.nodes
        .iter()
        .filter(|(_, node)| node.role() == Role::TreeItem)
        .count()
}

#[test]
fn only_the_lines_in_view_are_built() {
    let look = Look::omarchy();
    let (mut harness, tab) = ran(look, plan_rows(&wide_plan(3000), false));
    let tree = harness.settle();
    let built = lines_built(&tree);
    assert!(built > 3 && built < 80, "{built} lines built");
    // The last line, far below, is built once the cursor goes there.
    type_keys(&mut harness, "G");
    // A long way down: the scroll eases out over frames.
    let tree = harness.finish_animations();
    assert_eq!(sql(&harness, tab).plan_view.cursor, 3000);
    assert!(harness.painted_rect("on books_2999").is_some());
    assert!(harness.painted_rect("on books_0").is_none());
    let built = lines_built(&tree);
    assert!(built < 80, "{built} lines built at the end");
    // Details open on a line in the middle push the lines after it down.
    let id = sql(&harness, tab).id;
    for key in [PlanKey::At(1500), PlanKey::Details] {
        harness.app.apply(Action::PlanKey { tab, id, key });
    }
    harness.finish_animations();
    assert_eq!(sql(&harness, tab).plan_view.details, Some(1500));
    let scan = harness.painted_rect("on books_1499").expect("the line");
    let next = harness
        .painted_rect("on books_1500")
        .expect("the line after");
    let (_, _, line, _) = crate::ui::plan_view::heights(&look);
    // A scan has no lines of its own: its details are their padding.
    assert!(next.top() - scan.top() > line + 6.0, "{scan:?} {next:?}");
}

/// SQLite's answer to `EXPLAIN QUERY PLAN` for the Bookshop's covers by
/// publisher: a row per step, its id, its parent's and its words.
pub(crate) fn sqlite_steps() -> StatementOutcome {
    let steps: [(i64, i64, &str); 9] = [
        (
            7,
            0,
            "SEARCH c USING COVERING INDEX book_covers_book_id_kind (book_id=? AND kind=?)",
        ),
        (12, 0, "LIST SUBQUERY 1"),
        (15, 12, "SCAN oi"),
        (17, 12, "SEARCH o USING INTEGER PRIMARY KEY (rowid=?)"),
        (36, 0, "SEARCH b USING INTEGER PRIMARY KEY (rowid=?)"),
        (40, 0, "REUSE LIST SUBQUERY 1"),
        (46, 0, "SEARCH p USING INTEGER PRIMARY KEY (rowid=?)"),
        (49, 0, "USE TEMP B-TREE FOR GROUP BY"),
        (84, 0, "USE TEMP B-TREE FOR ORDER BY"),
    ];
    let column = |name: &str| ColumnMeta {
        name: name.to_owned(),
        type_name: String::new(),
        kind: ValueKind::Other,
    };
    StatementOutcome::Rows {
        columns: ["id", "parent", "notused", "detail"].map(column).to_vec(),
        rows: steps
            .iter()
            .map(|&(id, parent, detail)| {
                vec![
                    Value::Int(id),
                    Value::Int(parent),
                    Value::Int(0),
                    Value::Text(detail.into()),
                ]
            })
            .collect(),
        truncated: false,
        origins: Vec::new(),
    }
}

/// How SQLite's shell draws [`sqlite_steps`].
const SQLITE_DRAWN: &str = "QUERY PLAN
|--SEARCH c USING COVERING INDEX book_covers_book_id_kind (book_id=? AND kind=?)
|--LIST SUBQUERY 1
|  |--SCAN oi
|  `--SEARCH o USING INTEGER PRIMARY KEY (rowid=?)
|--SEARCH b USING INTEGER PRIMARY KEY (rowid=?)
|--REUSE LIST SUBQUERY 1
|--SEARCH p USING INTEGER PRIMARY KEY (rowid=?)
|--USE TEMP B-TREE FOR GROUP BY
`--USE TEMP B-TREE FOR ORDER BY";

/// A SQL editor on SQLite in `look` that ran a typed `EXPLAIN QUERY PLAN`
/// and got [`sqlite_steps`], with Results holding the keys.
fn ran_on_sqlite(look: Look) -> (Harness, ConnTabId) {
    let mut harness = Harness::new();
    harness.set_look(look);
    let tab = harness.connect_fake();
    harness.app.workspace_mut(tab).unwrap().driver = Driver::Sqlite;
    harness.press(Key::T, Modifiers::COMMAND);
    harness.frame(vec![egui::Event::Paste(
        "EXPLAIN QUERY PLAN SELECT 1".into(),
    )]);
    harness.settle();
    harness.press(Key::Enter, Modifiers::COMMAND);
    harness.answer_sql(Ok(script_outcome(vec![sqlite_steps()])), None);
    harness.settle();
    harness.leave_editor();
    harness.app.apply(Action::GridKeys(tab));
    harness.settle();
    (harness, tab)
}

/// Whether any run of painted text holds `text`.
fn painted_with(harness: &mut Harness, text: &str) -> bool {
    harness.settle();
    harness
        .painted
        .iter()
        .any(|(painted, _)| painted.contains(text))
}

#[test]
fn a_sqlite_plan_draws_its_steps_and_no_numbers() {
    for look in Look::ALL {
        let (mut harness, _tab) = ran_on_sqlite(look);
        let said = |text: &str| {
            if look.terminal {
                text.to_lowercase()
            } else {
                text.to_owned()
            }
        };
        let note = if look.terminal {
            "no costs, rows or times, nothing ran · scan reads a whole table, search reads part of it through an index"
        } else {
            "SQLite's plan has no costs, rows or times: nothing ran."
        };
        for text in [
            "SEARCH".to_owned(),
            "c USING COVERING INDEX book_covers_book_id_kind (book_id=? AND kind=?)".to_owned(),
            "LIST SUBQUERY 1".to_owned(),
            "oi".to_owned(),
            said("Steps"),
            "9".to_owned(),
            note.to_owned(),
            said("Plan · statement at line 1 · 14 ms"),
        ] {
            assert!(
                shows(&mut harness, &text),
                "{text} in {}: {:?}",
                look.name,
                labels(&harness.settle())
            );
        }
        for text in [
            "Cost (self)",
            "Self cost",
            "Rows (est.)",
            "Width",
            "Where the cost goes",
        ] {
            assert!(!shows(&mut harness, &said(text)), "{text} in {}", look.name);
        }
        // No step has details: no hint offers them, in the footer or in
        // the terminal's mode line.
        assert!(!painted_with(&mut harness, "details"), "{}", look.name);
        assert!(!harness.has("Row 1"), "{}", look.name);
    }
}

#[test]
fn a_sqlite_plan_walks_and_folds_but_opens_no_details() {
    for look in Look::ALL {
        let (mut harness, tab) = ran_on_sqlite(look);
        if look.terminal {
            type_keys(&mut harness, "j");
        } else {
            harness.press(Key::ArrowDown, Modifiers::NONE);
        }
        assert_eq!(sql(&harness, tab).plan_view.cursor, 1, "{}", look.name);
        harness.press(Key::Enter, Modifiers::NONE);
        assert_eq!(sql(&harness, tab).plan_view.details, None, "{}", look.name);
        if look.terminal {
            type_keys(&mut harness, "h");
        } else {
            harness.press(Key::ArrowLeft, Modifiers::NONE);
        }
        assert!(!shows(&mut harness, "oi"), "{} folds", look.name);
        assert!(shows(&mut harness, "2 steps inside"), "{}", look.name);
    }
}

#[test]
fn raw_shows_sqlite_s_drawing_and_copy_takes_all_of_it() {
    for look in Look::ALL {
        let (mut harness, tab) = ran_on_sqlite(look);
        let id = sql(&harness, tab).id;
        harness.app.apply(Action::PlanKey {
            tab,
            id,
            key: PlanKey::Raw,
        });
        assert!(
            painted_with(
                &mut harness,
                "|  `--SEARCH o USING INTEGER PRIMARY KEY (rowid=?)"
            ),
            "{}",
            look.name
        );
        if !look.terminal {
            assert!(shows(
                &mut harness,
                "The plan as SQLite's shell draws it. Select to copy part of it."
            ));
        }
        harness.copied = None;
        if look.terminal {
            type_keys(&mut harness, "yy");
        } else {
            harness.copy(false);
        }
        assert_eq!(
            harness.copied.as_deref(),
            Some(SQLITE_DRAWN),
            "{}",
            look.name
        );
    }
}

const MYSQL_ANALYZE: &str =
    include_str!("../../crates/tabletist-db/fixtures/plans/mysql_analyze.txt");
const MYSQL_TREE: &str = include_str!("../../crates/tabletist-db/fixtures/plans/mysql_tree.txt");

/// MySQL's answer to an EXPLAIN: one cell under `EXPLAIN`.
fn mysql_cell(text: &str) -> StatementOutcome {
    StatementOutcome::Rows {
        columns: vec![ColumnMeta {
            name: "EXPLAIN".to_owned(),
            type_name: "VARCHAR".to_owned(),
            kind: ValueKind::Text,
        }],
        rows: vec![vec![Value::Text(text.into())]],
        truncated: false,
        origins: Vec::new(),
    }
}

/// A SQL editor on MySQL in `look` that ran a typed EXPLAIN and got
/// `plan`, with Results holding the keys.
fn ran_on_mysql(look: Look, plan: StatementOutcome) -> (Harness, ConnTabId) {
    ran_on(look, "MySQL 8.4.3", "EXPLAIN ANALYZE SELECT 1", plan)
}

/// `plan` as a MariaDB server's answer to a typed `ANALYZE FORMAT=JSON`.
fn ran_on_mariadb(look: Look, plan: StatementOutcome) -> (Harness, ConnTabId) {
    ran_on(look, "MariaDB 11.4.2", "ANALYZE FORMAT=JSON SELECT 1", plan)
}

/// `plan` as the answer to `typed` on a MySQL-driver server that names
/// itself `version`: the version tells MySQL and MariaDB apart.
fn ran_on(look: Look, version: &str, typed: &str, plan: StatementOutcome) -> (Harness, ConnTabId) {
    let mut harness = Harness::new();
    harness.set_look(look);
    let tab = harness.connect_fake();
    let workspace = harness.app.workspace_mut(tab).unwrap();
    workspace.driver = Driver::MySql;
    workspace.server_version.value = Some(version.into());
    harness.press(Key::T, Modifiers::COMMAND);
    harness.frame(vec![egui::Event::Paste(typed.into())]);
    harness.settle();
    harness.press(Key::Enter, Modifiers::COMMAND);
    harness.answer_sql(Ok(script_outcome(vec![plan])), None);
    harness.settle();
    harness.leave_editor();
    harness.app.apply(Action::GridKeys(tab));
    harness.settle();
    (harness, tab)
}

#[test]
fn mysql_s_analyzed_plan_draws_as_a_tree() {
    for look in Look::ALL {
        let (mut harness, _tab) = ran_on_mysql(look, mysql_cell(MYSQL_ANALYZE));
        // The scan on c is the sixth line: bring it into view.
        for _ in 0..5 {
            harness.press(Key::ArrowDown, Modifiers::NONE);
        }
        let said = |text: &str| {
            if look.terminal {
                text.to_lowercase()
            } else {
                text.to_owned()
            }
        };
        for text in [
            "Table scan".to_owned(),
            "on c".to_owned(),
            "Inner hash join".to_owned(),
            "86% of time".to_owned(),
            "10× off".to_owned(),
            "1,102 ms".to_owned(),
            "1,287 ms".to_owned(),
            said("Execution"),
            // MySQL gives no estimate for the sort.
            "–".to_owned(),
        ] {
            assert!(
                shows(&mut harness, &text),
                "{text} in {}: {:?}",
                look.name,
                labels(&harness.settle())
            );
        }
        // MySQL reports no planning time and no buffers.
        assert!(!shows(&mut harness, &said("Planning")), "{}", look.name);
        assert!(!shows(&mut harness, &said("Buffers")), "{}", look.name);
        assert!(!harness.has("Row 1"), "{}", look.name);
    }
}

#[test]
fn mysql_s_raw_says_mysql_wrote_it() {
    let (mut harness, tab) = ran_on_mysql(Look::macos(), mysql_cell(MYSQL_ANALYZE));
    harness.press(Key::Num2, CONTROL_CMD);
    assert!(sql(&harness, tab).plan_view.raw);
    assert!(shows(
        &mut harness,
        "The plan as MySQL wrote it. Select to copy part of it."
    ));
    assert!(!shows(
        &mut harness,
        "The plan as PostgreSQL wrote it. Select to copy part of it."
    ));
}

#[test]
fn mysql_s_estimates_have_no_width_column() {
    for look in Look::ALL {
        let (mut harness, _tab) = ran_on_mysql(look, mysql_cell(MYSQL_TREE));
        for _ in 0..5 {
            harness.press(Key::ArrowDown, Modifiers::NONE);
        }
        let said = |text: &str| {
            if look.terminal {
                text.to_lowercase()
            } else {
                text.to_owned()
            }
        };
        for text in [
            said("Total cost"),
            said("Rows (est.)"),
            "48,211".to_owned(),
            "1,790".to_owned(),
            "55% of cost".to_owned(),
        ] {
            assert!(
                shows(&mut harness, &text),
                "{text} in {}: {:?}",
                look.name,
                labels(&harness.settle())
            );
        }
        assert!(!shows(&mut harness, &said("Width")), "{}", look.name);
    }
}

#[test]
fn mysql_s_details_say_what_was_guessed_found_and_written() {
    let (mut harness, tab) = ran_on_mysql(Look::macos(), mysql_cell(MYSQL_ANALYZE));
    for _ in 0..5 {
        harness.press(Key::ArrowDown, Modifiers::NONE);
    }
    harness.press(Key::Enter, Modifiers::NONE);
    assert_eq!(sql(&harness, tab).plan_view.details, Some(5));
    for text in [
        "Estimate",
        "cost 26,300 · rows 2,400,000",
        "Actual",
        "first row 0.29 ms · last row 1,102 ms · rows 2,400,000 · loops 1",
        "As written",
        "Table scan on c  (cost=26300 rows=2.4e+6) (actual time=0.29..1102 rows=2.4e+6 loops=1)",
    ] {
        assert!(
            shows(&mut harness, text),
            "{text}: {:?}",
            labels(&harness.settle())
        );
    }
    // The filter's condition, in its details.
    harness.press(Key::ArrowUp, Modifiers::NONE);
    harness.press(Key::Enter, Modifiers::NONE);
    assert!(shows(&mut harness, "Condition"));
}

#[test]
fn duckdb_s_analyzed_plan_says_its_total_time_and_what_it_read() {
    for look in Look::ALL {
        let (mut harness, _tab) = ran_duckdb(look, duckdb_rows("analyzed_plan", DUCKDB_ANALYZE));
        let said = |text: &str| {
            if look.terminal {
                text.to_lowercase()
            } else {
                text.to_owned()
            }
        };
        let read = if look.terminal { "read" } else { "Data read" };
        for text in [
            said("Total time"),
            "60 ms".to_owned(),
            read.to_owned(),
            "6.0 MB".to_owned(),
            "Hash Join".to_owned(),
            "order_items.parquet".to_owned(),
            "147 ms".to_owned(),
            "41% of time".to_owned(),
            said("Time (self)"),
        ] {
            let text = if look.terminal && text == "time (self)" {
                "self time".to_owned()
            } else {
                text
            };
            assert!(
                shows(&mut harness, &text),
                "{text} in {}: {:?}",
                look.name,
                labels(&harness.settle())
            );
        }
        assert!(!shows(&mut harness, &said("Planning")), "{}", look.name);
        assert!(!shows(&mut harness, &said("Buffers")), "{}", look.name);
        assert!(!harness.has("Row 1"), "{}", look.name);
    }
}

#[test]
fn duckdb_s_estimate_has_its_rows_alone() {
    for look in Look::ALL {
        let (mut harness, _tab) = ran_duckdb(look, duckdb_rows("physical_plan", DUCKDB_ESTIMATE));
        let said = |text: &str| {
            if look.terminal {
                text.to_lowercase()
            } else {
                text.to_owned()
            }
        };
        // The note names the button, as the boards do.
        let note = if look.terminal {
            "estimates only, nothing ran · duckdb gives no costs: nothing weighed or marked · explain analyze measures"
        } else {
            "Explain analyze runs it, measures each operation and rolls it back."
        };
        for text in [
            note.to_owned(),
            said("Estimated rows"),
            said("Rows (est.)"),
            "Read Parquet".to_owned(),
            "book_id, quantity · (price > 20.00)".to_owned(),
            "240,976".to_owned(),
        ] {
            assert!(
                shows(&mut harness, &text),
                "{text} in {}: {:?}",
                look.name,
                labels(&harness.settle())
            );
        }
        for text in [
            "Total cost",
            "Cost (self)",
            "Self cost",
            "Width",
            "Where the cost goes",
            "Cost",
        ] {
            assert!(!shows(&mut harness, &said(text)), "{text} in {}", look.name);
        }
        // Nothing weighed: nothing marked, nothing folded.
        assert!(
            !harness
                .painted
                .iter()
                .any(|(painted, _)| painted.contains("% of cost") || painted.contains("inside")),
            "{}",
            look.name
        );
    }
}

#[test]
fn raw_shows_duckdb_s_json_as_it_came() {
    for look in Look::ALL {
        let (mut harness, tab) = ran_duckdb(look, duckdb_rows("physical_plan", DUCKDB_ESTIMATE));
        let id = sql(&harness, tab).id;
        harness.app.apply(Action::PlanKey {
            tab,
            id,
            key: PlanKey::Raw,
        });
        harness.settle();
        let drawn = harness
            .painted
            .iter()
            .any(|(painted, _)| painted.contains("\"Estimated Cardinality\""));
        assert!(drawn, "{}", look.name);
        if !look.terminal {
            assert!(shows(
                &mut harness,
                "The plan as DuckDB wrote it, in JSON. Select to copy part of it."
            ));
        }
        harness.copied = None;
        if look.terminal {
            type_keys(&mut harness, "yy");
        } else {
            harness.copy(false);
        }
        assert_eq!(
            harness.copied.as_deref(),
            Some(DUCKDB_ESTIMATE),
            "{}",
            look.name
        );
    }
}

#[test]
fn duckdb_s_scan_details_are_written_in_the_reader_s_language() {
    for (locale, rows, scanned, groups, of, file) in [
        (
            crate::i18n::Locale::English,
            "Rows Scanned",
            "802,418",
            "Row Groups",
            "12 of 12",
            "File",
        ),
        (
            crate::i18n::Locale::Russian,
            "Строк просканировано",
            "802\u{a0}418",
            "Группы строк",
            "12 из 12",
            "Файл",
        ),
    ] {
        let (mut harness, tab) =
            ran_duckdb(Look::macos(), duckdb_rows("analyzed_plan", DUCKDB_ANALYZE));
        harness.app.locale = locale;
        let id = sql(&harness, tab).id;
        // The scan of order_items.parquet.
        for key in [PlanKey::At(4), PlanKey::Details] {
            harness.app.apply(Action::PlanKey { tab, id, key });
        }
        harness.finish_animations();
        assert_eq!(sql(&harness, tab).plan_view.details, Some(4));
        for text in [rows, scanned, groups, of, file, "order_items.parquet"] {
            assert!(
                shows(&mut harness, text),
                "{text} in {locale:?}: {:?}",
                labels(&harness.settle())
            );
        }
        // DuckDB's counts are its lines, not lines of their own.
        for text in [
            "row_groups_scanned",
            "total_row_groups_to_scan",
            "Total Files Read",
        ] {
            assert!(!shows(&mut harness, text), "{text} in {locale:?}");
        }
    }
}

const MARIADB_ANALYZE: &str =
    include_str!("../../crates/tabletist-db/fixtures/plans/mariadb_analyze.json");

/// MariaDB's answer to a typed ANALYZE FORMAT=JSON: one cell under
/// `ANALYZE`.
fn mariadb_cell(text: &str) -> StatementOutcome {
    StatementOutcome::Rows {
        columns: vec![ColumnMeta {
            name: "ANALYZE".to_owned(),
            type_name: "LONGTEXT".to_owned(),
            kind: ValueKind::Text,
        }],
        rows: vec![vec![Value::Text(text.into())]],
        truncated: false,
        origins: Vec::new(),
    }
}

#[test]
fn mariadb_s_analyzed_plan_draws_as_a_tree() {
    for look in Look::ALL {
        let (mut harness, _tab) = ran_on_mariadb(look, mariadb_cell(MARIADB_ANALYZE));
        let said = |text: &str| {
            if look.terminal {
                text.to_lowercase()
            } else {
                text.to_owned()
            }
        };
        for text in [
            "Sort".to_owned(),
            "Temporary table".to_owned(),
            "Nested loop".to_owned(),
            "Index range scan".to_owned(),
            "on c using kind_created".to_owned(),
            "Single-row index lookup".to_owned(),
            "on p using PRIMARY".to_owned(),
            said("Execution"),
            said("Pages"),
            "2,897".to_owned(),
            // Steps MariaDB does not time.
            "–".to_owned(),
        ] {
            assert!(
                shows(&mut harness, &text),
                "{text} in {}: {:?}",
                look.name,
                labels(&harness.settle())
            );
        }
        assert!(!shows(&mut harness, &said("Buffers")), "{}", look.name);
        assert!(!harness.has("Row 1"), "{}", look.name);
    }
}

const MARIADB_EXPLAIN: &str =
    include_str!("../../crates/tabletist-db/fixtures/plans/mariadb_explain.json");

#[test]
fn mariadb_s_estimates_draw_with_filtered_and_no_width() {
    for look in Look::ALL {
        // Its EXPLAIN FORMAT=JSON, as Explain sends it: one cell under
        // EXPLAIN.
        let StatementOutcome::Rows {
            mut columns,
            rows,
            truncated,
            origins,
        } = mariadb_cell(MARIADB_EXPLAIN)
        else {
            unreachable!()
        };
        columns[0].name = "EXPLAIN".to_owned();
        let cell = StatementOutcome::Rows {
            columns,
            rows,
            truncated,
            origins,
        };
        let (mut harness, _tab) =
            ran_on(look, "MariaDB 11.4.2", "EXPLAIN FORMAT=JSON SELECT 1", cell);
        let said = |text: &str| {
            if look.terminal {
                text.to_lowercase()
            } else {
                text.to_owned()
            }
        };
        for text in [
            said("Total cost"),
            said("Filtered"),
            "Nested loop".to_owned(),
            "on p using PRIMARY".to_owned(),
        ] {
            assert!(
                shows(&mut harness, &text),
                "{text} in {}: {:?}",
                look.name,
                labels(&harness.settle())
            );
        }
        for text in [said("Width"), said("Estimated rows"), said("Execution")] {
            assert!(!shows(&mut harness, &text), "{text} in {}", look.name);
        }
        assert!(!harness.has("Row 1"), "{}", look.name);
    }
}

#[test]
fn mariadb_s_details_say_what_a_table_read_and_kept() {
    let (mut harness, tab) = ran_on_mariadb(Look::macos(), mariadb_cell(MARIADB_ANALYZE));
    for _ in 0..3 {
        harness.press(Key::ArrowDown, Modifiers::NONE);
    }
    harness.press(Key::Enter, Modifiers::NONE);
    assert_eq!(sql(&harness, tab).plan_view.details, Some(3));
    for text in [
        "Index condition",
        "c.kind = 'ebook' and c.created_at >= '2026-09-20 15:43:49'",
        "Rows read",
        "963 · kept 100%",
        "Pages",
        "1,934",
    ] {
        assert!(
            shows(&mut harness, text),
            "{text}: {:?}",
            labels(&harness.settle())
        );
    }
}
