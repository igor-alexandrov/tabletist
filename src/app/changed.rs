//! Settings › Changed: a row's reset and its Undo, the rows a visit keeps,
//! and Reset all.

use crate::app::App;
use crate::changed::{self, ChangedRow};
use crate::model::{Before, ChangedPage, Dialog, SettingsPane};

/// The row of Keep query history, whose reset and Undo can delete
/// statements.
const HISTORY_ROW: ChangedRow = ChangedRow::Option(crate::settings::OptionId::HistoryKeep);

impl App {
    /// The Changed page of the open Settings, while it shows that pane.
    fn changed_page(&mut self) -> Option<&mut ChangedPage> {
        match &mut self.dialog {
            Some(Dialog::Settings(dialog)) if dialog.pane == SettingsPane::Changed => {
                Some(&mut dialog.changed)
            }
            _ => None,
        }
    }

    /// The settings as the Changed pane compares them: the agents' server
    /// switch, and whether published queries' values are kept, as the app
    /// has them, as their controls show them. A turn-on in the file that
    /// the app holds leaves each Off.
    pub(crate) fn changed_settings(&self) -> crate::settings::Settings {
        let mut settings = self.settings.clone();
        settings.mcp_enabled = self.agents_on();
        settings.mcp_keep_published_values = self.keeps_values();
        settings
    }

    /// The rows that differ now, in this look.
    pub(crate) fn changed_rows(&self) -> Vec<ChangedRow> {
        let settings = self.changed_settings();
        changed::rows_now(&settings, &self.keymap, changed::Seen::of(&self.look))
    }

    /// The page a visit to `pane` starts with: on Changed, what differs
    /// now; on any other pane, nothing, which ends a visit.
    pub(crate) fn changed_visit(&self, pane: SettingsPane) -> ChangedPage {
        ChangedPage {
            kept: if pane == SettingsPane::Changed {
                self.changed_rows()
            } else {
                Vec::new()
            },
            undo: Vec::new(),
        }
    }

    /// Before the settings change while the pane shows: every row that
    /// differs now stays listed for the visit, so a row set back to its
    /// default doesn't leave from under the pointer. What `record_changed_undo`
    /// needs of the state before the write is returned.
    pub(crate) fn keep_changed_rows(&mut self) -> Option<Written> {
        self.changed_page()?;
        let now = self.changed_rows();
        let undone = self.undone_values();
        let page = self.changed_page()?;
        for row in &now {
            if !page.kept.contains(row) {
                page.kept.push(*row);
            }
        }
        Some(Written {
            rows: now,
            settings: self.changed_settings(),
            undone,
        })
    }

    /// What each row with an Undo has now.
    fn undone_values(&mut self) -> Vec<(ChangedRow, RowValue)> {
        let undone: Vec<ChangedRow> = self
            .changed_page()
            .map(|page| page.undo.iter().map(|(row, _)| *row).collect())
            .unwrap_or_default();
        undone
            .into_iter()
            .map(|row| (row, self.row_value(row)))
            .collect()
    }

    /// After a write: a row it changed loses its Undo, which would put back
    /// what the row had before an older change and take this one away, as
    /// a key recorded on a shortcut row that still differs after its reset
    /// would be. Then every row that differed before it and no longer does
    /// gets an Undo, with the value it had just before, whatever set it
    /// back (its reset, its control, Reset all).
    pub(crate) fn record_changed_undo(&mut self, before: Option<Written>) {
        let Some(Written {
            rows,
            settings: old,
            undone,
        }) = before
        else {
            return;
        };
        let stale: Vec<ChangedRow> = undone
            .into_iter()
            .filter(|(row, was)| self.row_value(*row) != *was)
            .map(|(row, _)| row)
            .collect();
        let now = self.changed_rows();
        let Some(page) = self.changed_page() else {
            return;
        };
        page.undo.retain(|(row, _)| !stale.contains(row));
        for row in rows.into_iter().filter(|row| !now.contains(row)) {
            let was = match row {
                ChangedRow::Option(option) => Before::Option(old.value(option)),
                ChangedRow::Key(_) => Before::Keys(old.keys.clone()),
            };
            page.undo.retain(|(of, _)| *of != row);
            page.undo.push((row, was));
        }
    }

