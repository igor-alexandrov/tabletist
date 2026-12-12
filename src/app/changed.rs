//! Settings › Changed: a row's reset and its Undo, the rows a visit keeps,
//! and Reset all.

use crate::app::App;
use crate::changed::{self, ChangedRow};
use crate::model::{Before, ChangedPage, Dialog, SettingsPane};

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

    /// The rows that differ now, in this look.
    pub(crate) fn changed_rows(&self) -> Vec<ChangedRow> {
        changed::rows_now(
            &self.settings,
            &self.keymap,
            self.layout(),
            self.look.terminal,
        )
    }

    /// Before the settings change while the pane shows: every row that
    /// differs now stays listed for the visit, so a row set back to its
    /// default doesn't leave from under the pointer.
    pub(crate) fn keep_changed_rows(&mut self) {
        if self.changed_page().is_none() {
            return;
        }
        let now = self.changed_rows();
        if let Some(page) = self.changed_page() {
            for row in now {
                if !page.kept.contains(&row) {
                    page.kept.push(row);
                }
            }
        }
    }

    pub(crate) fn reset_changed_row(&mut self, row: ChangedRow) {
        if self.changed_page().is_none() {
            return;
        }
        let layout = self.layout();
        let before = match row {
            ChangedRow::Option(option) => Before::Option(self.settings.value(option)),
            ChangedRow::Key(_) => Before::Keys(self.settings.keys.clone()),
        };
        let taken = match row {
            ChangedRow::Option(option) => {
                let default = option.default_value();
                self.change_settings(|settings| default.set(settings))
            }
            ChangedRow::Key(key_row) => {
                let next = self.settings.keys.reset_free(layout, key_row);
                self.change_settings(|settings| settings.keys = next)
            }
        };
        if taken && let Some(page) = self.changed_page() {
            page.undo.retain(|(of, _)| *of != row);
            page.undo.push((row, before));
        }
    }

    pub(crate) fn undo_changed_row(&mut self, row: ChangedRow) {
        let layout = self.layout();
        let Some(page) = self.changed_page() else {
            return;
        };
        let Some(at) = page.undo.iter().position(|(of, _)| *of == row) else {
            return;
        };
        let (_, before) = page.undo.remove(at);
        match (row, before) {
            (ChangedRow::Option(_), Before::Option(value)) => {
                self.change_settings(|settings| value.set(settings));
            }
            (ChangedRow::Key(key_row), Before::Keys(keys)) => {
                // A key another row was given since the reset stays with it.
                let next = self.settings.keys.restore_free(layout, key_row, &keys);
                self.change_settings(|settings| settings.keys = next);
            }
            _ => {}
        }
    }

    /// Reset all…, answered yes: every row that differs, but the held-back
    /// options, back to its default. The shortcuts go back all together.
    pub(crate) fn reset_all_changed(&mut self) {
        let rows = changed::resettable(&self.changed_rows());
        if rows.iter().any(|row| matches!(row, ChangedRow::Key(_))) {
            self.reset_all_keys();
        }
        self.change_settings(|settings| {
            for row in &rows {
                if let ChangedRow::Option(option) = row {
                    option.default_value().set(settings);
                }
            }
        });
    }
}
