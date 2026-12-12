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
        pane.rows()
            .iter()
            .filter_map(|row| SettingsRow::option(*row))
            .collect()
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
            rows.extend(
                options_of(*pane, terminal)
                    .into_iter()
                    .map(ChangedRow::Option),
            );
        }
    }
    rows
}

/// Whether `row` differs from its default now, as the look (the terminal
/// look where `terminal`) shows each: a value set to what the look has
/// anyway, as Theme set to System, does not.
pub fn differs(
    row: ChangedRow,
    settings: &Settings,
    keymap: &Keymap,
    layout: Layout,
    terminal: bool,
) -> bool {
    match row {
        ChangedRow::Option(option) => {
            let seen = |settings: &Settings| settings.seen_in(terminal, layout).value(option);
            seen(settings) != seen(&Settings::default())
        }
        ChangedRow::Key(row) => keymap.changed(layout, row),
    }
}

/// The rows that differ now, in order.
pub fn rows_now(
    settings: &Settings,
    keymap: &Keymap,
    layout: Layout,
    terminal: bool,
) -> Vec<ChangedRow> {
    candidates(keymap, layout, terminal)
        .into_iter()
        .filter(|row| differs(*row, settings, keymap, layout, terminal))
        .collect()
}

/// What the pane lists, in order: the rows that differ now and those kept
/// from earlier in this visit, each with whether it still differs.
pub fn listed(
    settings: &Settings,
    keymap: &Keymap,
    layout: Layout,
    terminal: bool,
    kept: &[ChangedRow],
) -> Vec<(ChangedRow, bool)> {
    candidates(keymap, layout, terminal)
        .into_iter()
        .filter_map(|row| {
            let now = differs(row, settings, keymap, layout, terminal);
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
            vec![
                ChangedRow::Option(OptionId::PageSize),
                ChangedRow::Option(OptionId::Timestamps)
            ]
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
    fn a_changed_shortcut_is_listed_after_editor_s_options_and_before_agents_and_updates() {
        let mut settings = Settings::default();
        let keymap = keymap();
        let row = keymap.rows(Layout::Mac)[0];
        settings.keys = settings.keys.record(Layout::Mac, row, "f5");
        let (keymap, _) = Keymap::with(Layout::Mac, &settings.keys);
        OptionValue::PageSize(500).set(&mut settings);
        OptionValue::Timestamps(Timestamps::Full).set(&mut settings);
        let rows = rows_now(&settings, &keymap, Layout::Mac, false);
        let at = |wanted: ChangedRow| rows.iter().position(|row| *row == wanted);
        let key = at(ChangedRow::Key(row)).expect("the shortcut is listed");
        let general = at(ChangedRow::Option(OptionId::PageSize)).unwrap();
        assert!(general < key);
        // Every option of the panes after Keyboard comes after it.
        let after: Vec<OptionId> = [SettingsPane::Agents, SettingsPane::Updates]
            .iter()
            .flat_map(|pane| pane.sheet_options())
            .collect();
        for option in after {
            if let Some(at) = at(ChangedRow::Option(option)) {
                assert!(key < at);
            }
        }
        // And the candidates have Editor's options before the shortcuts.
        let candidates = candidates(&keymap, Layout::Mac, false);
        let first_key = candidates
            .iter()
            .position(|row| matches!(row, ChangedRow::Key(_)))
            .unwrap();
        let last_editor = SettingsPane::Editor
            .sheet_options()
            .into_iter()
            .filter_map(|option| {
                candidates
                    .iter()
                    .position(|row| *row == ChangedRow::Option(option))
            })
            .max()
            .unwrap();
        assert!(last_editor < first_key);
        if let Some(agents) = SettingsPane::Agents
            .sheet_options()
            .into_iter()
            .filter_map(|option| {
                candidates
                    .iter()
                    .position(|row| *row == ChangedRow::Option(option))
            })
            .min()
        {
            assert!(first_key < agents);
        }
    }

    #[test]
    fn the_terminal_look_has_the_font_size_and_not_the_interface_scale() {
        let rows = candidates(&keymap(), Layout::Mac, true);
        assert!(rows.contains(&ChangedRow::Option(OptionId::FontSize)));
        assert!(!rows.contains(&ChangedRow::Option(OptionId::InterfaceScale)));
    }

    #[test]
    fn the_held_back_options_are_the_ones_the_pane_resets_leave() {
        let mut left_out = Vec::new();
        for pane in SettingsPane::listed() {
            for option in pane.options() {
                if !pane.reset_options().contains(option) {
                    left_out.push(*option);
                }
            }
        }
        for option in &left_out {
            assert!(
                HELD_BACK.contains(option),
                "{option:?} is left out of a reset"
            );
        }
        for option in HELD_BACK {
            assert!(left_out.contains(&option), "{option:?} is reset by a pane");
        }
    }

    #[test]
    fn a_row_kept_from_this_visit_stays_listed_once_it_is_back() {
        let settings = Settings::default();
        let kept = [ChangedRow::Option(OptionId::PageSize)];
        let rows = listed(&settings, &keymap(), Layout::Mac, false, &kept);
        assert_eq!(rows, vec![(ChangedRow::Option(OptionId::PageSize), false)]);
    }

    /// Whether `option` differs in `settings` on the classic look
    /// (`terminal` false) or the terminal's.
    fn option_differs(option: OptionId, settings: &Settings, terminal: bool) -> bool {
        let layout = if terminal {
            Layout::Omarchy
        } else {
            Layout::Mac
        };
        let keymap = Keymap::with(layout, &Default::default()).0;
        differs(
            ChangedRow::Option(option),
            settings,
            &keymap,
            layout,
            terminal,
        )
    }

    #[test]
    fn a_value_set_to_what_the_look_shows_by_default_does_not_differ() {
        let mut settings = Settings::default();
        OptionValue::Theme(crate::settings::ThemeChoice::System).set(&mut settings);
        assert!(!option_differs(OptionId::Theme, &settings, false));
        OptionValue::Theme(crate::settings::ThemeChoice::Dark).set(&mut settings);
        assert!(option_differs(OptionId::Theme, &settings, false));

        // The classic look's own case, set: the terminal's own is the
        // other one.
        let classic = crate::settings::KeywordCase::of_look(false);
        assert_ne!(classic, crate::settings::KeywordCase::of_look(true));
        let mut settings = Settings::default();
        OptionValue::Keywords(Some(classic)).set(&mut settings);
        assert!(!option_differs(OptionId::Keywords, &settings, false));
        assert!(option_differs(OptionId::Keywords, &settings, true));

        let mut settings = Settings::default();
        settings.look = Some(crate::settings::LookChoice::Classic);
        assert!(!option_differs(OptionId::Look, &settings, false));
    }

    #[test]
    fn reset_all_leaves_the_language_the_look_and_the_server_switch() {
        let rows = [
            ChangedRow::Option(OptionId::Language),
            ChangedRow::Option(OptionId::PageSize),
            ChangedRow::Option(OptionId::AgentsOn),
        ];
        assert_eq!(
            resettable(&rows),
            vec![ChangedRow::Option(OptionId::PageSize)]
        );
        assert_eq!(
            held_back(&rows),
            vec![OptionId::Language, OptionId::AgentsOn]
        );
    }
}