    /// What a row has now, as the pane compares it: an option's value as
    /// the look shows it, a shortcut row's keys.
    fn row_value(&self, row: ChangedRow) -> RowValue {
        match row {
            ChangedRow::Option(option) => {
                let seen = changed::Seen::of(&self.look).settled(&self.changed_settings());
                RowValue::Option(seen.value(option))
            }
            // Its keys here, and its lines in every layout: an Undo puts
            // back all of them, so an edit of any of them takes it away.
            ChangedRow::Key(key_row) => RowValue::Keys(
                self.keymap.keys_of(self.layout(), key_row),
                self.settings.keys.lines_of(key_row),
            ),
        }
    }

    /// Before an edit made outside is applied, while the pane shows: what
    /// Reset all would reset, and what each row with an Undo has.
    pub(crate) fn before_reload(&mut self) -> Option<Reloaded> {
        self.changed_page()?;
        Some(Reloaded {
            resettable: changed::resettable(&self.changed_rows()),
            undone: self.undone_values(),
        })
    }

    /// Once it is applied: a row it changed loses its Undo, which would put
    /// back what the row had before an older change. Reset all…'s question,
    /// where the edit changed what it would reset, is put away: it named
    /// other rows. Asked again, it names those of now.
    pub(crate) fn after_reload(&mut self, before: Option<Reloaded>) {
        let Some(before) = before else {
            return;
        };
        let stale: Vec<ChangedRow> = before
            .undone
            .into_iter()
            .filter(|(row, was)| self.row_value(*row) != *was)
            .map(|(row, _)| row)
            .collect();
        let resettable = changed::resettable(&self.changed_rows());
        if let Some(page) = self.changed_page() {
            page.undo.retain(|(row, _)| !stale.contains(row));
        }
        if resettable != before.resettable
            && let Some(Dialog::Settings(dialog)) = &mut self.dialog
            && dialog.pane == SettingsPane::Changed
        {
            dialog.resetting = false;
        }
    }

    pub(crate) fn reset_changed_row(&mut self, row: ChangedRow) {
        if self.changed_page().is_none() {
            return;
        }
        let keep = crate::settings::Settings::default().history_keep;
        if row == HISTORY_ROW && self.trims_history(keep) {
            self.ask_to_shorten(keep, false);
            return;
        }
        self.reset_changed_row_now(row);
    }

    /// Whether keeping `keep` statements of each connection from now on
    /// deletes some that are kept, which nothing brings back: fewer than
    /// now, or after Don't keep, which leaves what was kept before until
    /// the person says to delete it.
    fn trims_history(&self, keep: u32) -> bool {
        let now = self.settings.history_keep;
        keep > 0 && (now == 0 || keep < now)
    }

    /// A reset of Keep query history, or its Undo, that would delete
    /// statements asks first, as Don't keep does.
    fn ask_to_shorten(&mut self, keep: u32, undo: bool) {
        if let Some(Dialog::Settings(dialog)) = &mut self.dialog {
            dialog.resetting = false;
            dialog.history_question = Some(crate::model::HistoryQuestion::Shorten { keep, undo });
        }
    }

    /// The reset of `row`, asked or not to be asked.
    pub(crate) fn reset_changed_row_now(&mut self, row: ChangedRow) {
        if self.changed_page().is_none() {
            return;
        }
        let layout = self.layout();
        let before = match row {
            ChangedRow::Option(option) => Before::Option(self.settings.value(option)),
            ChangedRow::Key(_) => Before::Keys(self.settings.keys.clone()),
        };
        let written = match row {
            ChangedRow::Option(option) => {
                let default = option.default_value();
                self.change_settings(|settings| default.set(settings))
            }
            ChangedRow::Key(key_row) => {
                let next = self.settings.keys.reset_free(layout, key_row);
                self.change_settings(|settings| settings.keys = next)
            }
        };
        // A reset that changed nothing, as a second one of a shortcut row
        // another row holds a default key of does, keeps the Undo of the
        // first: what the row had before it.
        let changed = match &before {
            Before::Option(was) => match row {
                ChangedRow::Option(option) => *was != self.settings.value(option),
                ChangedRow::Key(_) => true,
            },
            Before::Keys(was) => *was != self.settings.keys,
        };
        // The write records the Undo of a row that stops differing. A
        // shortcut row can still differ after its reset, where another row
        // has taken one of its default keys: its Undo is kept here.
        if written
            && changed
            && let Some(page) = self.changed_page()
        {
            page.undo.retain(|(of, _)| *of != row);
            page.undo.push((row, before));
        }
    }

