//! Settings › Changed on the sheet: what it lists, its resets, Undo and
//! Reset all, and the pane Settings opens on.

use crate::changed::ChangedRow;
use crate::keymap::{Keymap, Layout};
use crate::model::{Action, ChangedPage, Dialog, SettingsPane};
use crate::settings::{OptionId, OptionValue, Settings, Timestamps};
use crate::testing::Harness;
use crate::theme::Look;

/// A sheet with two options changed, on the Changed pane.
fn changed_two() -> Harness {
    let mut harness = Harness::new();
    harness.set_look(Look::macos());
    harness
        .app
        .apply(Action::SetOption(OptionValue::PageSize(500)));
    harness
        .app
        .apply(Action::SetOption(OptionValue::Timestamps(Timestamps::Full)));
    harness.app.apply(Action::ShowSettings);
    harness
        .app
        .apply(Action::ShowSettingsPane(SettingsPane::Changed));
    harness.settle();
    harness
}

fn page(harness: &Harness) -> &ChangedPage {
    match &harness.app.dialog {
        Some(Dialog::Settings(dialog)) => &dialog.changed,
        _ => panic!("Settings is not open"),
    }
}

#[test]
fn a_reset_puts_the_option_back_and_keeps_its_row_with_an_undo() {
    let mut harness = changed_two();
    let row = ChangedRow::Option(OptionId::PageSize);
    harness.app.apply(Action::ResetChangedRow(row));
    assert_eq!(
        harness.app.settings.page_size,
        Settings::default().page_size
    );
    assert!(page(&harness).kept.contains(&row));
    harness.app.apply(Action::UndoChangedRow(row));
    assert_eq!(harness.app.settings.page_size, 500);
    // Undo puts back that row alone.
    assert_eq!(harness.app.settings.timestamps, Timestamps::Full);
    assert!(page(&harness).undo.is_empty());
}

#[test]
fn another_pane_ends_the_visit() {
    let mut harness = changed_two();
    harness
        .app
        .apply(Action::ResetChangedRow(ChangedRow::Option(
            OptionId::PageSize,
        )));
    harness
        .app
        .apply(Action::ShowSettingsPane(SettingsPane::General));
    assert_eq!(page(&harness), &ChangedPage::default());
}

#[test]
fn a_shortcut_s_reset_and_undo_touch_that_row_alone() {
    let mut harness = Harness::new();
    harness.set_look(Look::macos());
    let layout = harness.app.layout();
    let rows = harness.app.keymap.rows(layout);
    let (row, other) = free_rows(&harness, &rows);
    let next = harness.app.settings.keys.record(layout, row, "f5");
    let next = next.record(layout, other, "f8");
    harness.app.change_settings(|settings| settings.keys = next);
    harness.app.apply(Action::ShowSettings);
    harness
        .app
        .apply(Action::ShowSettingsPane(SettingsPane::Changed));
    harness
        .app
        .apply(Action::ResetChangedRow(ChangedRow::Key(row)));
    assert!(!harness.app.keymap.changed(layout, row));
    assert!(harness.app.keymap.changed(layout, other));
    harness
        .app
        .apply(Action::UndoChangedRow(ChangedRow::Key(row)));
    assert!(harness.app.keymap.changed(layout, row));
    assert!(harness.app.keymap.changed(layout, other));
}

/// Two rows that take a key of the person's.
fn free_rows(
    harness: &Harness,
    rows: &[crate::keymap::Row],
) -> (crate::keymap::Row, crate::keymap::Row) {
    let layout = harness.app.layout();
    let mut free = rows.iter().copied().filter(|row| {
        let (_, refused) = crate::keymap::Keymap::with(
            layout,
            &crate::keymap::Overrides::default().record(layout, *row, "f8"),
        );
        refused.is_empty()
    });
    (free.next().unwrap(), free.next().unwrap())
}

#[test]
fn undo_leaves_a_key_another_row_was_given_since_the_reset() {
    let mut harness = Harness::new();
    harness.set_look(Look::macos());
    let layout = harness.app.layout();
    let rows = harness.app.keymap.rows(layout);
    let (row, other) = free_rows(&harness, &rows);
    let next = harness.app.settings.keys.record(layout, row, "f5");
    harness.app.change_settings(|settings| settings.keys = next);
    harness.app.apply(Action::ShowSettings);
    harness
        .app
        .apply(Action::ShowSettingsPane(SettingsPane::Changed));
    harness
        .app
        .apply(Action::ResetChangedRow(ChangedRow::Key(row)));
    let next = harness.app.settings.keys.record(layout, other, "f5");
    harness.app.change_settings(|settings| settings.keys = next);
    harness
        .app
        .apply(Action::UndoChangedRow(ChangedRow::Key(row)));
    assert!(!harness.app.keymap.keys_of(layout, row).contains(&"f5"));
    assert!(harness.app.keymap.keys_of(layout, other).contains(&"f5"));
}

#[test]
fn a_reset_that_cannot_go_all_the_way_still_has_an_undo() {
    let (mut harness, row, other, default) = partly_reset();
    let layout = harness.app.layout();
    assert!(
        harness.app.keymap.changed(layout, row),
        "a default stays unbound"
    );
    assert!(
        page(&harness)
            .undo
            .iter()
            .any(|(of, _)| *of == ChangedRow::Key(row))
    );
    // The row still differs: its keys stay shown, not what it is back to,
    // and its Undo is offered.
    let tree = harness.settle();
    assert!(
        !crate::testing::labels(&tree)
            .iter()
            .any(|label| label.starts_with("Back to")),
        "{:?}",
        crate::testing::labels(&tree)
    );
    harness.click("Undo");
    assert!(harness.app.keymap.keys_of(layout, row).contains(&"f5"));
    // The default the other row was given stays with it.
    assert!(harness.app.keymap.keys_of(layout, other).contains(&default));
    assert!(!harness.app.keymap.keys_of(layout, row).contains(&default));
}

/// On Changed, a shortcut row customised to F5 and reset while another
/// row holds its default: it still differs, and has an Undo. The row, the
/// other row and the default it holds.
fn partly_reset() -> (
    Harness,
    crate::keymap::Row,
    crate::keymap::Row,
    &'static str,
) {
    let mut harness = Harness::new();
    harness.set_look(Look::macos());
    let layout = harness.app.layout();
    let rows = harness.app.keymap.rows(layout);
    let (row, other) = free_rows(&harness, &rows);
    let default = harness.app.keymap.keys_of(layout, row)[0];
    let next = harness.app.settings.keys.record(layout, row, "f5");
    harness.app.change_settings(|settings| settings.keys = next);
    harness.app.apply(Action::ShowSettings);
    harness
        .app
        .apply(Action::ShowSettingsPane(SettingsPane::Changed));
    // Reset: the row's own default key is given to another row first.
    let reset = harness.app.settings.keys.reset(layout, row);
    let taken = reset.record(layout, other, default);
    harness
        .app
        .change_settings(|settings| settings.keys = taken);
    // The custom key is already gone from the row here, so put it back
    // and take the default from the other row's side instead.
    let again = harness.app.settings.keys.record(layout, row, "f5");
    harness
        .app
        .change_settings(|settings| settings.keys = again);
    harness
        .app
        .apply(Action::ResetChangedRow(ChangedRow::Key(row)));
    (harness, row, other, default)
}

#[test]
fn a_key_recorded_on_a_row_that_still_differs_takes_its_undo_away() {
    let (mut harness, row, other, _) = partly_reset();
    let layout = harness.app.layout();
    let undone = |harness: &Harness| {
        page(harness)
            .undo
            .iter()
            .any(|(of, _)| *of == ChangedRow::Key(row))
    };
    // Another row's keys changed: the Undo stands.
    let elsewhere = harness.app.settings.keys.record(layout, other, "f9");
    harness
        .app
        .change_settings(|settings| settings.keys = elsewhere);
    assert!(undone(&harness));
    // A key recorded on the row: its Undo would take it away, and goes.
    let recorded = harness.app.settings.keys.record(layout, row, "f8");
    harness
        .app
        .change_settings(|settings| settings.keys = recorded);
    assert!(!undone(&harness));
    assert!(harness.app.keymap.keys_of(layout, row).contains(&"f8"));
    assert!(harness.app.keymap.changed(layout, row));
}

