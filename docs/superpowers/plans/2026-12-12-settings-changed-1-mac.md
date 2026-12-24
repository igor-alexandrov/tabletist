# Settings › Changed, run 1 (core, macOS and Windows) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use rubypowers:subagent-driven-development (recommended) or rubypowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add a Changed pane, first in Settings. It lists every option and
shortcut that differs from its default and lets you change or reset each
one in place. Run 1 builds it for the macOS and Windows sheet. The Omarchy
look keeps its six panes until run 2.

**Spec:** `docs/superpowers/specs/2026-12-12-settings-changed-pane-design.md`
(the Decisions section has Igor's three answers). The design is on the
canvas, version 280: MacSettingsChanged and MacSettingsChangedStates.

**Architecture:**
- **Core:** a new module, `crates/tabletist-core/src/changed.rs`, says which
  rows differ. It takes the settings, the keymap, the layout and whether the
  look is the terminal's.
  - `SettingsPane::Changed` becomes the first entry of `listed()`.
  - `SettingsDialog` gets a `ChangedPage`. It holds the rows kept for this
    visit and what Undo puts back.
- **App:** a new submodule, `src/app/changed.rs`, handles reset, Undo and
  Reset all, keeps rows listed, and decides which pane Settings opens on.
- **UI:** a new file, `src/ui/settings/changed_sheet.rs`, draws the pane.
  - It reuses the sheet's `control` for each option's control.
  - It reuses the Keyboard pane's recording for a shortcut row.
  - The nav gets the count pill and a rule.

**Tech Stack:** Rust, egui. Tests use the headless `crate::testing::Harness`,
with AccessKit names.

**Commands.** Always run cargo as below, from the worktree root. The mise
shim fails, and a build must never go to /tmp:

```bash
CARGO_TARGET_DIR=$PWD/target ~/.cargo/bin/cargo test --lib <filter>
```

**Rules for this run:**
- Design and pixel checks are never tests.
- Screenshots stay local and use only the Bookshop demo data.
- Commit only when Igor asks. Each "Commit" step below stages the change
  and proposes a message. If 1Password refuses to sign, stop and say so.

---

## File map

| File | What changes |
|---|---|
| `crates/tabletist-core/src/changed.rs` (new) | `ChangedRow`, `candidates`, `rows_now`, `listed`, `resettable`, `held_back` |
| `crates/tabletist-core/src/lib.rs` | `pub mod changed;` |
| `crates/tabletist-core/src/keymap/overrides.rs` | `Overrides::restore` |
| `crates/tabletist-core/src/model.rs` | `SettingsPane::Changed`; `listed_in`; `ChangedPage`, `Before`; `SettingsDialog::changed`; two `Action`s |
| `src/app.rs` | Settings opens on Changed; showing a pane enters or leaves Changed; `take_written` keeps rows; Reset all |
| `src/app/changed.rs` (new) | `reset_changed_row`, `undo_changed_row`, `keep_changed_rows`, `reset_all_changed` |
| `src/ui/settings/sheet.rs` | nav: Changed first, count, rule; `show` draws the pane; footer asks Reset all; `control` made `pub(super)`; Theme segments |
| `src/ui/settings/changed_sheet.rs` (new) | the pane |
| `src/ui/settings/mod.rs` | `mod changed_sheet;`; `Asked` gets the listed rows |
| `src/ui/settings/terminal.rs`, `keyboard_terminal.rs`, `mod.rs` | use `listed_in(true)`, which leaves Changed out until run 2 |
| `src/ui/changed_settings_tests.rs` (new), `src/ui/mod.rs` | the tests |
| `assets/i18n/tabletist.pot`, `ru.po`, `pt-BR.po` | the new words |

---

### Task 1: `SettingsPane::Changed`

**Files:**
- Modify: `crates/tabletist-core/src/model.rs:4469-4700` (the `SettingsPane` enum and its impl)
- Modify: `src/ui/settings/terminal.rs:513`, `src/ui/settings/keyboard_terminal.rs:256`, `src/ui/settings/mod.rs:1127`

- [ ] **Step 1: Write the failing test** at the end of `model.rs`'s
  `#[cfg(test)] mod tests`. If the file has no such module, add the test to
  the nearest one for `SettingsPane`; `grep -n "mod tests" crates/tabletist-core/src/model.rs`
  finds it.

```rust
#[test]
fn changed_is_the_first_pane_on_the_sheet_and_not_yet_on_the_terminal_s() {
    assert_eq!(SettingsPane::listed()[0], SettingsPane::Changed);
    assert_eq!(SettingsPane::listed_in(false)[0], SettingsPane::Changed);
    assert!(!SettingsPane::listed_in(true).contains(&SettingsPane::Changed));
    assert_eq!(SettingsPane::listed_in(true)[0], SettingsPane::General);
    // It has no options of its own: quick open and Reset to defaults skip it.
    assert!(SettingsPane::Changed.options().is_empty());
    assert!(SettingsPane::Changed.reset_options().is_empty());
}
```

- [ ] **Step 2: Run it and see it fail**

Run: `CARGO_TARGET_DIR=$PWD/target ~/.cargo/bin/cargo test -p tabletist-core changed_is_the_first_pane`
Expected: compile error, "no variant named `Changed`".

- [ ] **Step 3: Add the variant.** Keep `#[default]` on General: a
  `SettingsDialog::default()` still opens on General. Task 7 picks the pane
  that Settings opens on.

```rust
pub enum SettingsPane {
    /// Every option and shortcut that differs from its default, from all
    /// panes. First in the list, over a rule.
    Changed,
    #[default]
    General,
    // … the rest as they are
}
```

In `listed()`, put `Self::Changed` first in both arrays. Then add:

```rust
    /// The panes `terminal`'s look lists. The Omarchy screen has no
    /// Changed pane until run 2 draws one.
    pub fn listed_in(terminal: bool) -> &'static [SettingsPane] {
        let all = Self::listed();
        if terminal { &all[1..] } else { all }
    }
```

In every `match self` of the impl, add an arm:
- `name`: `Self::Changed => crate::i18n::msgid("Changed")`
- `options`: `&[]`
- `reset_options`: `&[]`
- `rows`: `&[]`
- `sections`: add to the arm that returns `&[]`
- `sheet_options`: add to `Self::Keyboard => Vec::new()`
- `of`: no change. Its list names the panes it searches.

- [ ] **Step 4: Make it build.** Run
  `CARGO_TARGET_DIR=$PWD/target ~/.cargo/bin/cargo build --lib 2>&1 | grep -A5 "non-exhaustive"`.
  Fix each match the compiler names:
  - `sheet.rs`:
    - In `show`'s `match dialog.pane`, add
      `SettingsPane::Changed => {}`. Task 10 fills it.
    - In `reset_question`, add `Changed` to the arm that already lists
      `Appearance | Keyboard | …`.
  - `terminal.rs` and `updates.rs`: add `SettingsPane::Changed` to the
    arm that does nothing, or to the General arm where the match picks a
    header.
  - The three terminal callers of `SettingsPane::listed()`
    (`terminal.rs:513`, `keyboard_terminal.rs:256`, `mod.rs:1127`):
    replace the call with `SettingsPane::listed_in(true)`. `mod.rs:1127`
    serves both looks, so use `SettingsPane::listed_in(app.look.terminal)`
    there if `app` is in scope. If it isn't, pass the look's `terminal`
    flag down.
  - `src/app/quick_open.rs:395` stays as it is: Changed has no rows.

- [ ] **Step 5: Run the test and the settings suites**

Run: `CARGO_TARGET_DIR=$PWD/target ~/.cargo/bin/cargo test -p tabletist-core changed_is_the_first_pane && CARGO_TARGET_DIR=$PWD/target ~/.cargo/bin/cargo test --lib settings`
Expected: the new test passes.
- Tests that count nav items on the sheet, or that walk ctrl+h/l on the
  sheet, may now fail because there is one pane more. Fix only their
  expected numbers or names.
- The terminal look's tests must pass unchanged.

- [ ] **Step 6: Commit**

```bash
git add crates/tabletist-core/src/model.rs src/ui/settings src/app
git commit -m "Add the Changed settings pane, first on the sheet"
```

---

### Task 2: What differs, `changed.rs`

**Files:**
- Create: `crates/tabletist-core/src/changed.rs`
- Modify: `crates/tabletist-core/src/lib.rs` (add `pub mod changed;` in
  alphabetical order, after `pub mod backend;`/`clock` as it sorts)

- [ ] **Step 1: Write the module with its tests.** Write the tests first,
  at the bottom of the file; they fail until the functions above them are
  written.

```rust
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
```

Before running, check four names against the code, and fix the module if
one differs:
- `Layout::Mac`: `grep -n "pub enum Layout" -A6 crates/tabletist-core/src/keymap.rs`.
- `Keymap::with`'s path: it is in `keymap/overrides.rs`, and `Keymap` may
  re-export it.
- `SettingsRow::option` takes `self`.
- `Settings::value` is `pub`.

- [ ] **Step 2: Run the tests**

Run: `CARGO_TARGET_DIR=$PWD/target ~/.cargo/bin/cargo test -p tabletist-core changed::`
Expected: 5 passed.

- [ ] **Step 3: Commit**

```bash
git add crates/tabletist-core/src/changed.rs crates/tabletist-core/src/lib.rs
git commit -m "Say which settings and shortcuts differ from their defaults"
```

---

### Task 3: `Overrides::restore`, Undo's half for a shortcut

**Files:**
- Modify: `crates/tabletist-core/src/keymap/overrides.rs` (after `reset`, near line 605)

- [ ] **Step 1: Write the failing test** in `overrides.rs`'s test module
  (`grep -n "mod tests" crates/tabletist-core/src/keymap/overrides.rs`):

```rust
#[test]
fn restore_puts_back_one_row_s_lines_and_leaves_the_others() {
    let layout = Layout::Mac;
    let (keymap, _) = Keymap::with(layout, &Overrides::default());
    let rows = keymap.rows(layout);
    let (one, two) = (rows[0], rows[1]);
    let before = Overrides::default()
        .record(layout, one, "f5")
        .record(layout, two, "f6");
    let reset = before.reset(layout, one);
    let restored = reset.restore(layout, one, &before);
    let (after, _) = Keymap::with(layout, &restored);
    assert!(after.changed(layout, one));
    assert!(after.changed(layout, two));
    // Only that row's lines come back: the other row's later change stays.
    let moved = reset.record(layout, two, "f7");
    let restored = moved.restore(layout, one, &before);
    assert!(restored.binds.iter().any(|bind| bind.keys == "f7"));
    assert!(!restored.binds.iter().any(|bind| bind.keys == "f6"));
}
```

- [ ] **Step 2: Run it and see it fail**

Run: `CARGO_TARGET_DIR=$PWD/target ~/.cargo/bin/cargo test -p tabletist-core restore_puts_back`
Expected: "no method named `restore`".

- [ ] **Step 3: Implement**

```rust
    /// The overrides with `row`'s lines as they were in `before`: its own
    /// lines and the unbinds of its defaults. Every other row's lines are
    /// as they are now. Undo after a row's reset.
    pub fn restore(&self, layout: Layout, row: Row, before: &Overrides) -> Self {
        let mut next = self.reset(layout, row);
        let olds = defaults(layout, row);
        next.binds.extend(before.binds.iter().filter(|bind| Self::of_row(bind, row)).cloned());
        next.unbinds.extend(
            before
                .unbinds
                .iter()
                .filter(|unbind| {
                    unbind.scope == row.scope
                        && olds.iter().any(|old| same_keys(layout, old, unbind.keys))
                })
                .cloned(),
        );
        next
    }
```

`Unbind` derives `Clone`; if it doesn't, add `Clone` to its derive.

- [ ] **Step 4: Run it**

Run: `CARGO_TARGET_DIR=$PWD/target ~/.cargo/bin/cargo test -p tabletist-core restore_puts_back`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/tabletist-core/src/keymap/overrides.rs
git commit -m "Restore one shortcut row's lines from before a reset"
```

---

### Task 4: The dialog's Changed page and its actions

**Files:**
- Modify: `crates/tabletist-core/src/model.rs`: `SettingsDialog` (line 4359), the `Action` enum (`SetOption` is at 1268)

- [ ] **Step 1: Add the types.** Put them beside `KeyboardPage`:

```rust
/// What a row of Settings › Changed was before its reset: Undo sets it
/// back.
#[derive(Clone, Debug, PartialEq)]
pub enum Before {
    Option(crate::settings::OptionValue),
    /// Every shortcut line, from which the row's own are taken back.
    Keys(crate::keymap::Overrides),
}

/// Settings › Changed, for one visit: the rows listed since it began,
/// which stay listed once back at their defaults, and what Undo puts back.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChangedPage {
    pub kept: Vec<crate::changed::ChangedRow>,
    pub undo: Vec<(crate::changed::ChangedRow, Before)>,
}
```

Add a field to `SettingsDialog`:

```rust
    /// The Changed pane's, for the visit it is shown in.
    pub changed: ChangedPage,
