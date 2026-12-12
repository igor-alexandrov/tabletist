//! Settings › Changed on the sheet: what it lists, its resets, Undo and
//! Reset all, and the pane Settings opens on.

use crate::changed::ChangedRow;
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
    let row = rows[0];
    let next = harness.app.settings.keys.record(layout, row, "f5");
    harness.app.change_settings(|settings| settings.keys = next);
    harness.app.apply(Action::ShowSettings);
    harness
        .app
        .apply(Action::ShowSettingsPane(SettingsPane::Changed));
    harness
        .app
        .apply(Action::ResetChangedRow(ChangedRow::Key(row)));
    assert!(!harness.app.keymap.changed(layout, row));
    harness
        .app
        .apply(Action::UndoChangedRow(ChangedRow::Key(row)));
    assert!(harness.app.keymap.changed(layout, row));
}

#[test]
fn reset_all_resets_every_listed_row_but_the_language_the_look_and_the_switch() {
    let mut harness = changed_two();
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
    // The look stays as the person set it.
    assert!(settings.look.is_some());
    // The rows stay listed, with an Undo's place held for the visit.
    assert!(page(&harness).kept.contains(&ChangedRow::Key(row)));
}

#[test]
fn cancel_leaves_everything_as_it_was() {
    let mut harness = changed_two();
    harness.app.apply(Action::ResetSettings);
    harness.app.apply(Action::ConfirmResetSettings(false));
    assert_eq!(harness.app.settings.page_size, 500);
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