#[test]
fn a_change_of_how_much_history_is_kept_puts_its_question_away() {
    let mut harness = Harness::new();
    harness.set_look(Look::macos());
    harness
        .app
        .apply(Action::SetOption(OptionValue::HistoryKeep(10_000)));
    harness.app.apply(Action::ShowSettings);
    harness
        .app
        .apply(Action::ShowSettingsPane(SettingsPane::Changed));
    // Reset's question, then a number picked in the row's menu: the
    // question was asked of 10,000, and an answer changes nothing.
    harness
        .app
        .apply(Action::ResetChangedRow(ChangedRow::Option(
            OptionId::HistoryKeep,
        )));
    assert!(history_question(&harness).is_some());
    harness
        .app
        .apply(Action::SetOption(OptionValue::PageSize(500)));
    assert!(history_question(&harness).is_some(), "another row");
    harness
        .app
        .apply(Action::SetOption(OptionValue::HistoryKeep(10)));
    assert_eq!(history_question(&harness), None);
    harness.app.apply(Action::AnswerHistoryQuestion(true));
    assert_eq!(harness.app.settings.history_keep, 10);
    // Don't keep asks whether to delete what is kept; kept again, that
    // question goes too.
    harness
        .app
        .apply(Action::SetOption(OptionValue::HistoryKeep(0)));
    assert_eq!(
        history_question(&harness),
        Some(crate::model::HistoryQuestion::Forget)
    );
    harness
        .app
        .apply(Action::SetOption(OptionValue::HistoryKeep(1_000)));
    assert_eq!(history_question(&harness), None);
}

#[test]
fn an_option_set_back_to_its_default_by_its_control_has_an_undo() {
    let mut harness = changed_two();
    let row = ChangedRow::Option(OptionId::PageSize);
    harness.app.apply(Action::SetOption(OptionValue::PageSize(
        Settings::default().page_size,
    )));
    assert!(page(&harness).kept.contains(&row));
    assert!(page(&harness).undo.iter().any(|(of, _)| *of == row));
    harness.app.apply(Action::UndoChangedRow(row));
    assert_eq!(harness.app.settings.page_size, 500);
}

#[test]
fn reset_all_resets_every_listed_row_but_the_language_the_look_and_the_switch() {
    let mut harness = changed_two();
    let language = crate::settings::Language::Fixed(crate::i18n::Locale::Russian);
    harness
        .app
        .change_settings(|settings| settings.language = language);
    harness
        .app
        .change_settings(|settings| settings.look = Some(crate::settings::LookChoice::Omarchy));
    let layout = harness.app.layout();
    let row = harness.app.keymap.rows(layout)[0];
    let next = harness.app.settings.keys.record(layout, row, "f5");
    harness.app.change_settings(|settings| settings.keys = next);
    harness.app.apply(Action::ResetSettings);
    harness.app.apply(Action::ConfirmResetSettings(true));
    let settings = &harness.app.settings;
    assert_eq!(settings.page_size, Settings::default().page_size);
    assert_eq!(settings.timestamps, Settings::default().timestamps);
    assert!(!harness.app.keymap.changed(layout, row));
    // The language and the look stay as the person set them.
    assert_eq!(settings.language, language);
    assert_eq!(settings.look, Some(crate::settings::LookChoice::Omarchy));
    // The rows stay listed, and each one reset has an Undo: Reset all
    // leaves one per row, on purpose.
    assert!(page(&harness).kept.contains(&ChangedRow::Key(row)));
    let undone: Vec<ChangedRow> = page(&harness).undo.iter().map(|(row, _)| *row).collect();
    for wanted in [
        ChangedRow::Option(OptionId::PageSize),
        ChangedRow::Option(OptionId::Timestamps),
        ChangedRow::Key(row),
    ] {
        assert!(undone.contains(&wanted), "{wanted:?}");
    }
    assert!(!undone.contains(&ChangedRow::Option(OptionId::Look)));
}

#[test]
fn cancel_leaves_everything_as_it_was() {
    let mut harness = changed_two();
    harness.app.apply(Action::ResetSettings);
    harness.app.apply(Action::ConfirmResetSettings(false));
    assert_eq!(harness.app.settings.page_size, 500);
    assert_eq!(harness.app.settings.timestamps, Timestamps::Full);
}

#[test]
fn settings_opens_on_changed_when_something_differs_and_on_general_when_not() {
    let shown = |harness: &Harness| match &harness.app.dialog {
        Some(Dialog::Settings(dialog)) => dialog.pane,
        _ => panic!("Settings is not open"),
    };
    let mut harness = Harness::new();
    harness.set_look(Look::macos());
    harness.app.apply(Action::ShowSettings);
    assert_eq!(shown(&harness), SettingsPane::General);
    harness.app.apply(Action::CloseDialog);
    harness
        .app
        .apply(Action::SetOption(OptionValue::PageSize(500)));
    harness.app.apply(Action::ShowSettings);
    assert_eq!(shown(&harness), SettingsPane::Changed);
    assert_eq!(
        page(&harness).kept,
        vec![ChangedRow::Option(OptionId::PageSize)]
    );
    // The Omarchy look has no Changed pane until run 2.
    harness.app.apply(Action::CloseDialog);
    harness.set_look(Look::omarchy());
    harness.app.apply(Action::ShowSettings);
    assert_eq!(shown(&harness), SettingsPane::General);
    // Asked for there, the pane is not shown either.
    harness
        .app
        .apply(Action::ShowSettingsPane(SettingsPane::Changed));
    assert_eq!(shown(&harness), SettingsPane::General);
    harness.app.apply(Action::CloseDialog);
    harness
        .app
        .apply(Action::ShowSettingsPane(SettingsPane::Changed));
    assert!(harness.app.dialog.is_none());
}

#[test]
fn changed_is_the_first_item_of_the_nav_and_says_its_count() {
    let mut harness = changed_two();
    let tree = harness.settle();
    let role = egui::accesskit::Role::Button;
    let changed = crate::testing::bounds(&tree, "Changed, 2", role).unwrap();
    let general = crate::testing::bounds(&tree, "General", role).unwrap();
    assert!(changed.bottom() <= general.top(), "{changed:?} {general:?}");
    harness.app.apply(Action::ResetSettings);
    harness.app.apply(Action::ConfirmResetSettings(true));
    // With nothing changed, it is named without a count.
    let tree = harness.settle();
    assert!(crate::testing::bounds(&tree, "Changed", role).is_some());
    assert!(!harness.has("Changed, 2"));
}

#[test]
fn the_pane_lists_each_changed_setting_with_its_control_default_and_reset() {
    let mut harness = changed_two();
    // Each row's control, named as in its own pane.
    assert!(harness.has("Timestamps"));
    // Its reset button, named with what it resets to.
    assert!(harness.has("Reset Rows per page to 1,000"));
    harness.click("Reset Rows per page to 1,000");
    assert_eq!(
        harness.app.settings.page_size,
        Settings::default().page_size
    );
    // It stays, without its reset, with Undo.
    assert!(harness.has("Rows per page"));
    assert!(!harness.has("Reset Rows per page to 1,000"));
    assert!(harness.has("Undo"));
    harness.click("Undo");
    assert_eq!(harness.app.settings.page_size, 500);
}

#[test]
fn a_row_s_control_changes_the_setting_in_place() {
    let mut harness = changed_two();
    harness.click("Timestamps: To the second");
    assert_eq!(harness.app.settings.timestamps, Timestamps::Second);
    // Back at its default, the row stays until another pane shows.
    assert!(harness.has("Undo"));
    assert!(harness.has("Changed, 1"));
    harness.click("General");
    harness.click("Changed, 1");
    assert!(!harness.has("Undo"));
}

#[test]
fn open_general_shows_that_pane() {
    let mut harness = changed_two();
    harness.click("Open General");
    let Some(Dialog::Settings(dialog)) = &harness.app.dialog else {
        panic!("Settings is not open")
    };
    assert_eq!(dialog.pane, SettingsPane::General);
}