```

Add two variants to `Action`, beside `SetOption`:

```rust
    /// Settings › Changed: a row back to its default.
    ResetChangedRow(crate::changed::ChangedRow),
    /// Settings › Changed: Undo on a row just reset.
    UndoChangedRow(crate::changed::ChangedRow),
```

- [ ] **Step 2: Build**

Run: `CARGO_TARGET_DIR=$PWD/target ~/.cargo/bin/cargo build --lib`
Expected: clean. If `Action` derives `Eq`, it now needs `Before: Eq`. In
that case derive `Eq` on `Before` and `ChangedPage`; `OptionValue` and
`Overrides` are `Eq`.

- [ ] **Step 3: Commit**

```bash
git add crates/tabletist-core/src/model.rs
git commit -m "Keep the Changed pane's rows and Undo for a visit"
```

---

### Task 5: Reset a row, and Undo it, in the app

**Files:**
- Create: `src/app/changed.rs`
- Modify: `src/app.rs`: add `mod changed;` with the other `mod` lines
  (line 32 onward); route the two actions next to `Action::SetOption`
  (line 2981)
- Create: `src/ui/changed_settings_tests.rs`; register it in
  `src/ui/mod.rs` next to `mod appearance_settings_tests;` (line 19), with
  the same `#[cfg(test)]` attribute

