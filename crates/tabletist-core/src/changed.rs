//! Settings › Changed: which options and shortcuts differ from their
//! defaults, in the order the panes have them, and what Reset all leaves.

use crate::keymap::{Keymap, Layout, Row};
use crate::model::{SettingsPane, SettingsRow};
use crate::settings::{OptionId, Settings};

/// A row of the Changed pane: an option, or a shortcut's row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ChangedRow {
    Option(OptionId),
    Key(Row),
}

impl ChangedRow {
    /// The pane whose group the row is listed under.
    pub fn pane(self) -> SettingsPane {
        match self {
            Self::Option(option) => SettingsPane::of(option),
            Self::Key(_) => SettingsPane::Keyboard,
        }
    }
}

/// The options the look's own pane has a control for, in its order: the
/// sheet's rows (macOS, Windows) or the terminal screen's.
fn options_of(pane: SettingsPane, terminal: bool) -> Vec<OptionId> {
    if terminal {
        pane.rows().iter().filter_map(|row| SettingsRow::option(*row)).collect()
    } else {
        pane.sheet_options()
    }
}

/// Every row the pane could list, in order: General's, Appearance's and
/// Editor's options, the shortcuts, then Agents' and Updates' options.
pub fn candidates(keymap: &Keymap, layout: Layout, terminal: bool) -> Vec<ChangedRow> {
    let mut rows = Vec::new();
    for pane in SettingsPane::listed() {
        if *pane == SettingsPane::Keyboard {
            rows.extend(keymap.rows(layout).into_iter().map(ChangedRow::Key));
        } else {
            rows.extend(options_of(*pane, terminal).into_iter().map(ChangedRow::Option));
        }
    }
    rows
}

/// Whether `row` differs from its default now.
pub fn differs(row: ChangedRow, settings: &Settings, keymap: &Keymap, layout: Layout) -> bool {
    match row {
        ChangedRow::Option(option) => settings.value(option) != option.default_value(),
        ChangedRow::Key(row) => keymap.changed(layout, row),
    }
}

/// The rows that differ now, in order.
pub fn rows_now(settings: &Settings, keymap: &Keymap, layout: Layout, terminal: bool) -> Vec<ChangedRow> {
    candidates(keymap, layout, terminal)
        .into_iter()
        .filter(|row| differs(*row, settings, keymap, layout))
        .collect()
}

/// What the pane lists, in order: the rows that differ now and those kept
/// from earlier in this visit, each with whether it still differs.
pub fn listed(
    settings: &Settings,
    keymap: &Keymap,
    (layout, terminal): (Layout, bool),
    kept: &[ChangedRow],
) -> Vec<(ChangedRow, bool)> {
    candidates(keymap, layout, terminal)
        .into_iter()
        .filter_map(|row| {
            let now = differs(row, settings, keymap, layout);
            (now || kept.contains(&row)).then_some((row, now))
        })
        .collect()
}

/// The options Reset all leaves as they are, as every pane's Reset to
/// defaults does: each would change the whole window, or end agents'
/// sessions.
pub const HELD_BACK: [OptionId; 3] = [OptionId::Language, OptionId::Look, OptionId::AgentsOn];

/// Of `rows`, those Reset all resets.
pub fn resettable(rows: &[ChangedRow]) -> Vec<ChangedRow> {
    rows.iter()
        .copied()
        .filter(|row| !matches!(row, ChangedRow::Option(option) if HELD_BACK.contains(option)))
        .collect()
}

/// Of `rows`, the held-back options, in `HELD_BACK`'s order.
pub fn held_back(rows: &[ChangedRow]) -> Vec<OptionId> {
    HELD_BACK
        .into_iter()
        .filter(|option| rows.contains(&ChangedRow::Option(*option)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{OptionValue, Timestamps};

    fn keymap() -> Keymap {
        Keymap::with(Layout::Mac, &Default::default()).0
    }

    #[test]
    fn nothing_differs_at_the_defaults() {
        let settings = Settings::default();
        assert!(rows_now(&settings, &keymap(), Layout::Mac, false).is_empty());
    }

    #[test]
    fn an_option_set_away_from_its_default_is_listed_in_its_pane_s_order() {
        let mut settings = Settings::default();
        OptionValue::Timestamps(Timestamps::Full).set(&mut settings);
        OptionValue::PageSize(500).set(&mut settings);
        let rows = rows_now(&settings, &keymap(), Layout::Mac, false);
        assert_eq!(
            rows,
            vec![ChangedRow::Option(OptionId::PageSize), ChangedRow::Option(OptionId::Timestamps)]
        );
        assert_eq!(rows[0].pane(), SettingsPane::General);
    }

    #[test]
    fn an_option_the_look_has_no_control_for_is_left_out() {
        // The sheet has no row for the terminal's font size.
        assert!(
            !candidates(&keymap(), Layout::Mac, false)
                .contains(&ChangedRow::Option(OptionId::FontSize))
        );
    }

    #[test]
    fn a_row_kept_from_this_visit_stays_listed_once_it_is_back() {
        let settings = Settings::default();
        let kept = [ChangedRow::Option(OptionId::PageSize)];
        let rows = listed(&settings, &keymap(), (Layout::Mac, false), &kept);
        assert_eq!(rows, vec![(ChangedRow::Option(OptionId::PageSize), false)]);
    }

    #[test]
    fn reset_all_leaves_the_language_the_look_and_the_server_switch() {
        let rows = [
            ChangedRow::Option(OptionId::Language),
            ChangedRow::Option(OptionId::PageSize),
            ChangedRow::Option(OptionId::AgentsOn),
        ];
        assert_eq!(resettable(&rows), vec![ChangedRow::Option(OptionId::PageSize)]);
        assert_eq!(held_back(&rows), vec![OptionId::Language, OptionId::AgentsOn]);
    }
}