#[test]
fn with_nothing_changed_it_says_so_and_reset_all_is_off() {
    let mut harness = Harness::new();
    harness.set_look(Look::macos());
    harness.app.apply(Action::ShowSettings);
    harness
        .app
        .apply(Action::ShowSettingsPane(SettingsPane::Changed));
    assert!(harness.has("Every setting is at its default"));
    harness.click("Reset all…");
    let Some(Dialog::Settings(dialog)) = &harness.app.dialog else {
        panic!("Settings is not open")
    };
    assert!(!dialog.resetting);
}

#[test]
fn reset_all_asks_in_the_footer_and_escape_answers_no() {
    let mut harness = changed_two();
    harness.click("Reset all…");
    assert!(harness.has("Reset 2 changed settings to their defaults?"));
    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    assert_eq!(harness.app.settings.page_size, 500);
    assert_eq!(harness.app.settings.timestamps, Timestamps::Full);
    assert!(!harness.has("Reset 2 changed settings to their defaults?"));
    harness.click("Reset all…");
    harness.click("Reset 2");
    assert_eq!(
        harness.app.settings.page_size,
        Settings::default().page_size
    );
}

#[test]
fn reset_all_names_what_it_leaves() {
    // The agents' server switch, turned on in the app: the sheet stays as
    // it is drawn on every OS, which a look set away from the OS's own
    // would switch. The look's words are the formatter's test, in
    // `settings::sheet`.
    let mut harness = changed_two();
    harness
        .app
        .change_settings(|settings| settings.mcp_enabled = true);
    assert!(harness.app.agents_on());
    harness.click("Reset all…");
    assert!(harness.has("Agents stay as they are."));
    assert!(harness.has("Reset 2 changed settings to their defaults?"));
    harness.click("Reset 2");
    let settings = &harness.app.settings;
    assert_eq!(settings.page_size, Settings::default().page_size);
    assert!(settings.mcp_enabled);
    assert!(!harness.app.look.terminal, "the sheet is still drawn");
}

#[test]
fn reset_all_leaves_how_much_query_history_is_kept() {
    // Brought down to its default, the history's limit would delete saved
    // queries no Undo brings back: Reset all says it leaves it, and does.
    let mut harness = changed_two();
    harness
        .app
        .apply(Action::SetOption(OptionValue::HistoryKeep(10_000)));
    harness.settle();
    harness.click("Reset all…");
    assert!(harness.has("Query history stays as it is."));
    assert!(harness.has("Reset 2 changed settings to their defaults?"));
    harness.click("Reset 2");
    assert_eq!(harness.app.settings.history_keep, 10_000);
    assert_eq!(
        harness.app.settings.page_size,
        Settings::default().page_size
    );
    // Its own row still lists it, and resets it.
    assert!(harness.has("Keep query history"));
}

#[test]
fn what_reset_all_leaves_is_said_on_a_line_under_its_question() {
    let mut harness = changed_two();
    harness
        .app
        .change_settings(|settings| settings.mcp_enabled = true);
    harness.click("Reset all…");
    let tree = harness.settle();
    let label = egui::accesskit::Role::Label;
    let question =
        crate::testing::bounds(&tree, "Reset 2 changed settings to their defaults?", label)
            .expect("the question");
    let held =
        crate::testing::bounds(&tree, "Agents stay as they are.", label).expect("what it leaves");
    // Under the question, from where it starts: not on its line.
    assert!(
        held.top() >= question.bottom(),
        "{held:?} under {question:?}"
    );
    assert!(
        (held.left() - question.left()).abs() < 1.0,
        "{held:?} from {question:?}"
    );
    // Nothing it leaves, nothing under it: the footer keeps its one line.
    harness.click("Cancel");
    harness
        .app
        .change_settings(|settings| settings.mcp_enabled = false);
    harness.click("Reset all…");
    assert!(!harness.has("Agents stay as they are."));
}

#[test]
fn a_shortcut_row_records_a_new_key() {
    let mut harness = Harness::new();
    harness.set_look(Look::macos());
    let layout = harness.app.layout();
    let rows = harness.app.keymap.rows(layout);
    let (row, _) = free_rows(&harness, &rows);
    let next = harness.app.settings.keys.record(layout, row, "f5");
    harness.app.change_settings(|settings| settings.keys = next);
    harness.app.apply(Action::ShowSettings);
    let tree = harness.settle();
    let caps = crate::testing::labels(&tree)
        .into_iter()
        .find(|label| {
            label.starts_with("Shortcut for ") && label.ends_with("Press Return to record.")
        })
        .expect("the row's caps");
    harness.click(&caps);
    let Some(Dialog::Settings(dialog)) = &harness.app.dialog else {
        panic!("Settings is not open")
    };
    assert!(dialog.keyboard.recording.is_some());
    harness.press(egui::Key::F8, egui::Modifiers::NONE);
    assert!(harness.app.keymap.keys_of(layout, row).contains(&"f8"));
}

#[test]
fn theme_picked_back_to_system_stops_counting_and_has_an_undo() {
    let mut harness = Harness::new();
    harness.set_look(Look::macos());
    harness.app.apply(Action::SetOption(OptionValue::Theme(
        crate::settings::ThemeChoice::Dark,
    )));
    harness.app.apply(Action::ShowSettings);
    assert!(harness.has("Changed, 1"));
    harness.app.apply(Action::SetOption(OptionValue::Theme(
        crate::settings::ThemeChoice::System,
    )));
    // The file says `system`, which the look draws by default.
    let tree = harness.settle();
    let button = egui::accesskit::Role::Button;
    assert!(crate::testing::bounds(&tree, "Changed", button).is_some());
    assert!(!harness.has("Changed, 1"));
    let row = ChangedRow::Option(OptionId::Theme);
    assert!(page(&harness).undo.iter().any(|(of, _)| *of == row));
    assert!(harness.has("Undo"));
}

/// The name of the node that has the keyboard.
fn focused(harness: &mut Harness) -> Option<String> {
    let tree = harness.settle();
    tree.nodes
        .iter()
        .find(|(id, _)| *id == tree.focus)
        .and_then(|(_, node)| node.label().map(str::to_owned))
}

#[test]
fn the_keyboard_goes_back_to_reset_all_once_its_question_is_answered() {
    let mut harness = changed_two();
    harness.click("Reset all…");
    harness.click("Cancel");
    assert_eq!(focused(&mut harness).as_deref(), Some("Reset all…"));
    harness.click("Reset all…");
    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    assert_eq!(focused(&mut harness).as_deref(), Some("Reset all…"));
    harness.click("Reset all…");
    harness.click("Reset 2");
    assert_eq!(focused(&mut harness).as_deref(), Some("Reset all…"));
}

#[test]
fn a_narrow_window_drops_the_default_column_and_wraps_the_labels() {
    let open = |size: egui::Vec2| {
        let mut harness = Harness::with_size(size);
        harness.set_look(Look::macos());
        let flipped = Settings::default()
            .flipped(OptionId::ProductionReadOnly)
            .unwrap();
        harness.app.apply(Action::SetOption(flipped));
        harness.app.apply(Action::ShowSettings);
        harness.settle();
        harness
    };
    assert!(open(egui::vec2(1280.0, 800.0)).has("Default"));
    let mut harness = open(egui::vec2(860.0, 700.0));
    assert!(!harness.has("Default"));
    // The label, wrapped in its column, ends before its switch starts.
    let label = "New production connections open read-only";
    let tree = harness.settle();
    let mut places: Vec<egui::Rect> = tree
        .nodes
        .iter()
        .filter(|(_, node)| node.label() == Some(label) || node.value() == Some(label))
        .filter_map(|(_, node)| node.bounds())
        .map(|rect| {
            egui::Rect::from_min_max(
                egui::pos2(rect.x0 as f32, rect.y0 as f32),
                egui::pos2(rect.x1 as f32, rect.y1 as f32),
            )
        })
        .collect();
    places.sort_by(|a, b| a.left().total_cmp(&b.left()));
    let [words, switch] = places[..] else {
        panic!("the label and its switch: {places:?}")
    };
    assert!(words.right() <= switch.left(), "{words:?} {switch:?}");
    // On two lines.
    assert!(words.height() > 20.0, "{words:?}");
}