- [ ] **Step 1: Write the failing tests** in `src/ui/changed_settings_tests.rs`:

```rust
//! Settings › Changed on the sheet: what it lists, its resets, Undo and
//! Reset all, and the pane Settings opens on.

use crate::changed::ChangedRow;
use crate::model::{Action, Dialog, SettingsPane};
use crate::settings::{OptionId, OptionValue, Settings, Timestamps};
use crate::testing::Harness;
use crate::theme::Look;

/// A sheet with two options changed, on the Changed pane.
fn changed_two() -> Harness {
    let mut harness = Harness::new();
    harness.set_look(Look::macos());
    harness.app.apply(Action::SetOption(OptionValue::PageSize(500)));
    harness.app.apply(Action::SetOption(OptionValue::Timestamps(Timestamps::Full)));
    harness.app.apply(Action::ShowSettings);
    harness.app.apply(Action::ShowSettingsPane(SettingsPane::Changed));
    harness.settle();
    harness
}

fn page(harness: &Harness) -> &crate::model::ChangedPage {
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
    assert_eq!(harness.app.settings.page_size, Settings::default().page_size);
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
    harness.app.apply(Action::ResetChangedRow(ChangedRow::Option(OptionId::PageSize)));
    harness.app.apply(Action::ShowSettingsPane(SettingsPane::General));
    assert_eq!(page(&harness), &crate::model::ChangedPage::default());
}
```

Check the two field names, `settings.page_size` and `settings.timestamps`,
against `Settings::value`'s match arms in `settings.rs`.

- [ ] **Step 2: Run them and see them fail**

Run: `CARGO_TARGET_DIR=$PWD/target ~/.cargo/bin/cargo test --lib changed_settings_tests`
Expected: the reset test fails, because nothing handles the action yet.

- [ ] **Step 3: Write `src/app/changed.rs`**

```rust
//! Settings › Changed: a row's reset and its Undo, the rows a visit keeps,
//! and Reset all.

use crate::app::App;
use crate::changed::{self, ChangedRow};
use crate::model::{Before, Dialog, SettingsPane};

impl App {
    /// The Changed page of the open Settings, while it shows that pane.
    fn changed_page(&mut self) -> Option<&mut crate::model::ChangedPage> {
        match &mut self.dialog {
            Some(Dialog::Settings(dialog)) if dialog.pane == SettingsPane::Changed => {
                Some(&mut dialog.changed)
            }
            _ => None,
        }
    }

    /// The rows that differ now, in this look.
    pub(crate) fn changed_rows(&self) -> Vec<ChangedRow> {
        changed::rows_now(&self.settings, &self.keymap, self.layout(), self.look.terminal)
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
                let next = self.settings.keys.restore(layout, key_row, &keys);
                self.change_settings(|settings| settings.keys = next);
            }
            _ => {}
        }
    }
}
```

In `src/app.rs`, next to `Action::SetOption(value) =>`:

```rust
            Action::ResetChangedRow(row) => self.reset_changed_row(row),
            Action::UndoChangedRow(row) => self.undo_changed_row(row),
```

At the top of `take_written` (`src/app.rs:6710`), before anything else:

```rust
        // The rows Settings › Changed lists stay for its visit.
        self.keep_changed_rows();
```

In `Action::ShowSettingsPane(pane)`, compute what differs before the
branch that switches panes while Settings is open (the branch that sets
`dialog.row = 0`). The branch then borrows `self.dialog`.

```rust
                let now = self.changed_rows();
```

Inside that branch, after `dialog.row = 0;`, add:

```rust
                    // A visit to Changed starts with what differs now, and
                    // ends when another pane shows. Asked for again while
                    // it shows, nothing changes: the branch is not taken.
                    dialog.changed = crate::model::ChangedPage {
                        kept: if pane == crate::model::SettingsPane::Changed { now } else { Vec::new() },
                        undo: Vec::new(),
                    };
```

The branch that opens Settings on a pane from outside it builds a
`SettingsDialog { pane, ..Default::default() }`. Give it
`changed: ChangedPage { kept: now, .. }` there too when
`pane == SettingsPane::Changed`. Clone `now`, or compute it in each
branch, so that the borrow checker is satisfied.

- [ ] **Step 4: Run the tests**

Run: `CARGO_TARGET_DIR=$PWD/target ~/.cargo/bin/cargo test --lib changed_settings_tests`
Expected: 2 passed.