    pub(crate) fn undo_changed_row(&mut self, row: ChangedRow) {
        if row == HISTORY_ROW {
            let undone = self.changed_page().and_then(|page| {
                page.undo
                    .iter()
                    .find(|(of, _)| *of == row)
                    .map(|(_, before)| before.clone())
            });
            if let Some(Before::Option(crate::settings::OptionValue::HistoryKeep(keep))) = undone
                && self.trims_history(keep)
            {
                self.ask_to_shorten(keep, true);
                return;
            }
        }
        self.undo_changed_row_now(row);
    }

    /// The Undo of `row`, asked or not to be asked.
    pub(crate) fn undo_changed_row_now(&mut self, row: ChangedRow) {
        let layout = self.layout();
        let Some(page) = self.changed_page() else {
            return;
        };
        let Some(at) = page.undo.iter().position(|(of, _)| *of == row) else {
            return;
        };
        let before = page.undo[at].1.clone();
        let others: Vec<(ChangedRow, Before)> = page
            .undo
            .iter()
            .filter(|(of, _)| *of != row)
            .cloned()
            .collect();
        // The other shortcut rows with an Undo: each is at its default for
        // this visit's reset of it, and gives a key of it back.
        let takeable: Vec<crate::keymap::Row> = page
            .undo
            .iter()
            .filter_map(|(of, _)| match of {
                ChangedRow::Key(key_row) if *of != row => Some(*key_row),
                _ => None,
            })
            .collect();
        let written = match (row, before) {
            // A pin is never listed in this run, and what it had is not
            // kept: `Theme::Pinned` holds the theme's name, the value only
            // that it was pinned. Its Undo would pin the theme Omarchy
            // shows now. Run 2 lists a pin and keeps its name for Undo.
            (
                ChangedRow::Option(_),
                Before::Option(crate::settings::OptionValue::Theme(
                    crate::settings::ThemeChoice::Pinned,
                )),
            ) => {
                debug_assert!(false, "a pinned theme has an Undo before run 2");
                false
            }
            // As the row's control sets it, with all that goes with it
            // (Don't keep asks whether to delete what is kept).
            (ChangedRow::Option(_), Before::Option(value)) => self.set_option(value),
            (ChangedRow::Key(key_row), Before::Keys(keys)) => {
                // A key another row was given since the reset stays with
                // it. An Undo that would put nothing back is kept.
                let next = self
                    .settings
                    .keys
                    .restore_taking(layout, key_row, &keys, &takeable);
                next != self.settings.keys && self.change_settings(|settings| settings.keys = next)
            }
            // A row's Undo always holds what its own kind of row had.
            _ => {
                debug_assert!(false, "an Undo of one kind of row holds another's");
                false
            }
        };
        // A write refused keeps its Undo. A question asked after the write
        // (Don't keep's) does not: the value is back already. The rows a
        // key was taken back from keep theirs, which gives it back.
        if written && let Some(page) = self.changed_page() {
            page.undo.retain(|(of, _)| *of != row);
            for (of, before) in others {
                if !page.undo.iter().any(|(kept, _)| *kept == of) {
                    page.undo.push((of, before));
                }
            }
        }
    }

    /// Reset all…, answered yes: every row listed, but the held-back
    /// options, back to its default, in one write. The lines of a shortcut
    /// row this layout has no row for stay as they are.
    pub(crate) fn reset_all_changed(&mut self) {
        let layout = self.layout();
        let rows = changed::resettable(&self.changed_rows());
        let key_rows: Vec<crate::keymap::Row> = rows
            .iter()
            .filter_map(|row| match row {
                ChangedRow::Key(key_row) => Some(*key_row),
                ChangedRow::Option(_) => None,
            })
            .collect();
        // Every listed row's lines go first, so two rows that hold each
        // other's defaults both get theirs back. Then a default that a row
        // not listed has taken stays unbound on the listed one, as a row's
        // own reset leaves it. A row's lines are its scope's and command's
        // in every layout's tables (`Overrides::reset`), as for a row's own
        // reset: a line of another layout's kind for a listed row goes too.
        let mut keys = self.settings.keys.clone();
        for row in &key_rows {
            keys = keys.reset(layout, *row);
        }
        for row in &key_rows {
            keys = keys.reset_free(layout, *row);
        }
        self.change_settings(|settings| {
            for row in &rows {
                if let ChangedRow::Option(option) = row {
                    option.default_value().set(settings);
                }
            }
            settings.keys = keys;
        });
    }
}

/// What a row has, as Settings › Changed compares it across an edit.
#[derive(PartialEq)]
enum RowValue {
    Option(crate::settings::OptionValue),
    Keys(
        Vec<&'static str>,
        (Vec<crate::keymap::Bind>, Vec<crate::keymap::Unbind>),
    ),
}