#[test]
fn a_look_switched_from_changed_lands_on_a_pane_the_new_look_lists() {
    let mut harness = changed_two();
    assert_eq!(shown_pane(&harness), SettingsPane::Changed);
    // As the Interface row's Omarchy segment sets it.
    harness.app.apply(Action::SetOption(OptionValue::Look(Some(
        crate::settings::LookChoice::Omarchy,
    ))));
    for _ in 0..20 {
        if harness.app.look.terminal {
            break;
        }
        harness.settle();
    }
    assert!(
        harness.app.look.terminal,
        "the window took the terminal look"
    );
    harness.settle();
    let pane = shown_pane(&harness);
    assert!(SettingsPane::listed_in(true).contains(&pane), "{pane:?}");
    assert_eq!(pane, SettingsPane::Appearance);
    // The visit ended with the pane.
    assert_eq!(page(&harness), &ChangedPage::default());
    harness.press(egui::Key::J, egui::Modifiers::NONE);
    harness.press(egui::Key::K, egui::Modifiers::NONE);
}

#[test]
fn moving_the_cursor_on_a_pane_of_no_rows_does_nothing() {
    let mut harness = changed_two();
    harness.app.apply(Action::MoveSettingsRow(1));
    harness.app.apply(Action::MoveSettingsRow(-1));
    match &harness.app.dialog {
        Some(Dialog::Settings(dialog)) => assert_eq!(dialog.row, 0),
        _ => panic!("Settings is not open"),
    }
}

fn shown_pane(harness: &Harness) -> SettingsPane {
    match &harness.app.dialog {
        Some(Dialog::Settings(dialog)) => dialog.pane,
        _ => panic!("Settings is not open"),
    }
}

#[test]
fn reset_all_leaves_the_lines_of_a_row_this_layout_has_none_of() {
    use crate::keymap::Overrides;
    let mut harness = Harness::new();
    harness.set_look(Look::macos());
    let layout = harness.app.layout();
    let defaults = Keymap::default();
    let mac = defaults.rows(layout);
    // A row of Omarchy's keymap that the Mac's has not, which takes F8.
    let elsewhere = defaults
        .rows(Layout::Omarchy)
        .into_iter()
        .filter(|row| !mac.contains(row))
        .find(|row| {
            let (_, refused) = Keymap::with(
                Layout::Omarchy,
                &Overrides::default().record(Layout::Omarchy, *row, "f8"),
            );
            refused.is_empty()
        })
        .expect("a row of Omarchy's alone");
    let (row, _) = free_rows(&harness, &mac);
    let next = harness
        .app
        .settings
        .keys
        .record(Layout::Omarchy, elsewhere, "f8")
        .record(layout, row, "f5");
    harness.app.change_settings(|settings| settings.keys = next);
    let theirs = |harness: &Harness| {
        harness
            .app
            .settings
            .keys
            .binds
            .iter()
            .filter(|bind| bind.command == elsewhere.command && bind.scope == elsewhere.scope)
            .cloned()
            .collect::<Vec<_>>()
    };
    let before = theirs(&harness);
    assert!(before.iter().any(|bind| bind.keys == "f8"), "{before:?}");
    harness.app.apply(Action::ShowSettings);
    harness.app.apply(Action::ResetSettings);
    harness.app.apply(Action::ConfirmResetSettings(true));
    assert!(
        !harness.app.keymap.changed(layout, row),
        "the listed row is reset"
    );
    assert_eq!(
        theirs(&harness),
        before,
        "the other layout's row keeps its line"
    );
}

/// Two rows of one scope with one default key each, and the keys with each
/// given the other's.
fn swapped_rows(
    harness: &Harness,
) -> (
    crate::keymap::Row,
    crate::keymap::Row,
    crate::keymap::Overrides,
) {
    let layout = harness.app.layout();
    let rows = harness.app.keymap.rows(layout);
    // Two rows of one scope with one key each, each given the other's.
    let swapped = |one: crate::keymap::Row, other: crate::keymap::Row| {
        let mine = crate::keymap::defaults(layout, one)[0];
        let theirs = crate::keymap::defaults(layout, other)[0];
        crate::keymap::Overrides::default()
            .record(layout, one, theirs)
            .record(layout, other, mine)
    };
    let (one, other) = rows
        .iter()
        .flat_map(|one| rows.iter().map(move |other| (*one, *other)))
        .find(|(one, other)| {
            if one == other
                || one.scope != other.scope
                || crate::keymap::defaults(layout, *one).len() != 1
                || crate::keymap::defaults(layout, *other).len() != 1
            {
                return false;
            }
            let next = swapped(*one, *other);
            let (keymap, refused) = crate::keymap::Keymap::with(layout, &next);
            refused.is_empty() && keymap.changed(layout, *one) && keymap.changed(layout, *other)
        })
        .expect("two rows that swap");
    (one, other, swapped(one, other))
}

#[test]
fn reset_all_gives_two_rows_that_swapped_their_defaults_back() {
    let mut harness = Harness::new();
    harness.set_look(Look::macos());
    let layout = harness.app.layout();
    let (one, other, next) = swapped_rows(&harness);
    harness.app.change_settings(|settings| settings.keys = next);
    assert!(harness.app.keymap.changed(layout, one));
    assert!(harness.app.keymap.changed(layout, other));
    harness.app.apply(Action::ShowSettings);
    harness.app.apply(Action::ResetSettings);
    harness.app.apply(Action::ConfirmResetSettings(true));
    assert!(!harness.app.keymap.changed(layout, one));
    assert!(!harness.app.keymap.changed(layout, other));
}

#[test]
fn undo_sets_an_option_back_as_its_control_does() {
    let question = |harness: &Harness| match &harness.app.dialog {
        Some(Dialog::Settings(dialog)) => dialog.history_question,
        _ => panic!("Settings is not open"),
    };
    let mut harness = Harness::new();
    harness.set_look(Look::macos());
    harness.app.apply(Action::ShowSettings);
    harness
        .app
        .apply(Action::SetOption(OptionValue::HistoryKeep(0)));
    harness.app.apply(Action::AnswerHistoryQuestion(false));
    harness
        .app
        .apply(Action::ShowSettingsPane(SettingsPane::Changed));
    let row = ChangedRow::Option(OptionId::HistoryKeep);
    // What Don't keep left may be more than the default keeps: asked.
    harness.app.apply(Action::ResetChangedRow(row));
    assert_eq!(harness.app.settings.history_keep, 0);
    assert_eq!(
        question(&harness),
        Some(crate::model::HistoryQuestion::Shorten {
            keep: Settings::default().history_keep,
            undo: false
        })
    );
    harness.app.apply(Action::AnswerHistoryQuestion(true));
    assert_eq!(
        harness.app.settings.history_keep,
        Settings::default().history_keep
    );
    assert_eq!(question(&harness), None);
    // Back to Don't keep: it asks whether to delete what is kept, as the
    // row's control does, and the Undo is spent.
    harness.app.apply(Action::UndoChangedRow(row));
    assert_eq!(harness.app.settings.history_keep, 0);
    assert_eq!(
        question(&harness),
        Some(crate::model::HistoryQuestion::Forget)
    );
    assert!(page(&harness).undo.iter().all(|(of, _)| *of != row));
}

#[test]
fn the_keyboard_goes_from_a_reset_to_its_undo_and_back() {
    let mut harness = changed_two();
    let reset = |name: &Option<String>| {
        name.as_deref()
            .is_some_and(|name| name.starts_with("Reset Rows per page to"))
    };
    for _ in 0..60 {
        if reset(&focused(&mut harness)) {
            break;
        }
        harness.press(egui::Key::Tab, egui::Modifiers::NONE);
    }
    assert!(reset(&focused(&mut harness)), "{:?}", focused(&mut harness));
    harness.press(egui::Key::Space, egui::Modifiers::NONE);
    assert_eq!(
        harness.app.settings.page_size,
        Settings::default().page_size
    );
    assert_eq!(focused(&mut harness).as_deref(), Some("Undo"));
    harness.press(egui::Key::Space, egui::Modifiers::NONE);
    assert_eq!(harness.app.settings.page_size, 500);
    assert!(reset(&focused(&mut harness)), "{:?}", focused(&mut harness));
}