- [ ] **Step 5: Add a shortcut row's reset and Undo to the test file, and
  run them**

```rust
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
    harness.app.apply(Action::ShowSettingsPane(SettingsPane::Changed));
    harness.app.apply(Action::ResetChangedRow(ChangedRow::Key(row)));
    assert!(!harness.app.keymap.changed(layout, row));
    harness.app.apply(Action::UndoChangedRow(ChangedRow::Key(row)));
    assert!(harness.app.keymap.changed(layout, row));
}
```

Run: `CARGO_TARGET_DIR=$PWD/target ~/.cargo/bin/cargo test --lib changed_settings_tests`
Expected: 3 passed. If `layout()` is private to `app`, use
`crate::keymap::Layout::Mac` here.

- [ ] **Step 6: Commit**

```bash
git add src/app.rs src/app/changed.rs src/ui/changed_settings_tests.rs src/ui/mod.rs
git commit -m "Reset a changed setting or shortcut, and undo it, for a visit"
```

---

### Task 6: Reset all

**Files:**
- Modify: `src/app/changed.rs`, and `src/app.rs`'s `Action::ConfirmResetSettings` (line 3050)
- Test: `src/ui/changed_settings_tests.rs`

- [ ] **Step 1: Write the failing test**

```rust
#[test]
fn reset_all_resets_every_listed_row_but_the_language_the_look_and_the_switch() {
    let mut harness = changed_two();
    harness.app.apply(Action::SetOption(OptionValue::Look(Some(
        crate::settings::LookChoice::Omarchy,
    ))));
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
}

#[test]
fn cancel_leaves_everything_as_it_was() {
    let mut harness = changed_two();
    harness.app.apply(Action::ResetSettings);
    harness.app.apply(Action::ConfirmResetSettings(false));
    assert_eq!(harness.app.settings.page_size, 500);
}
```

Setting the look can switch `harness.app.look`. If it does, either set the
look in the settings without applying it (`change_settings` with
`settings.look = Some(..)`), or use `Language` in its place:
`OptionValue::Language(crate::settings::Language::…)`, with any variant
that is not the default.

- [ ] **Step 2: Run them and see the first fail**

Run: `CARGO_TARGET_DIR=$PWD/target ~/.cargo/bin/cargo test --lib reset_all_resets`
Expected: FAIL. `reset_options()` of Changed is empty, so nothing resets.

- [ ] **Step 3: Implement.** In `src/app/changed.rs`:

```rust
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
```

In `ConfirmResetSettings`, change `if let Some(pane) = asked && reset { … }`
to:

```rust
                if let Some(pane) = asked
                    && reset
                {
                    if pane == crate::model::SettingsPane::Changed {
                        self.reset_all_changed();
                    } else {
                        // … the block that is there now, unchanged
                    }
                }
```

`reset_all_changed` reads `pane` from the dialog's `resetting`, which this
arm has already taken. `take_written` keeps the rows through
`keep_changed_rows`, which still finds the pane shown.

- [ ] **Step 4: Run them**

Run: `CARGO_TARGET_DIR=$PWD/target ~/.cargo/bin/cargo test --lib changed_settings_tests`
Expected: 5 passed.

- [ ] **Step 5: Commit**

```bash
git add src/app.rs src/app/changed.rs src/ui/changed_settings_tests.rs
git commit -m "Reset all from Settings › Changed, leaving the language, look and server switch"
```

---

### Task 7: Settings opens on Changed when something differs

**Files:**
- Modify: `src/app.rs` `Action::ShowSettings` (line 2839)
- Test: `src/ui/changed_settings_tests.rs`

- [ ] **Step 1: Write the failing test**

```rust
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
    harness.app.apply(Action::SetOption(OptionValue::PageSize(500)));
    harness.app.apply(Action::ShowSettings);
    assert_eq!(shown(&harness), SettingsPane::Changed);
    assert_eq!(page(&harness).kept, vec![ChangedRow::Option(OptionId::PageSize)]);
    // The Omarchy look has no Changed pane until run 2.
    harness.app.apply(Action::CloseDialog);
    harness.set_look(Look::omarchy());
    harness.app.apply(Action::ShowSettings);
    assert_eq!(shown(&harness), SettingsPane::General);
}
```

- [ ] **Step 2: Run it and see it fail**

Run: `CARGO_TARGET_DIR=$PWD/target ~/.cargo/bin/cargo test --lib settings_opens_on_changed`
Expected: FAIL, because Settings opens on General.

- [ ] **Step 3: Implement.** Replace the body of `Action::ShowSettings`:

```rust
            Action::ShowSettings => {
                // Asked for while it is open, it stays as it is.
                if self.settings_may_open() {
                    // On what differs, where anything does. The terminal
                    // look has no Changed pane yet (run 2).
                    let now = self.changed_rows();
                    let changed = !self.look.terminal && !now.is_empty();
                    let dialog = crate::model::SettingsDialog {
                        pane: if changed {
                            crate::model::SettingsPane::Changed
                        } else {
                            crate::model::SettingsPane::General
                        },
                        changed: crate::model::ChangedPage {
                            kept: if changed { now } else { Vec::new() },
                            undo: Vec::new(),
                        },
                        ..Default::default()
                    };
                    self.dialog = Some(Dialog::Settings(Box::new(dialog)));
                    self.list_fonts();
                }
            }
```

`ShowAgentSettings`, `ShowSettingsPane` from outside Settings, quick open
and `:update` keep their own pane. Leave them as they are.

- [ ] **Step 4: Run the whole lib suite.** Other tests that change an
  option and then expect `ShowSettings` to show General will fail now.

Run: `CARGO_TARGET_DIR=$PWD/target ~/.cargo/bin/cargo test --lib 2>&1 | grep -E "^test .* FAILED|test result"`
Expected:
- The new test passes.
- For each failure, read it. If it changed an option before
  `ShowSettings` and works on General, add
  `harness.app.apply(Action::ShowSettingsPane(SettingsPane::General));`
  after `ShowSettings`. Most of them already go through an `on_the_pane`
  helper that names its pane, so they won't fail.
- Fix only failures of that kind. Report any other failure.

The machine's Redis is Valkey, and the `redis.rs` probe test fails for
that reason alone. Run with `--no-fail-fast` if it stops the run.

- [ ] **Step 5: Commit**