/// What the pane had before an edit made outside: the rows Reset all would
/// reset, and what each row with an Undo had.
pub(crate) struct Reloaded {
    resettable: Vec<ChangedRow>,
    undone: Vec<(ChangedRow, RowValue)>,
}

/// What a write in the app needs of the Changed pane from before it.
pub(crate) struct Written {
    /// The rows that differed.
    rows: Vec<ChangedRow>,
    /// The settings, as the pane compares them.
    settings: crate::settings::Settings,
    /// What each row with an Undo had.
    undone: Vec<(ChangedRow, RowValue)>,
}

/// The resets, Undo and Reset all without a frame. What the pane draws, and
/// what takes a click or a key, is tested in
/// `src/ui/changed_settings_tests.rs`.
#[cfg(test)]
mod changed_settings_tests {
    use super::App;
    use crate::changed::ChangedRow;
    use crate::keymap::{Keymap, Overrides, Row};
    use crate::model::{
        Action, ChangedPage, Dialog, HistoryQuestion, SettingsDialog, SettingsPane,
    };
    use crate::settings::{Language, LookChoice, OptionId, OptionValue, Settings, Timestamps};
    use crate::testing::app;
    use crate::theme::Look;

    /// An app at its defaults, in the macOS look.
    fn mac() -> (App, tempfile::TempDir) {
        let (mut app, dir) = app();
        app.look = Look::macos();
        (app, dir)
    }

    /// Two options changed, and Settings on the Changed pane.
    fn changed_two() -> (App, tempfile::TempDir) {
        let (mut app, dir) = mac();
        app.apply(Action::SetOption(OptionValue::PageSize(500)));
        app.apply(Action::SetOption(OptionValue::Timestamps(Timestamps::Full)));
        show_changed(&mut app);
        (app, dir)
    }

    fn show_changed(app: &mut App) {
        app.apply(Action::ShowSettings);
        app.apply(Action::ShowSettingsPane(SettingsPane::Changed));
    }

    fn dialog(app: &App) -> &SettingsDialog {
        match &app.dialog {
            Some(Dialog::Settings(dialog)) => dialog,
            _ => panic!("Settings is not open"),
        }
    }

    fn page(app: &App) -> &ChangedPage {
        &dialog(app).changed
    }

    fn question(app: &App) -> Option<HistoryQuestion> {
        dialog(app).history_question
    }

    /// The rows with an Undo.
    fn undone(app: &App) -> Vec<ChangedRow> {
        page(app).undo.iter().map(|(row, _)| *row).collect()
    }

    /// Changes the settings' keys to have `keys` recorded for `row`.
    fn record(app: &mut App, row: Row, keys: &'static str) {
        let next = app.settings.keys.record(app.layout(), row, keys);
        app.change_settings(|settings| settings.keys = next);
    }

    /// Two rows that take a key of the person's.
    fn free_rows(app: &App) -> (Row, Row) {
        let layout = app.layout();
        let mut free = app.keymap.rows(layout).into_iter().filter(|row| {
            let recorded = Overrides::default().record(layout, *row, "f8");
            Keymap::with(layout, &recorded).1.is_empty()
        });
        (free.next().unwrap(), free.next().unwrap())
    }

    #[test]
    fn a_reset_puts_the_option_back_and_keeps_its_row_with_an_undo() {
        let (mut app, _dir) = changed_two();
        let row = ChangedRow::Option(OptionId::PageSize);
        app.apply(Action::ResetChangedRow(row));
        assert_eq!(app.settings.page_size, Settings::default().page_size);
        assert!(page(&app).kept.contains(&row));
        app.apply(Action::UndoChangedRow(row));
        assert_eq!(app.settings.page_size, 500);
        // Undo puts back that row alone.
        assert_eq!(app.settings.timestamps, Timestamps::Full);
        assert!(page(&app).undo.is_empty());
    }

    #[test]
    fn another_pane_ends_the_visit() {
        let (mut app, _dir) = changed_two();
        app.apply(Action::ResetChangedRow(ChangedRow::Option(
            OptionId::PageSize,
        )));
        app.apply(Action::ShowSettingsPane(SettingsPane::General));
        assert_eq!(page(&app), &ChangedPage::default());
    }