#[test]
fn reset_all_stops_a_recording_so_escape_answers_its_question() {
    let mut harness = Harness::new();
    harness.set_look(Look::macos());
    let layout = harness.app.layout();
    let rows = harness.app.keymap.rows(layout);
    let (row, _) = free_rows(&harness, &rows);
    let next = harness.app.settings.keys.record(layout, row, "f5");
    harness.app.change_settings(|settings| settings.keys = next);
    harness.app.apply(Action::ShowSettings);
    let tree = harness.settle();
    let caps = crate::testing::labels(&tree)
        .into_iter()
        .find(|label| {
            label.starts_with("Shortcut for ") && label.ends_with("Press Return to record.")
        })
        .expect("the row's caps");
    harness.click(&caps);
    let recording = |harness: &Harness| match &harness.app.dialog {
        Some(Dialog::Settings(dialog)) => (dialog.keyboard.recording.is_some(), dialog.resetting),
        _ => panic!("Settings is not open"),
    };
    assert_eq!(recording(&harness), (true, false));
    harness.click("Reset all…");
    assert_eq!(recording(&harness), (false, true));
    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    assert_eq!(recording(&harness), (false, false));
    // Nothing was reset, and Esc was not recorded.
    assert!(harness.app.keymap.keys_of(layout, row).contains(&"f5"));
}

#[test]
fn undo_is_not_offered_while_reset_all_asks() {
    let mut harness = changed_two();
    harness
        .app
        .apply(Action::ResetChangedRow(ChangedRow::Option(
            OptionId::PageSize,
        )));
    harness.settle();
    assert!(harness.has("Undo"));
    harness.click("Reset all…");
    assert!(!harness.has("Undo"));
    harness.click("Cancel");
    assert!(harness.has("Undo"));
}

#[test]
fn the_other_ways_in_keep_their_pane_while_something_differs() {
    let open = |action: Action| {
        let mut harness = Harness::new();
        harness.set_look(Look::macos());
        harness
            .app
            .apply(Action::SetOption(OptionValue::PageSize(500)));
        harness.app.apply(action);
        harness.settle();
        match &harness.app.dialog {
            Some(Dialog::Settings(dialog)) => Some(dialog.pane),
            _ => None,
        }
    };
    assert_eq!(
        open(Action::ShowSettingsPane(SettingsPane::Editor)),
        Some(SettingsPane::Editor)
    );
    assert_eq!(
        open(Action::ShowSetting(OptionId::Indent)),
        Some(SettingsPane::Editor)
    );
    // `:update`, and Check for Updates in the menu.
    assert_eq!(open(Action::ShowUpdates), Some(SettingsPane::Updates));
    let agents = open(Action::ShowAgentSettings);
    if crate::endpoint::AVAILABLE {
        assert_eq!(agents, Some(SettingsPane::Agents));
    } else {
        assert_eq!(agents, None);
    }
}

#[test]
fn an_edit_made_outside_keeps_the_visit_s_rows_listed() {
    let mut harness = changed_two();
    let from_disk = |harness: &mut Harness, text: String| {
        harness
            .app
            .apply(Action::Backend(crate::backend::Event::SettingsFile {
                text,
                own: false,
            }));
        harness.settle();
    };
    // Timestamps set back in the file: its row stays, dimmed, with no Undo.
    let text: String = harness
        .app
        .settings_file
        .text
        .lines()
        .filter(|line| !line.trim_start().starts_with("timestamps"))
        .map(|line| format!("{line}\n"))
        .collect();
    from_disk(&mut harness, text.clone());
    assert_eq!(
        harness.app.settings.timestamps,
        Settings::default().timestamps
    );
    let row = ChangedRow::Option(OptionId::Timestamps);
    assert!(page(&harness).kept.contains(&row));
    assert!(page(&harness).undo.iter().all(|(of, _)| *of != row));
    assert!(harness.has("Back to To the second"));
    assert!(harness.has("Changed, 1"));
    // A setting changed in the file is listed, and stays once set back.
    from_disk(
        &mut harness,
        format!("{text}\n[editor.typing]\nindent = 4\n"),
    );
    let indent = ChangedRow::Option(OptionId::Indent);
    assert_ne!(harness.app.settings.indent, Settings::default().indent);
    assert!(harness.has("Changed, 2"));
    from_disk(&mut harness, text);
    assert_eq!(harness.app.settings.indent, Settings::default().indent);
    assert!(page(&harness).kept.contains(&indent));
    assert!(harness.has("Changed, 1"));
}

#[test]
fn the_ai_assistant_s_switch_is_listed_under_its_pane_and_resets() {
    let mut harness = Harness::new();
    harness.set_look(Look::macos());
    harness
        .app
        .apply(Action::SetOption(OptionValue::AiEnabled(false)));
    harness.app.apply(Action::ShowSettings);
    harness.settle();
    let Some(Dialog::Settings(dialog)) = &harness.app.dialog else {
        panic!("Settings is not open")
    };
    assert_eq!(dialog.pane, SettingsPane::Changed);
    assert!(harness.has("Changed, 1"));
    assert!(harness.has("Open AI assistant"));
    harness.click("Reset Use the AI assistant to On");
    assert!(harness.app.settings.ai_enabled);
    assert!(harness.has("Undo"));
    // The key and the model are no settings with a default: the pane
    // lists none of them, and Reset all leaves them as a reset does.
    assert!(!harness.has("API key"));
}

#[test]
fn the_data_font_s_size_is_listed_and_reset_as_a_row_of_its_own() {
    let size = crate::settings::FontSizes::of(false).all()[0];
    let open = |look: Look| {
        let mut harness = Harness::new();
        harness.set_look(look);
        harness
            .app
            .apply(Action::SetOption(OptionValue::FontSize(Some(size))));
        harness.app.apply(Action::SetOption(OptionValue::Font(Some(
            "JetBrains Mono".to_owned(),
        ))));
        harness.app.apply(Action::ShowSettings);
        harness.settle();
        harness
    };
    let resets = |harness: &mut Harness, what: &str| {
        let tree = harness.settle();
        crate::testing::labels(&tree)
            .into_iter()
            .filter(|label| label.starts_with(&format!("Reset {what} to ")))
            .count()
    };
    // macOS: the face and the size, each a row, each with its control.
    let mut harness = open(Look::macos());
    assert!(harness.has("Changed, 2"));
    assert_eq!(resets(&mut harness, "Data font"), 1);
    assert_eq!(resets(&mut harness, "Data font size"), 1);
    let tree = harness.settle();
    let menus = tree
        .nodes
        .iter()
        .filter(|(_, node)| {
            node.role() == egui::accesskit::Role::ComboBox && node.label() == Some("Data font size")
        })
        .count();
    assert_eq!(menus, 1, "the face's row has no size menu of its own");
    // Reset all resets the size with the rest.
    harness.click("Reset all…");
    harness.click("Reset 2");
    assert_eq!(harness.app.settings.font_size, None);
    assert_eq!(harness.app.settings.font, None);
    // Windows draws data in the interface's face: the size alone.
    let mut harness = open(Look::standard());
    assert!(harness.has("Changed, 1"));
    assert_eq!(resets(&mut harness, "Data font"), 0);
    assert_eq!(resets(&mut harness, "Data font size"), 1);
    let tree = harness.settle();
    let reset = crate::testing::labels(&tree)
        .into_iter()
        .find(|label| label.starts_with("Reset Data font size to "))
        .unwrap();
    harness.click(&reset);
    assert_eq!(harness.app.settings.font_size, None);
}

#[cfg(any(unix, windows))]
#[test]
fn a_server_turned_on_in_the_file_and_held_is_not_counted() {
    let mut harness = Harness::new();
    harness.set_look(Look::macos());
    let text = Settings {
        mcp_enabled: true,
        ..harness.app.settings.clone()
    }
    .to_toml();
    harness
        .app
        .apply(Action::Backend(crate::backend::Event::SettingsFile {
            text,
            own: false,
        }));
    assert!(harness.app.settings.mcp_enabled);
    assert!(!harness.app.agents_on(), "the turn-on is held");
    // The switch shows Off, its default: nothing differs.
    harness.app.apply(Action::ShowSettings);
    assert_eq!(shown_pane(&harness), SettingsPane::General);
    assert!(harness.has("Changed"));
    assert!(!harness.has("Changed, 1"));
    harness.app.apply(Action::CloseDialog);
    // Kept, the server is on: its switch is listed.
    let held = harness.app.agents_held.clone();
    harness.app.apply(Action::KeepAgentChanges(held));
    assert!(harness.app.agents_on());
    harness.app.apply(Action::ShowSettings);
    assert_eq!(shown_pane(&harness), SettingsPane::Changed);
    assert!(harness.has("Changed, 1"));
    assert!(harness.has("Open Agents & CLI"));
}