```bash
git add src/app.rs src/ui
git commit -m "Open Settings on Changed when a setting differs from its default"
```

---

### Task 8: The nav: Changed first, its count, a rule

**Files:**
- Modify: `src/ui/settings/sheet.rs`: `nav` (line 345), `show` (it calls
  `nav`), and `Asked` (line 133)
- Modify: `src/ui/settings/mod.rs`: where `sheet::Asked` is built (line 534)
- Test: `src/ui/changed_settings_tests.rs`

- [ ] **Step 1: Write the failing test**

```rust
#[test]
fn changed_is_the_first_item_of_the_nav_and_says_its_count() {
    let mut harness = changed_two();
    let tree = harness.settle();
    let changed = crate::testing::bounds(&tree, "Changed, 2", egui::accesskit::Role::Button).unwrap();
    let general = crate::testing::bounds(&tree, "General", egui::accesskit::Role::Button).unwrap();
    assert!(changed.bottom() <= general.top(), "{changed:?} {general:?}");
    harness.app.apply(Action::ResetSettings);
    harness.app.apply(Action::ConfirmResetSettings(true));
    assert!(harness.has("Changed"));
}
```

- [ ] **Step 2: Run it and see it fail**

Run: `CARGO_TARGET_DIR=$PWD/target ~/.cargo/bin/cargo test --lib changed_is_the_first_item_of_the_nav`
Expected: FAIL, because there is no node "Changed, 2".

- [ ] **Step 3: Implement**
  - Add to `Asked`:

```rust
    /// Settings › Changed's rows, each with whether it still differs.
    pub(super) changed: Vec<(crate::changed::ChangedRow, bool)>,
```

  - Build it in `mod.rs`'s constructor. The dialog is in scope there; if it
    is not, pass `&dialog.changed.kept` in:

```rust
        changed: crate::changed::listed(
            &app.settings,
            &app.keymap,
            (app.layout(), app.look.terminal),
            kept,
        ),
```

  - In `nav`, pass `asked.changed` in the tuple with `offered`, and count
    the rows that still differ:
    `let count = changed.iter().filter(|(_, now)| *now).count();`.
  - For `SettingsPane::Changed`:
    - The accessible name is `"Changed, {n}"` when `count > 0`; the format
      comes from the catalogue as `msgid("Changed, {n}")`. With nothing
      changed, the name is `"Changed"`.
    - Paint a pill at the item's right, as the canvas draws it:
      - 18 high and at least 18 wide, 6 of padding on each side, fully
        round.
      - Filled in `palette.accent`, with the number in
        `palette.on_accent` (or the token the sheet uses for text on the
        accent; `grep -n "on_accent\|on_primary" src/theme.rs` finds it)
        in the Tag role.
      - Draw it where the Updates dot is drawn.
  - Items after Changed move down by 9: a 1 px rule in `palette.outline`,
    4 below Changed and 4 above General, from the nav's left padding to its
    right. Change `top + line + 10.0 + index as f32 * (NAV_ITEM + 2.0)` to
    add `9.0` when `index > 0`.

- [ ] **Step 4: Run it**

Run: `CARGO_TARGET_DIR=$PWD/target ~/.cargo/bin/cargo test --lib changed_settings_tests`
Expected: 7 passed.

- [ ] **Step 5: Commit**

```bash
git add src/ui/settings
git commit -m "Put Changed first in the Settings sidebar, with its count"
```

---

### Task 9: The words a value is shown in

**Files:**
- Create: `src/ui/settings/changed_sheet.rs` (this function first; Task 10
  adds the pane)
- Modify: `src/ui/settings/mod.rs`: add `mod changed_sheet;` beside
  `mod keyboard_sheet;`

- [ ] **Step 1: Write the failing test** at the bottom of `changed_sheet.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_said_in_the_words_their_controls_use() {
        let look = crate::theme::Look::macos();
        let defaults = defaults_shown(false);
        let say = |option| words(option, &defaults, &look, crate::i18n::Locale::English);
        assert_eq!(say(OptionId::Timestamps), "To the second");
        assert_eq!(say(OptionId::Indent), "2 spaces");
        assert_eq!(say(OptionId::Theme), "System");
        assert_eq!(say(OptionId::RowHeight), "Regular");
    }
}
```

Before you write the test, check these defaults in `Settings::default()`:
- `Timestamps::Second`
- `Indent::Two`
- the theme following the system
- `RowHeight::Regular`

If one differs, change the expected words to match. The test checks the
words, not the defaults.

- [ ] **Step 2: Implement `defaults_shown` and `words`.** Each word below is
  the one the control already uses in `sheet.rs::control`. Use them as
  they are; there are no new words here. Use the locale-aware helpers in
  `super::` for the rest.

