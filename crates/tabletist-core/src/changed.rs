//! Settings › Changed: which options and shortcuts differ from their
//! defaults, in the order the panes have them, and what Reset all leaves.

use crate::keymap::{Keymap, Layout, Row};
use crate::model::{SettingsPane, SettingsRow};
use crate::settings::{LookChoice, OptionId, Settings};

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
/// sheet's rows (macOS, Windows) or the terminal screen's. The sheet's
/// data font row has the face's menu and the size's beside it: here each
/// is a row of its own. Windows draws data in the interface's face, and
/// has the size's alone.
fn options_of(pane: SettingsPane, seen: Seen) -> Vec<OptionId> {
    if seen.terminal {
        return pane
            .rows()
            .iter()
            .filter_map(|row| SettingsRow::option(*row))
            .collect();
    }
    pane.sheet_options()
        .into_iter()
        .flat_map(|option| match option {
            OptionId::Font if seen.face => vec![OptionId::Font, OptionId::FontSize],
            OptionId::Font => vec![OptionId::FontSize],
            option => vec![option],
        })
        .collect()
}

/// Every row the pane could list, in order: General's, Appearance's and
/// Editor's options, the shortcuts, then Agents' and Updates' options.
fn candidates(keymap: &Keymap, seen: Seen) -> Vec<ChangedRow> {
    let mut rows = Vec::new();
    for pane in SettingsPane::listed() {
        if *pane == SettingsPane::Keyboard {
            rows.extend(keymap.rows(seen.layout).into_iter().map(ChangedRow::Key));
        } else {
            rows.extend(options_of(*pane, seen).into_iter().map(ChangedRow::Option));
        }
    }
    rows
}

/// How the pane sees the settings: in the look drawn, with its keys and
/// whether it is the terminal's, and with an unset look taken for `own`,
/// the look the OS draws when none is chosen. `face` is whether the look
/// lets the data's face be picked: macOS's draws data in a face of its
/// own, Windows's in the interface's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seen {
    pub layout: Layout,
    pub terminal: bool,
    pub own: LookChoice,
    pub face: bool,
}

impl Seen {
    /// In `look`, on the OS this build runs on.
    pub fn of(look: &crate::theme::Look) -> Self {
        Self {
            layout: Layout::of(look),
            terminal: look.terminal,
            own: LookChoice::of_platform(),
            face: !look.terminal && look.faces.typeface == crate::theme::Typeface::Plex,
        }
    }

    /// `settings` as this sees them ([`Settings::seen_in`]).
    pub fn settled(self, settings: &Settings) -> Settings {
        settings.seen_in(self.terminal, self.layout, self.own)
    }
}

/// Whether `row` differs from its default now, where `now` and `default`
/// are the settings and the defaults as the look sees them: a value set
/// to what the look has anyway, as Theme set to System, does not. A list
/// settles the settings once, and asks this of each row.
fn differs_seen(
    row: ChangedRow,
    (now, default): (&Settings, &Settings),
    keymap: &Keymap,
    layout: Layout,
) -> bool {
    match row {
        ChangedRow::Option(option) => now.value(option) != default.value(option),
        ChangedRow::Key(row) => keymap.changed(layout, row),
    }
}

/// The rows that differ now, in order.
pub fn rows_now(settings: &Settings, keymap: &Keymap, seen: Seen) -> Vec<ChangedRow> {
    let (now, default) = (seen.settled(settings), seen.settled(&Settings::default()));
    candidates(keymap, seen)
        .into_iter()
        .filter(|row| differs_seen(*row, (&now, &default), keymap, seen.layout))
        .collect()
}

/// What the pane lists, in order: the rows that differ now and those kept
/// from earlier in this visit, each with whether it still differs.
pub fn listed(
    settings: &Settings,
    keymap: &Keymap,
    seen: Seen,
    kept: &[ChangedRow],
) -> Vec<(ChangedRow, bool)> {
    let (now, default) = (seen.settled(settings), seen.settled(&Settings::default()));
    candidates(keymap, seen)
        .into_iter()
        .filter_map(|row| {
            let differs = differs_seen(row, (&now, &default), keymap, seen.layout);
            (differs || kept.contains(&row)).then_some((row, differs))
        })
        .collect()
}