#[test]
fn undo_after_reset_all_gives_two_swapped_rows_their_keys_back() {
    let mut harness = Harness::new();
    harness.set_look(Look::macos());
    let layout = harness.app.layout();
    let (one, other, next) = swapped_rows(&harness);
    let mine = crate::keymap::defaults(layout, one)[0];
    let theirs = crate::keymap::defaults(layout, other)[0];
    harness.app.change_settings(|settings| settings.keys = next);
    harness.app.apply(Action::ShowSettings);
    harness.app.apply(Action::ResetSettings);
    harness.app.apply(Action::ConfirmResetSettings(true));
    assert!(!harness.app.keymap.changed(layout, one));
    assert!(!harness.app.keymap.changed(layout, other));
    // The first takes its key back from the other, which is at its
    // default only for the reset: the other differs again.
    harness
        .app
        .apply(Action::UndoChangedRow(ChangedRow::Key(one)));
    assert_eq!(harness.app.keymap.keys_of(layout, one), [theirs]);
    assert!(harness.app.keymap.changed(layout, other));
    assert!(
        page(&harness)
            .undo
            .iter()
            .all(|(of, _)| *of != ChangedRow::Key(one))
    );
    // Its Undo is offered, though it differs, and puts its key back.
    harness
        .app
        .apply(Action::UndoChangedRow(ChangedRow::Key(other)));
    assert_eq!(harness.app.keymap.keys_of(layout, one), [theirs]);
    assert_eq!(harness.app.keymap.keys_of(layout, other), [mine]);
    assert!(page(&harness).undo.is_empty());
}

#[test]
fn an_undo_that_would_put_nothing_back_is_kept() {
    let mut harness = Harness::new();
    harness.set_look(Look::macos());
    let layout = harness.app.layout();
    let rows = harness.app.keymap.rows(layout);
    let (row, other) = free_rows(&harness, &rows);
    let next = harness.app.settings.keys.record(layout, row, "f5");
    harness.app.change_settings(|settings| settings.keys = next);
    harness.app.apply(Action::ShowSettings);
    harness
        .app
        .apply(Action::ResetChangedRow(ChangedRow::Key(row)));
    // F5 is given to another row since: it stays with that row, and the
    // Undo, which puts nothing back, stays.
    let next = harness.app.settings.keys.record(layout, other, "f5");
    harness.app.change_settings(|settings| settings.keys = next);
    let keys = harness.app.settings.keys.clone();
    harness
        .app
        .apply(Action::UndoChangedRow(ChangedRow::Key(row)));
    assert_eq!(harness.app.settings.keys, keys);
    assert!(
        page(&harness)
            .undo
            .iter()
            .any(|(of, _)| *of == ChangedRow::Key(row))
    );
}

/// `harness`'s settings changed by `change`, as an edit made outside writes
/// them to the file, read.
fn edited_outside(harness: &mut Harness, change: impl FnOnce(&mut Settings)) {
    let mut settings = harness.app.settings.clone();
    change(&mut settings);
    harness
        .app
        .apply(Action::Backend(crate::backend::Event::SettingsFile {
            text: settings.to_toml(),
            own: false,
        }));
    harness.settle();
}

fn asking(harness: &Harness) -> bool {
    match &harness.app.dialog {
        Some(Dialog::Settings(dialog)) => dialog.resetting,
        _ => panic!("Settings is not open"),
    }
}

#[test]
fn an_edit_made_outside_that_changes_what_reset_all_resets_puts_its_question_away() {
    let mut harness = changed_two();
    harness.click("Reset all…");
    assert!(harness.has("Reset 2 changed settings to their defaults?"));
    // A value changed, still away from its default: the same rows.
    edited_outside(&mut harness, |settings| settings.page_size = 2_000);
    assert!(asking(&harness));
    assert!(harness.has("Reset 2 changed settings to their defaults?"));
    // One set back: the question named it, and goes.
    edited_outside(&mut harness, |settings| {
        settings.timestamps = Settings::default().timestamps;
    });
    assert!(!asking(&harness));
    assert!(!harness.has("Reset 2 changed settings to their defaults?"));
    assert_eq!(harness.app.settings.page_size, 2_000);
    // Asked again, it names the rows of now.
    harness.click("Reset all…");
    assert!(harness.has("Reset 1 changed setting to its default?"));
}

#[test]
fn an_edit_made_outside_spends_the_undo_of_a_row_it_changes() {
    let mut harness = changed_two();
    let size = ChangedRow::Option(OptionId::PageSize);
    let stamps = ChangedRow::Option(OptionId::Timestamps);
    harness.app.apply(Action::ResetChangedRow(size));
    harness.app.apply(Action::ResetChangedRow(stamps));
    let undone = |harness: &Harness, row| page(harness).undo.iter().any(|(of, _)| *of == row);
    assert!(undone(&harness, size) && undone(&harness, stamps));
    edited_outside(&mut harness, |settings| settings.page_size = 2_000);
    assert!(!undone(&harness, size));
    // A row the edit left as it was keeps its Undo.
    assert!(undone(&harness, stamps));
    // Back at the default from the file: no Undo of 500 comes back.
    edited_outside(&mut harness, |settings| {
        settings.page_size = Settings::default().page_size;
    });
    assert!(!undone(&harness, size));
    assert_eq!(
        harness.app.settings.page_size,
        Settings::default().page_size
    );
}

#[test]
fn a_shortcut_s_caps_record_nothing_while_reset_all_asks() {
    let mut harness = Harness::new();
    harness.set_look(Look::macos());
    let layout = harness.app.layout();
    let rows = harness.app.keymap.rows(layout);
    let (row, _) = free_rows(&harness, &rows);
    let next = harness.app.settings.keys.record(layout, row, "f5");
    harness.app.change_settings(|settings| settings.keys = next);
    harness.app.apply(Action::ShowSettings);
    let tree = harness.settle();
    let caps = crate::testing::labels(&tree)
        .into_iter()
        .find(|label| {
            label.starts_with("Shortcut for ") && label.ends_with("Press Return to record.")
        })
        .expect("the row's caps");
    let recording = |harness: &Harness| match &harness.app.dialog {
        Some(Dialog::Settings(dialog)) => dialog.keyboard.recording.is_some(),
        _ => panic!("Settings is not open"),
    };
    harness.click("Reset all…");
    harness.click(&caps);
    assert!(!recording(&harness));
    assert!(asking(&harness));
    // Esc answers the question, and is not recorded.
    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(!asking(&harness));
    assert!(harness.app.keymap.keys_of(layout, row).contains(&"f5"));
    // Once it is answered, the caps record again.
    harness.click(&caps);
    assert!(recording(&harness));
}

#[test]
fn a_row_too_narrow_for_its_label_beside_its_control_is_stacked() {
    // The sheet at its least width, as in a window narrower than 610
    // points: the smallest window at a large interface scale.
    let open = |size: egui::Vec2| {
        let mut harness = Harness::with_size(size);
        harness.set_look(Look::macos());
        harness.app.apply(Action::SetOption(OptionValue::OnLaunch(
            crate::settings::Launch::Connections,
        )));
        harness.app.apply(Action::ShowSettings);
        harness.settle();
        harness
    };
    let places = |harness: &mut Harness| {
        let label = "On launch";
        let tree = harness.settle();
        let rect = |node: &egui::accesskit::Node| {
            node.bounds().map(|rect| {
                egui::Rect::from_min_max(
                    egui::pos2(rect.x0 as f32, rect.y0 as f32),
                    egui::pos2(rect.x1 as f32, rect.y1 as f32),
                )
            })
        };
        let named = |node: &egui::accesskit::Node| {
            node.label() == Some(label) || node.value() == Some(label)
        };
        let menu = tree
            .nodes
            .iter()
            .find(|(_, node)| named(node) && node.role() == egui::accesskit::Role::ComboBox)
            .and_then(|(_, node)| rect(node))
            .expect("the row's menu");
        let words = tree
            .nodes
            .iter()
            .find(|(_, node)| named(node) && node.role() != egui::accesskit::Role::ComboBox)
            .and_then(|(_, node)| rect(node))
            .expect("the row's label");
        let reset = crate::testing::labels(&tree)
            .into_iter()
            .find(|name| name.starts_with("Reset On launch to "))
            .and_then(|name| crate::testing::bounds(&tree, &name, egui::accesskit::Role::Button))
            .expect("the row's reset");
        (words, menu, reset)
    };
    let mut harness = open(egui::vec2(600.0, 700.0));
    let (words, menu, reset) = places(&mut harness);
    assert!(!words.intersects(menu), "{words:?} {menu:?}");
    // The label on a line of its own, the menu and the reset on the next.
    assert!(words.bottom() <= menu.top(), "{words:?} {menu:?}");
    assert!(menu.right() <= reset.left(), "{menu:?} {reset:?}");
    assert!((menu.center().y - reset.center().y).abs() < 2.0);
    assert!(!harness.has("Value"));
    // Where there is room, the columns stay: the label beside its menu.
    let mut harness = open(egui::vec2(1280.0, 800.0));
    let (words, menu, _) = places(&mut harness);
    assert!(words.right() <= menu.left(), "{words:?} {menu:?}");
    assert!(harness.has("Value"));
}