```rust
//! Settings › Changed on the sheet (macOS, Windows): each listed row with
//! its control, its default and its reset, under its pane's name.

use crate::i18n::{Locale, gettext, msgid};
use crate::settings::{
    Autocomplete, Commas, EditorKeys, EnvBar, Indent, KeywordCase, NewTab, OptionId,
    OptionValue, RowHeight, RunScope, Settings, TableList, Timestamps,
};
use crate::theme::Look;

/// The defaults as the window shows them in a look (`settings::shown`'s
/// rules): a value that follows the look is the look's.
pub(super) fn defaults_shown(terminal: bool) -> Settings {
    let mut settings = Settings::default();
    settings.zebra = Some(settings.zebra_in(terminal));
    settings.font_size = Some(settings.font_size_in(terminal));
    settings.editor_keys = Some(settings.editor_keys_in(terminal));
    settings.line_numbers = Some(settings.line_numbers_in(terminal));
    settings.keywords = Some(settings.keywords_in(terminal));
    settings
}

/// `option`'s value in `settings`, in the words its control says it in.
pub(super) fn words(option: OptionId, settings: &Settings, look: &Look, locale: Locale) -> String {
    let say = |text| gettext(locale, text);
    let on_off = |on: bool| say(if on { "On" } else { "Off" });
    match settings.value(option) {
        OptionValue::Language(language) => super::language_text(locale, language, None),
        OptionValue::OnLaunch(launch) => super::launch_text(locale, &launch, &[]),
        OptionValue::PageSize(size) => crate::i18n::number(locale, size),
        OptionValue::Timestamps(Timestamps::Second) => say("To the second"),
        OptionValue::Timestamps(_) => say("Full precision"),
        OptionValue::Tz(zone) => super::zone_text(locale, &zone, None),
        OptionValue::GroupDigits(grouped) => {
            if grouped.unwrap_or_default() {
                crate::i18n::numbers::group_number(locale, "1240.50").into_owned()
            } else {
                "1240.50".to_owned()
            }
        }
        OptionValue::IdleDisconnect(idle) => super::idle_text(locale, idle),
        OptionValue::LogDays(days) => super::days(locale, days),
        OptionValue::Look(choice) => say(if choice.is_some_and(crate::settings::LookChoice::terminal) {
            "Omarchy"
        } else {
            "Classic"
        }),
        OptionValue::Theme(_) => say(match settings.theme.mode() {
            crate::desktop_theme::Mode::Light => "Light",
            crate::desktop_theme::Mode::Dark => "Dark",
            crate::desktop_theme::Mode::System => "System",
        }),
        OptionValue::InterfaceScale(scale) => format!("{}%", scale.percent()),
        OptionValue::Font(font) => font.unwrap_or_else(|| say("Default")),
        OptionValue::FontSize(size) => size.map(|size| size.text()).unwrap_or_default(),
        OptionValue::RowHeight(height) => say(match height {
            RowHeight::Compact => "Compact",
            RowHeight::Regular => "Regular",
            RowHeight::Roomy => "Roomy",
        }),
        OptionValue::TableList(TableList::Flat) => say("Flat"),
        OptionValue::TableList(_) => say("Grouped by prefix"),
        OptionValue::EnvBar(EnvBar::Label) => say("Stripe only"),
        OptionValue::EnvBar(_) => say("Tint + stripe"),
        OptionValue::NewTab(NewTab::Connection) => say("Follow connection"),
        OptionValue::NewTab(_) => say("Read-only transaction"),
        OptionValue::RowLimit(limit) => crate::ui::sql_editor::limit_words(limit, look, locale),
        OptionValue::Timeout(Some(secs)) => crate::ui::sql_editor::time_words(secs, false, locale),
        OptionValue::Timeout(None) => say("Off"),
        OptionValue::RunScope(RunScope::All) => say("Whole tab"),
        OptionValue::RunScope(_) => say("Statement at cursor"),
        OptionValue::EditorKeys(Some(EditorKeys::Vim)) => say("Vim"),
        OptionValue::EditorKeys(_) => say("Standard"),
        OptionValue::Indent(Indent::Two) => say("2 spaces"),
        OptionValue::Indent(Indent::Four) => say("4 spaces"),
        OptionValue::Indent(_) => say("Tab"),
        OptionValue::Autocomplete(choice) => match Autocomplete::ALL.iter().position(|c| *c == choice) {
            Some(0) => say("As you type"),
            Some(1) => say("On {key}").replace(
                "{key}",
                crate::keymap::default_written(look, crate::keymap::Command::Complete).as_str(),
            ),
            _ => say("Off"),
        },
        OptionValue::Keywords(case) => match KeywordCase::ALL.iter().position(|c| Some(*c) == case) {
            Some(0) => say("UPPERCASE"),
            Some(1) => say("lowercase"),
            _ => say("Keep"),
        },
        OptionValue::Commas(Commas::Leading) => say("Leading"),
        OptionValue::Commas(_) => say("Trailing"),
        OptionValue::HistoryKeep(0) => say("Don't keep"),
        OptionValue::HistoryKeep(keep) => {
            say("{n} per connection").replace("{n}", &crate::i18n::number(locale, keep))
        }
        OptionValue::UpdatesCheck(check) => super::check_text(locale, check),
        // Every switch: On or Off.
        value => on_off(super::is_on(&value)),
    }
}
```

Adjust the code where the compiler or the code disagrees with it:
- `gettext`'s signature: `grep -n "pub fn gettext" crates/tabletist-core/src/i18n.rs`.
  If it takes a `Msgid`, use `say(msgid("…"))`, so that the extractor still
  sees each word.
- `Theme::mode()` and its `Mode` path: `settings/mod.rs::shown` uses them.
- `UiScale::percent`, `FontSize::text`, and whether a variant is `Copy`.
- The Autocomplete key: `sheet.rs` reads it from the live keymap with
  `crate::ui::keys::written(ui.ctx(), look, Command::Complete)`. Here the
  function has no `ctx`, so give `words` a `complete: &str` argument and
  pass that value in from the UI. Don't invent a `default_written`.
- `language_text` and `zone_text` take the system's language and zone.
  Pass `skin.language` and `skin.system` from the caller in place of
  `None`: give `words` a `&Skin` in place of `(look, locale)` if that is
  simpler, and build a `Skin` in the test from `sheet.rs`'s test helpers.
  `launch_text` likewise takes `skin.connections`.

- [ ] **Step 3: Run it**

Run: `CARGO_TARGET_DIR=$PWD/target ~/.cargo/bin/cargo test --lib changed_sheet::tests`
Expected: PASS.

- [ ] **Step 4: Commit**

```bash
git add src/ui/settings/changed_sheet.rs src/ui/settings/mod.rs
git commit -m "Say a setting's value in its control's words"
```

---

### Task 10: The pane

**Files:**
- Modify: `src/ui/settings/changed_sheet.rs` (add `content`)
- Modify: `src/ui/settings/sheet.rs`:
  - make `control`, `segments`, `write`, `link` and `pressed` `pub(super)`;
  - add the Theme segments to `control`;
  - call `content` from `show`.
- Test: `src/ui/changed_settings_tests.rs`

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn the_pane_lists_each_changed_setting_with_its_control_default_and_reset() {
    let mut harness = changed_two();
    // Each row's control, named as in its own pane.
    assert!(harness.has("Timestamps"));
    // Its reset button, named with what it resets to.
    assert!(harness.has("Reset Rows per page to 1,000"));
    harness.click("Reset Rows per page to 1,000");
    assert_eq!(harness.app.settings.page_size, Settings::default().page_size);
    // It stays, dimmed, with Undo.
    assert!(harness.has("Undo"));
    harness.click("Undo");
    assert_eq!(harness.app.settings.page_size, 500);
}