/// The options Reset all leaves as they are. The first three every pane's
/// Reset to defaults leaves too: each would change the whole window, or
/// end agents' sessions. The last, how much query history is kept, only
/// Reset all leaves: brought down to its default it would delete saved
/// queries, which no Undo brings back. Its own row resets it.
const HELD_BACK: [OptionId; 4] = [
    OptionId::Language,
    OptionId::Look,
    OptionId::AgentsOn,
    OptionId::HistoryKeep,
];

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

    /// Whether `row` differs from its default now, as `seen` shows each: a
    /// value set to what the look has anyway, as Theme set to System, does
    /// not.
    fn differs(row: ChangedRow, settings: &Settings, keymap: &Keymap, seen: Seen) -> bool {
        let now = seen.settled(settings);
        let default = seen.settled(&Settings::default());
        differs_seen(row, (&now, &default), keymap, seen.layout)
    }

    fn keymap() -> Keymap {
        Keymap::with(Layout::Mac, &Default::default()).0
    }

    /// The classic look on a Mac, whose own look is a classic one.
    const MAC: Seen = Seen {
        layout: Layout::Mac,
        terminal: false,
        own: LookChoice::Classic,
        face: true,
    };

    /// The classic look on Windows, which has no menu of faces.
    const WINDOWS: Seen = Seen {
        layout: Layout::Windows,
        face: false,
        ..MAC
    };

    /// The terminal look on Linux.
    const OMARCHY: Seen = Seen {
        layout: Layout::Omarchy,
        terminal: true,
        own: LookChoice::Omarchy,
        face: false,
    };

    #[test]
    fn nothing_differs_at_the_defaults() {
        let settings = Settings::default();
        assert!(rows_now(&settings, &keymap(), MAC).is_empty());
    }

    #[test]
    fn an_option_set_away_from_its_default_is_listed_in_its_pane_s_order() {
        let mut settings = Settings::default();
        OptionValue::Timestamps(Timestamps::Full).set(&mut settings);
        OptionValue::PageSize(500).set(&mut settings);
        let rows = rows_now(&settings, &keymap(), MAC);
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
        // The terminal screen has no row for the cursor's line.
        assert!(
            !candidates(&keymap(), OMARCHY).contains(&ChangedRow::Option(OptionId::HighlightLine))
        );
        assert!(candidates(&keymap(), MAC).contains(&ChangedRow::Option(OptionId::HighlightLine)));
    }

    #[test]
    fn the_data_font_s_size_is_a_row_of_its_own_and_windows_has_no_face() {
        let options = |seen: Seen| -> Vec<OptionId> {
            candidates(&keymap(), seen)
                .into_iter()
                .filter_map(|row| match row {
                    ChangedRow::Option(option) => Some(option),
                    ChangedRow::Key(_) => None,
                })
                .collect()
        };
        let mac = options(MAC);
        let font = mac.iter().position(|option| *option == OptionId::Font);
        let size = mac.iter().position(|option| *option == OptionId::FontSize);
        assert_eq!(size, font.map(|font| font + 1), "{mac:?}");
        let windows = options(WINDOWS);
        assert!(windows.contains(&OptionId::FontSize));
        assert!(!windows.contains(&OptionId::Font));
        // A size set away from the look's own is listed, and Reset all
        // resets it.
        let mut settings = Settings::default();
        let size = crate::settings::FontSizes::of(false).all()[0];
        OptionValue::FontSize(Some(size)).set(&mut settings);
        for seen in [MAC, WINDOWS] {
            let rows = rows_now(&settings, &keymap(), seen);
            assert_eq!(rows, vec![ChangedRow::Option(OptionId::FontSize)]);
            assert_eq!(resettable(&rows), rows);
        }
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
        let rows = rows_now(&settings, &keymap, MAC);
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
        let candidates = candidates(&keymap, MAC);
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
        let rows = candidates(
            &keymap(),
            Seen {
                terminal: true,
                ..MAC
            },
        );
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
        // Editor's reset brings the history's down too; Reset all, which
        // resets more at once, does not.
        for option in HELD_BACK {
            assert!(
                left_out.contains(&option) || option == OptionId::HistoryKeep,
                "{option:?} is reset by a pane"
            );
        }
    }

    #[test]
    fn a_row_kept_from_this_visit_stays_listed_once_it_is_back() {
        let settings = Settings::default();
        let kept = [ChangedRow::Option(OptionId::PageSize)];
        let rows = listed(&settings, &keymap(), MAC, &kept);
        assert_eq!(rows, vec![(ChangedRow::Option(OptionId::PageSize), false)]);
    }

    /// Whether `option` differs in `settings` on the classic look
    /// (`terminal` false) or the terminal's, on an OS whose own look is
    /// `own`.
    fn option_differs(
        option: OptionId,
        settings: &Settings,
        (terminal, own): (bool, LookChoice),
    ) -> bool {
        let layout = if terminal {
            Layout::Omarchy
        } else {
            Layout::Mac
        };
        let keymap = Keymap::with(layout, &Default::default()).0;
        let seen = Seen {
            layout,
            terminal,
            own,
            face: !terminal,
        };
        differs(ChangedRow::Option(option), settings, &keymap, seen)
    }

    #[test]
    fn a_value_set_to_what_the_look_shows_by_default_does_not_differ() {
        let classic = (false, LookChoice::Classic);
        let mut settings = Settings::default();
        OptionValue::Theme(crate::settings::ThemeChoice::System).set(&mut settings);
        assert!(!option_differs(OptionId::Theme, &settings, classic));
        OptionValue::Theme(crate::settings::ThemeChoice::Dark).set(&mut settings);
        assert!(option_differs(OptionId::Theme, &settings, classic));

        // The classic look's own case, set: the terminal's own is the
        // other one.
        let case = crate::settings::KeywordCase::of_look(false);
        assert_ne!(case, crate::settings::KeywordCase::of_look(true));
        let mut settings = Settings::default();
        OptionValue::Keywords(Some(case)).set(&mut settings);
        assert!(!option_differs(OptionId::Keywords, &settings, classic));
        assert!(option_differs(
            OptionId::Keywords,
            &settings,
            (true, LookChoice::Omarchy)
        ));
    }

    #[test]
    fn a_data_font_named_as_the_classic_look_s_own_face_does_not_differ() {
        let classic = (false, LookChoice::Classic);
        let named = |font: &str| Settings {
            font: Some(font.to_owned()),
            ..Settings::default()
        };
        // The face the classic look draws data in where none is named,
        // whatever its case.
        assert!(!option_differs(
            OptionId::Font,
            &named("IBM Plex Mono"),
            classic
        ));
        assert!(!option_differs(
            OptionId::Font,
            &named("ibm plex mono"),
            classic
        ));
        // The other bundled face, and an installed font, keep their names.
        assert!(option_differs(
            OptionId::Font,
            &named("JetBrains Mono"),
            classic
        ));
        assert!(option_differs(OptionId::Font, &named("Fira Code"), classic));
        // The terminal look's font is a fontconfig name: it is as written.
        assert!(option_differs(
            OptionId::Font,
            &named("IBM Plex Mono"),
            (true, LookChoice::Omarchy)
        ));
    }

    #[test]
    fn a_look_differs_where_it_is_not_the_os_s_own() {
        let set = |look| Settings {
            look: Some(look),
            ..Settings::default()
        };
        // On macOS and Windows, whose own look is a classic one.
        let mac = (false, LookChoice::Classic);
        assert!(!option_differs(
            OptionId::Look,
            &set(LookChoice::Classic),
            mac
        ));
        assert!(option_differs(
            OptionId::Look,
            &set(LookChoice::Omarchy),
            (true, LookChoice::Classic)
        ));
        // On Linux, whose own look is the terminal's.
        let linux = (true, LookChoice::Omarchy);
        assert!(!option_differs(
            OptionId::Look,
            &set(LookChoice::Omarchy),
            linux
        ));
        assert!(option_differs(
            OptionId::Look,
            &set(LookChoice::Classic),
            (false, LookChoice::Omarchy)
        ));
        // Unset, it is the OS's own wherever it is drawn.
        assert!(!option_differs(OptionId::Look, &Settings::default(), mac));
        assert!(!option_differs(OptionId::Look, &Settings::default(), linux));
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