    #[test]
    fn a_shortcut_s_reset_and_undo_touch_that_row_alone() {
        let (mut app, _dir) = mac();
        let layout = app.layout();
        let (row, other) = free_rows(&app);
        // Both in one write.
        let next = app.settings.keys.record(layout, row, "f5");
        let next = next.record(layout, other, "f8");
        app.change_settings(|settings| settings.keys = next);
        show_changed(&mut app);
        app.apply(Action::ResetChangedRow(ChangedRow::Key(row)));
        assert!(!app.keymap.changed(layout, row));
        assert!(app.keymap.changed(layout, other));
        app.apply(Action::UndoChangedRow(ChangedRow::Key(row)));
        assert!(app.keymap.changed(layout, row));
        assert!(app.keymap.changed(layout, other));
    }

    #[test]
    fn undo_leaves_a_key_another_row_was_given_since_the_reset() {
        let (mut app, _dir) = mac();
        let layout = app.layout();
        let (row, other) = free_rows(&app);
        record(&mut app, row, "f5");
        show_changed(&mut app);
        app.apply(Action::ResetChangedRow(ChangedRow::Key(row)));
        record(&mut app, other, "f5");
        app.apply(Action::UndoChangedRow(ChangedRow::Key(row)));
        assert!(!app.keymap.keys_of(layout, row).contains(&"f5"));
        assert!(app.keymap.keys_of(layout, other).contains(&"f5"));
    }

    #[test]
    fn a_change_of_how_much_history_is_kept_puts_its_question_away() {
        let (mut app, _dir) = mac();
        app.apply(Action::SetOption(OptionValue::HistoryKeep(10_000)));
        show_changed(&mut app);
        // Reset's question, then a number picked in the row's menu: the
        // question was asked of 10,000, and an answer changes nothing.
        app.apply(Action::ResetChangedRow(ChangedRow::Option(
            OptionId::HistoryKeep,
        )));
        assert!(question(&app).is_some());
        app.apply(Action::SetOption(OptionValue::PageSize(500)));
        assert!(question(&app).is_some(), "another row");
        app.apply(Action::SetOption(OptionValue::HistoryKeep(10)));
        assert_eq!(question(&app), None);
        app.apply(Action::AnswerHistoryQuestion(true));
        assert_eq!(app.settings.history_keep, 10);
        // Don't keep asks whether to delete what is kept; kept again, that
        // question goes too.
        app.apply(Action::SetOption(OptionValue::HistoryKeep(0)));
        assert_eq!(question(&app), Some(HistoryQuestion::Forget));
        app.apply(Action::SetOption(OptionValue::HistoryKeep(1_000)));
        assert_eq!(question(&app), None);
    }

    #[test]
    fn an_option_set_back_to_its_default_by_its_control_has_an_undo() {
        let (mut app, _dir) = changed_two();
        let row = ChangedRow::Option(OptionId::PageSize);
        app.apply(Action::SetOption(OptionValue::PageSize(
            Settings::default().page_size,
        )));
        assert!(page(&app).kept.contains(&row));
        assert!(undone(&app).contains(&row));
        app.apply(Action::UndoChangedRow(row));
        assert_eq!(app.settings.page_size, 500);
    }

    #[test]
    fn reset_all_resets_every_listed_row_but_the_language_the_look_and_the_switch() {
        let (mut app, _dir) = changed_two();
        let language = Language::Fixed(crate::i18n::Locale::Russian);
        app.change_settings(|settings| settings.language = language);
        app.change_settings(|settings| settings.look = Some(LookChoice::Omarchy));
        let layout = app.layout();
        let row = app.keymap.rows(layout)[0];
        record(&mut app, row, "f5");
        app.apply(Action::ResetSettings);
        app.apply(Action::ConfirmResetSettings(true));
        assert_eq!(app.settings.page_size, Settings::default().page_size);
        assert_eq!(app.settings.timestamps, Settings::default().timestamps);
        assert!(!app.keymap.changed(layout, row));
        // The language and the look stay as the person set them.
        assert_eq!(app.settings.language, language);
        assert_eq!(app.settings.look, Some(LookChoice::Omarchy));
        // The rows stay listed, and each one reset has an Undo: Reset all
        // leaves one per row, on purpose.
        assert!(page(&app).kept.contains(&ChangedRow::Key(row)));
        let undone = undone(&app);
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
        let (mut app, _dir) = changed_two();
        app.apply(Action::ResetSettings);
        app.apply(Action::ConfirmResetSettings(false));
        assert_eq!(app.settings.page_size, 500);
        assert_eq!(app.settings.timestamps, Timestamps::Full);
    }
}