#[test]
fn open_general_shows_that_pane() {
    let mut harness = changed_two();
    harness.click("Open General");
    let Some(Dialog::Settings(dialog)) = &harness.app.dialog else { panic!() };
    assert_eq!(dialog.pane, SettingsPane::General);
}

#[test]
fn with_nothing_changed_it_says_so_and_reset_all_is_off() {
    let mut harness = Harness::new();
    harness.set_look(Look::macos());
    harness.app.apply(Action::ShowSettings);
    harness.app.apply(Action::ShowSettingsPane(SettingsPane::Changed));
    assert!(harness.has("Every setting is at its default"));
    harness.click("Reset all…");
    let Some(Dialog::Settings(dialog)) = &harness.app.dialog else { panic!() };
    assert!(!dialog.resetting);
}

#[test]
fn reset_all_asks_in_the_footer_and_escape_answers_no() {
    let mut harness = changed_two();
    harness.click("Reset all…");
    assert!(harness.has("Reset 2 changed settings to their defaults?"));
    harness.press(egui::Key::Escape);
    assert_eq!(harness.app.settings.page_size, 500);
}
```

Check two names before you run them:
- `harness.press`'s signature, at `src/testing.rs:355`.
- The label "Rows per page". `label(OptionId::PageSize)` in `mod.rs:37`
  gives the label; use it in the test if it differs.

- [ ] **Step 2: Run them and see them fail**

Run: `CARGO_TARGET_DIR=$PWD/target ~/.cargo/bin/cargo test --lib changed_settings_tests`
Expected: the four new tests fail, because the pane draws nothing.

- [ ] **Step 3: Theme segments in `control`.** Replace
  `OptionId::Theme => {}`. The tiles still draw Theme in Appearance; there,
  `content` never calls `row` for Theme.

```rust
        // Settings › Changed's row: the tiles don't fit one.
        OptionId::Theme => {
            let selected = match settings.theme.mode() {
                Mode::System => 0,
                Mode::Light => 1,
                Mode::Dark => 2,
            };
            if let Some(picked) = segmented(&[msgid("System"), msgid("Light"), msgid("Dark")], selected) {
                let choice = [ThemeChoice::System, ThemeChoice::Light, ThemeChoice::Dark][picked];
                actions.push(Action::SetOption(OptionValue::Theme(choice)));
            }
        }
```

- [ ] **Step 4: Write `content`** in `changed_sheet.rs`. It follows
  `sheet.rs::content`: the same title roles, the same `ScrollArea` held to
  `limit`, and rows 42 high. Columns, from the canvas, at the pane's width:
  - the label takes what is left;
  - Value is 290;
  - Default is 150;
  - the reset button is 28;
  - 12 between columns.

  The pane draws these parts, top to bottom:
  1. **Title and subtitle**, as `sheet.rs::content` writes them:
     - the title `msgid("Changed")`;
     - the subtitle `msgid("Every setting that differs from its default, from all panes. Change one here or reset it.")`.

     Right-align the **Reset all…** button on the title's line, with
     `widgets::ButtonSpec::new(&skin.say(msgid("Reset all…"))).disabled(&skin.say(msgid("Nothing to reset")))`
     when `changed::resettable` of the rows that differ now is empty. On a
     click, push `Action::ResetSettings`.
  2. **Column headings** in `TextRole::Secondary`, `palette.dim`:
     `msgid("Setting")`, `msgid("Value")` and `msgid("Default")`.
  3. **Groups.** For each run of rows with one `row.pane()`, draw a
     `widgets::section_label` with the pane's name. At its right end, draw
     a `link` reading `skin.say(msgid("Open {pane}")).replace("{pane}", &skin.say(pane.name()))`.
     When it is `pressed`, push `Action::ShowSettingsPane(pane)`.
  4. **An option row**, `(ChangedRow::Option(option), now)`:
     - The label is `said(.., label(option))`, followed by a 6 px
       `palette.accent` dot while `now`.
     - The Value cell is a child `Ui` with `id_salt(label(option))`, as
       `row_of` makes one; in it, call
       `super::sheet::control(&mut cell, (option, None), &asked.shown, skin, actions)`.
     - The Default cell is
       `words(option, &defaults_shown(look.terminal), ..)` in
       `TextRole::Secondary`, `palette.dim`.
     - When `!now`:
       - Draw the whole row at 55% opacity: `ui.multiply_opacity(0.55)`
         on the row's child `Ui`.
       - The Default cell reads
         `skin.say(msgid("Back to {default}")).replace("{default}", …)`.
       - If `dialog.changed.undo` has the row, draw a `link`
         `msgid("Undo")` after it, which pushes
         `Action::UndoChangedRow(row)`.
     - When `now`, draw the reset button: a 22×22 icon button with the
       arrow glyph the Keyboard pane's per-row reset uses
       (`keyboard_sheet.rs:530` draws it; reuse that helper and make it
       `pub(super)` there).
       - Name it with
         `skin.say(msgid("Reset {setting} to {default}"))`, filled in.
       - Its tooltip is `skin.say(msgid("Reset to {default}"))`.
       - A click pushes `Action::ResetChangedRow(row)`.
  5. **A shortcut row**, `(ChangedRow::Key(key_row), now)`: use
     `keyboard_sheet::key_row` for the label and the caps. Make it
     `pub(super)` and give it a `columns` argument so that it lays out in
     this pane's columns. If that would change the Keyboard pane, write a
     smaller `key_cells` beside it instead, which calls the same `caps` and
     pushes the same `Action::RecordKeys(Recorded::Row(row))`.
     - The Default cell is `caps` of `crate::keymap::defaults(layout, row)`
       written by `key_written`.
     - The reset tooltip is `msgid("Reset to default keys")`.
     - The rest is as for an option.
  6. **Nothing listed:**
     - `msgid("Every setting is at its default")` in `TextRole::UiBodyStrong`;
     - under it, `msgid("Settings you change in any pane show up here.")`
       in `palette.dim`;
     - both centred in the rows' room.

  Its signature:

```rust
pub(super) fn content(
    ui: &mut egui::Ui,
    asked: &super::sheet::Asked,
    dialog: &crate::model::SettingsDialog,
    limit: f32,
    skin: &super::sheet::Skin,
    actions: &mut Vec<crate::model::Action>,
)
```

In `sheet.rs::show`, replace `SettingsPane::Changed => {}` with
`SettingsPane::Changed => super::changed_sheet::content(&mut pane, asked, dialog, limit, skin, actions),`.

- [ ] **Step 5: The footer asks Reset all.** In `sheet.rs::footer`:
  - While `asking == Some(SettingsPane::Changed)`, the question is
    `skin.say(msgid("Reset {count} changed settings to their defaults?")).replace("{count}", &number)`,
    where `number` is `crate::i18n::number(locale, n)` and `n` is
    `changed::resettable` of `answers.changed`'s rows that differ now.
  - When `changed::held_back` of those rows isn't empty, add a second part
    before the question in `palette.dim`, chosen from whole sentences:
    - `msgid("Language stays as it is.")`
    - `msgid("Look stays as it is.")`
    - `msgid("Agents stay as they are.")`
    - `msgid("Language and Look stay as they are.")`
    - `msgid("Language and Agents stay as they are.")`
    - `msgid("Look and Agents stay as they are.")`
    - `msgid("Language, Look and Agents stay as they are.")`

    Use a `match` on the held-back slice, so that each sentence is one
    msgid; never build one from pieces.
  - The yes link reads
    `skin.say(msgid("Reset {count}")).replace("{count}", &number)`.
  - When the Changed pane is not asking, don't push the
    `msgid("Reset to defaults")` link: the header has Reset all….

- [ ] **Step 6: Run the tests**

Run: `CARGO_TARGET_DIR=$PWD/target ~/.cargo/bin/cargo test --lib changed_settings_tests`
Expected: all 11 pass.

- [ ] **Step 7: Look at it by eye, locally.** Add a throwaway test to
  `src/shots.rs` that opens the Changed pane over the Bookshop demo data:
  - Make the canvas's eight changes: page size, timestamps, idle, theme,
    row height, indent, keywords, and Format on F5.
  - Render it with `Harness::for_shots` in the macOS look, light and dark,
    and in the Windows look.

Run: `CARGO_TARGET_DIR=$PWD/target ~/.cargo/bin/cargo test --lib --features shots <the test's name>`

  Open the PNGs, compare them by eye with MacSettingsChanged, and fix what
  is off. Then `git checkout -- src/shots.rs`. The pictures are never
  committed or pushed.