#[test]
fn a_reset_that_keeps_fewer_queries_asks_first() {
    use crate::backend::{Command, HistoryCommand};
    let question = |harness: &Harness| match &harness.app.dialog {
        Some(Dialog::Settings(dialog)) => dialog.history_question,
        _ => panic!("Settings is not open"),
    };
    let trimmed = |harness: &Harness| {
        harness
            .app
            .backend
            .sent
            .iter()
            .any(|command| matches!(command, Command::History(HistoryCommand::Trim { .. })))
    };
    let mut harness = Harness::new();
    harness.set_look(Look::macos());
    harness
        .app
        .apply(Action::SetOption(OptionValue::HistoryKeep(10_000)));
    harness.app.apply(Action::ShowSettings);
    harness
        .app
        .apply(Action::ShowSettingsPane(SettingsPane::Changed));
    harness.app.backend.sent.clear();
    let row = ChangedRow::Option(OptionId::HistoryKeep);
    // Asked: nothing is trimmed or set yet, and Cancel leaves it all.
    harness.app.apply(Action::ResetChangedRow(row));
    harness.settle();
    assert!(harness.has("Keep only the last 1,000 queries of each connection?"));
    assert!(harness.has("The older ones are deleted for good."));
    assert_eq!(harness.app.settings.history_keep, 10_000);
    assert!(!trimmed(&harness));
    harness.click("Cancel");
    assert_eq!(question(&harness), None);
    assert_eq!(harness.app.settings.history_keep, 10_000);
    assert!(!trimmed(&harness));
    // Reset: the default is kept from now on, and the row has its Undo.
    harness.app.apply(Action::ResetChangedRow(row));
    harness.settle();
    harness.click("Reset");
    assert_eq!(question(&harness), None);
    assert_eq!(
        harness.app.settings.history_keep,
        Settings::default().history_keep
    );
    assert!(trimmed(&harness));
    assert!(page(&harness).undo.iter().any(|(of, _)| *of == row));
}

