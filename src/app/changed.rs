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