- [ ] **Step 8: Commit**

```bash
git add src/ui/settings src/ui/changed_settings_tests.rs
git commit -m "Draw Settings › Changed on the sheet"
```

---

### Task 11: Words, in English, Russian and pt-BR

**Files:**
- Modify: `assets/i18n/tabletist.pot`, `assets/i18n/ru.po`, `assets/i18n/pt-BR.po`

- [ ] **Step 1: Extract.** Run `sh assets/i18n/update.sh`; read the script
  first to see what it needs. Then
  `git diff --stat assets/i18n`. The new msgids show in all three files
  with an empty `msgstr`.

- [ ] **Step 2: Translate each new entry**, in the voice of the catalogue
  around it:
  - **ru:** "Changed" is already "Изменённые" (the Keyboard switch's). Use
    the same word for the pane's name. "Reset all…" is "Сбросить всё…",
    and "Undo" exists.
  - **pt-BR:** "Alterados" for Changed. The pt-BR entries join the native
    review that is still open for that run.
  - Keep `{n}`, `{count}`, `{pane}`, `{setting}` and `{default}` as they
    are.
  - "Changed, {n}" is a screen reader's name. Translate it as one.

- [ ] **Step 3: Run the catalogue tests**

Run: `CARGO_TARGET_DIR=$PWD/target ~/.cargo/bin/cargo test -p tabletist-core every_ && CARGO_TARGET_DIR=$PWD/target ~/.cargo/bin/cargo test --lib language`
Expected: PASS.

- [ ] **Step 4: Commit**

```bash
git add assets/i18n
git commit -m "Translate Settings › Changed into Russian and Brazilian Portuguese"
```

---

### Task 12: The whole suite, and the run's end

- [ ] **Step 1:**

```bash
CARGO_TARGET_DIR=$PWD/target ~/.cargo/bin/cargo fmt --check && CARGO_TARGET_DIR=$PWD/target ~/.cargo/bin/cargo clippy --all-targets -- -D warnings && CARGO_TARGET_DIR=$PWD/target ~/.cargo/bin/cargo test --workspace --no-fail-fast
```

Expected: clean and green. The Valkey probe test in `redis.rs` is the one
known failure on this machine.

- [ ] **Step 2: Type-check for Windows and macOS.** Use a scratch crate
  (memory: cross-check-other-platforms) for any `cfg!(target_os)` code this
  run touched. The footer has one.
- [ ] **Step 3:** Stop. Report to Igor:
  - what was built;
  - the local renders, by path;
  - that the Omarchy look is run 2.

  Open the PR only when he asks.

---

## Self-review

- **Spec coverage:**
  - The pane, first with a rule: Tasks 1 and 8.
  - What it lists, per look: Task 2.
  - Kept rows: Tasks 2 and 5.
  - The count: Task 8.
  - Opening on Changed: Task 7.
  - The header, columns, groups and Open links: Task 10.
  - Controls in place: Task 10, which reuses `control`.
  - Theme segments: Task 10.
  - Default words: Task 9.
  - The reset button and tooltip: Task 10.
  - The dimmed row and Undo: Tasks 5 and 10.
  - Shortcut rows with recording: Task 10.
  - Reset all and its question: Tasks 6 and 10.
  - Leaving the three held-back options: Tasks 2 and 6.
  - The empty state: Task 10.
  - The footer: Task 10.
  - Words: Task 11.
  - The Omarchy look: run 2. `listed_in(true)` keeps it out, and Task 7
    keeps it opening on General.
- **Names used across tasks:** `ChangedRow`, `candidates`, `rows_now`,
  `listed`, `resettable`, `held_back`, `HELD_BACK`, `ChangedPage { kept, undo }`,
  `Before`, `ResetChangedRow`, `UndoChangedRow`, `changed_rows`,
  `keep_changed_rows`, `reset_changed_row`, `undo_changed_row`,
  `reset_all_changed`, `defaults_shown`, `words`, `content`.
- **Checks left to the engineer:** several steps tell the engineer to check
  a name against the code before running, such as a field, a helper's
  signature or an enum's path. Each says where to look and what to do if
  the name differs. The plan was written from reading those places, but
  not from compiling.