#[test]
fn the_history_question_is_read_whole_in_a_narrow_window() {
    let question = "Keep only the last 1,000 queries of each connection?";
    let loss = "The older ones are deleted for good.";
    let row = ChangedRow::Option(OptionId::HistoryKeep);
    for width in [1280.0, 720.0, 560.0] {
        let mut harness = Harness::with_size(egui::vec2(width, 700.0));
        harness.set_look(Look::macos());
        harness
            .app
            .apply(Action::SetOption(OptionValue::HistoryKeep(10_000)));
        harness.app.apply(Action::ShowSettings);
        harness
            .app
            .apply(Action::ShowSettingsPane(SettingsPane::Changed));
        harness.settle();
        harness.app.apply(Action::ResetChangedRow(row));
        let tree = harness.settle();
        let label = egui::accesskit::Role::Label;
        // The pane's left edge, which its title and its footer start from.
        let about = "Every setting that differs from its default, from all panes. Change one here or reset it.";
        let pane = crate::testing::bounds(&tree, about, label)
            .expect("the pane's words")
            .left();
        // A screen reader is told all of it.
        let said: Vec<String> = crate::testing::labels(&tree)
            .into_iter()
            .filter(|text| text.contains(question) || text.contains(loss))
            .collect();
        let all = said.join(" ");
        assert!(
            all.contains(question) && all.contains(loss),
            "{width}: {said:?}"
        );
        // And all of it is painted, uncut, inside the footer: from the
        // pane's left to Cancel's right, which ends the footer.
        let (_, cancel, _) = harness
            .clipped_text
            .iter()
            .find(|(text, ..)| text == "Cancel")
            .expect("Cancel");
        let right = cancel.right();
        let painted: Vec<_> = harness
            .clipped_text
            .iter()
            .filter(|(text, ..)| text.contains(question) || text.contains(loss))
            .collect();
        let all = painted
            .iter()
            .map(|(text, ..)| text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        assert!(
            all.contains(question) && all.contains(loss),
            "{width}: {painted:?}"
        );
        for (text, place, clip) in painted {
            assert!(
                clip.contains_rect(*place),
                "{width}: {text} at {place:?}, cut to {clip:?}"
            );
            assert!(
                place.left() >= pane - 1.0 && place.right() <= right + 1.0,
                "{width}: {text} at {place:?}, the footer from {pane} to {right}"
            );
        }
    }
}

#[test]
fn an_undo_that_keeps_fewer_queries_asks_first() {
    use crate::backend::{Command, HistoryCommand};
    let question = |harness: &Harness| match &harness.app.dialog {
        Some(Dialog::Settings(dialog)) => dialog.history_question,
        _ => panic!("Settings is not open"),
    };
    let trimmed = |harness: &Harness| {
        harness
            .app
            .backend
            .sent
            .iter()
            .any(|command| matches!(command, Command::History(HistoryCommand::Trim { .. })))
    };
    let mut harness = Harness::new();
    harness.set_look(Look::macos());
    harness
        .app
        .apply(Action::SetOption(OptionValue::HistoryKeep(100)));
    harness.app.apply(Action::ShowSettings);
    harness
        .app
        .apply(Action::ShowSettingsPane(SettingsPane::Changed));
    // Up to the default keeps more: nothing to ask.
    let row = ChangedRow::Option(OptionId::HistoryKeep);
    harness.app.apply(Action::ResetChangedRow(row));
    assert_eq!(question(&harness), None);
    assert_eq!(
        harness.app.settings.history_keep,
        Settings::default().history_keep
    );
    // Back down deletes what was kept since: asked, and Cancel keeps it
    // all, the Undo with it.
    harness.app.backend.sent.clear();
    harness.app.apply(Action::UndoChangedRow(row));
    harness.settle();
    assert_eq!(
        question(&harness),
        Some(crate::model::HistoryQuestion::Shorten {
            keep: 100,
            undo: true
        })
    );
    assert!(harness.has("Keep only the last 100 queries of each connection?"));
    assert_eq!(
        harness.app.settings.history_keep,
        Settings::default().history_keep
    );
    assert!(!trimmed(&harness));
    harness.click("Cancel");
    assert_eq!(question(&harness), None);
    assert!(!trimmed(&harness));
    assert!(page(&harness).undo.iter().any(|(of, _)| *of == row));
    // Undo, answered in the footer: it is undone, and the history
    // trimmed.
    harness.app.apply(Action::UndoChangedRow(row));
    harness.click_lowest("Undo");
    assert_eq!(question(&harness), None);
    assert_eq!(harness.app.settings.history_keep, 100);
    assert!(trimmed(&harness));
}

/// Settings on Changed with 10,000 statements kept, asked whether a reset
/// of Keep query history may keep fewer.
fn asked_to_shorten() -> Harness {
    let mut harness = Harness::new();
    harness.set_look(Look::macos());
    harness
        .app
        .apply(Action::SetOption(OptionValue::HistoryKeep(10_000)));
    harness.app.apply(Action::ShowSettings);
    harness
        .app
        .apply(Action::ShowSettingsPane(SettingsPane::Changed));
    harness.settle();
    let row = ChangedRow::Option(OptionId::HistoryKeep);
    harness.app.apply(Action::ResetChangedRow(row));
    harness.settle();
    harness
}

fn history_question(harness: &Harness) -> Option<crate::model::HistoryQuestion> {
    match &harness.app.dialog {
        Some(Dialog::Settings(dialog)) => dialog.history_question,
        _ => panic!("Settings is not open"),
    }
}

#[test]
fn escape_answers_the_history_question_no_and_leaves_settings_open() {
    let mut harness = asked_to_shorten();
    assert!(history_question(&harness).is_some());
    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    assert_eq!(history_question(&harness), None);
    assert_eq!(harness.app.settings.history_keep, 10_000);
    assert_eq!(
        page(&harness).kept,
        vec![ChangedRow::Option(OptionId::HistoryKeep)]
    );
}

#[test]
fn showing_another_pane_s_setting_puts_the_history_question_away() {
    let mut harness = asked_to_shorten();
    harness.app.apply(Action::ShowSetting(OptionId::PageSize));
    assert_eq!(history_question(&harness), None);
    harness.app.apply(Action::AnswerHistoryQuestion(true));
    assert_eq!(harness.app.settings.history_keep, 10_000);
}

#[test]
fn an_undo_back_to_don_t_keep_asks_whole_in_a_narrow_window() {
    let question = "History is off. Delete the statements it kept on this computer?";
    let row = ChangedRow::Option(OptionId::HistoryKeep);
    for width in [1280.0, 720.0] {
        let mut harness = Harness::with_size(egui::vec2(width, 700.0));
        harness.set_look(Look::macos());
        harness
            .app
            .apply(Action::SetOption(OptionValue::HistoryKeep(0)));
        harness.app.apply(Action::AnswerHistoryQuestion(false));
        harness.app.apply(Action::ShowSettings);
        harness
            .app
            .apply(Action::ShowSettingsPane(SettingsPane::Changed));
        harness.app.apply(Action::ResetChangedRow(row));
        harness.app.apply(Action::AnswerHistoryQuestion(true));
        harness.app.apply(Action::UndoChangedRow(row));
        assert_eq!(
            history_question(&harness),
            Some(crate::model::HistoryQuestion::Forget)
        );
        harness.settle();
        let (_, keep, _) = harness
            .clipped_text
            .iter()
            .find(|(text, ..)| text == "Keep")
            .expect("Keep")
            .clone();
        let about = "Every setting that differs from its default, from all panes. Change one here or reset it.";
        let (_, pane, _) = harness
            .clipped_text
            .iter()
            .find(|(text, ..)| text == about)
            .expect("the pane's words")
            .clone();
        let (text, place, clip) = harness
            .clipped_text
            .iter()
            .find(|(text, ..)| text.contains(question))
            .expect("the question")
            .clone();
        assert!(clip.contains_rect(place), "{width}: {text} at {place:?}");
        assert!(
            place.left() >= pane.left() - 1.0 && place.right() <= keep.right() + 1.0,
            "{width}: {text} at {place:?}, the footer from {pane:?} to {keep:?}"
        );
    }
}

#[test]
fn a_second_reset_that_changes_nothing_keeps_the_first_undo() {
    let mut harness = Harness::new();
    harness.set_look(Look::macos());
    let layout = harness.app.layout();
    let (one, _, next) = swapped_rows(&harness);
    harness
        .app
        .change_settings(|settings| settings.keys = next.clone());
    harness.app.apply(Action::ShowSettings);
    harness
        .app
        .apply(Action::ShowSettingsPane(SettingsPane::Changed));
    let row = ChangedRow::Key(one);
    harness.app.apply(Action::ResetChangedRow(row));
    // Its default key is the other row's: it still differs.
    assert!(harness.app.keymap.changed(layout, one));
    let after = harness.app.settings.keys.clone();
    harness.app.apply(Action::ResetChangedRow(row));
    assert_eq!(harness.app.settings.keys, after, "nothing more to reset");
    // Undo puts back what it had before the first reset.
    harness.app.apply(Action::UndoChangedRow(row));
    assert_eq!(
        harness.app.keymap.keys_of(layout, one),
        Keymap::with(layout, &next).0.keys_of(layout, one)
    );
}

#[test]
fn an_edit_made_outside_of_another_layout_s_line_takes_a_shortcut_s_undo_away() {
    use crate::keymap::Overrides;
    let mut harness = Harness::new();
    harness.set_look(Look::macos());
    let layout = harness.app.layout();
    let defaults = Keymap::default();
    // A row whose Omarchy keys an unbind takes and whose Mac keys it
    // leaves, and that takes F5 here.
    let row = defaults
        .rows(layout)
        .into_iter()
        .find(|row| {
            let unbound = Overrides::default().unbind(Layout::Omarchy, *row);
            let recorded = Overrides::default().record(layout, *row, "f5");
            Keymap::with(layout, &unbound).0.keys_of(layout, *row) == defaults.keys_of(layout, *row)
                && Keymap::with(Layout::Omarchy, &unbound)
                    .0
                    .keys_of(Layout::Omarchy, *row)
                    != defaults.keys_of(Layout::Omarchy, *row)
                && Keymap::with(layout, &recorded).1.is_empty()
        })
        .expect("a row with keys of Omarchy's own");
    let next = harness.app.settings.keys.record(layout, row, "f5");
    harness.app.change_settings(|settings| settings.keys = next);
    harness.app.apply(Action::ShowSettings);
    harness
        .app
        .apply(Action::ShowSettingsPane(SettingsPane::Changed));
    let changed = ChangedRow::Key(row);
    harness.app.apply(Action::ResetChangedRow(changed));
    assert!(page(&harness).undo.iter().any(|(of, _)| *of == changed));
    // The file, with the row's Omarchy keys unbound: the Mac's are as
    // they were.
    let reset = harness.app.settings.keys.clone();
    let edited = reset.unbind(Layout::Omarchy, row);
    harness
        .app
        .change_settings(|settings| settings.keys = edited.clone());
    let text = harness.app.settings_file.text.clone();
    harness
        .app
        .change_settings(|settings| settings.keys = reset);
    let before = harness.app.keymap.keys_of(layout, row);
    harness
        .app
        .apply(Action::Backend(crate::backend::Event::SettingsFile {
            text,
            own: false,
        }));
    harness.settle();
    assert_eq!(harness.app.settings.keys, edited);
    assert_eq!(harness.app.keymap.keys_of(layout, row), before);
    // Undo would put back the lines it had in every layout: it is gone.
    assert!(page(&harness).undo.iter().all(|(of, _)| *of != changed));
}

#[test]
fn an_edit_made_outside_of_how_much_history_is_kept_puts_its_question_away() {
    let from_disk = |harness: &mut Harness, text: String| {
        harness
            .app
            .apply(Action::Backend(crate::backend::Event::SettingsFile {
                text,
                own: false,
            }));
        harness.settle();
    };
    let row = ChangedRow::Option(OptionId::HistoryKeep);
    let mut harness = Harness::new();
    harness.set_look(Look::macos());
    harness
        .app
        .apply(Action::SetOption(OptionValue::HistoryKeep(100)));
    harness
        .app
        .apply(Action::SetOption(OptionValue::PageSize(500)));
    harness.app.apply(Action::ShowSettings);
    harness
        .app
        .apply(Action::ShowSettingsPane(SettingsPane::Changed));
    harness.app.apply(Action::ResetChangedRow(row));
    let text = |harness: &mut Harness, change: fn(&mut Settings)| {
        let mut settings = harness.app.settings.clone();
        change(&mut settings);
        settings.to_toml()
    };
    // Another row changed outside: the Undo's question stands.
    harness.app.apply(Action::UndoChangedRow(row));
    assert!(history_question(&harness).is_some());
    let other = text(&mut harness, |settings| settings.page_size = 250);
    from_disk(&mut harness, other);
    assert!(history_question(&harness).is_some());
    // How much is kept changed outside: the question is put away, and an
    // answer changes nothing.
    let kept = text(&mut harness, |settings| settings.history_keep = 10_000);
    from_disk(&mut harness, kept);
    assert_eq!(history_question(&harness), None);
    harness.app.apply(Action::AnswerHistoryQuestion(true));
    assert_eq!(harness.app.settings.history_keep, 10_000);
}
