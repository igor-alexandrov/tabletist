# Settings › Changed

A new first pane in Settings that lists every setting that differs from its
default, across all panes: options and shortcuts together. You can change a
row there with its own control or reset it to the default. Today, to see
what you have changed, you have to open each pane and look for the dot. The
Keyboard pane has its own Changed filter, but no other pane has one.

The design is on the canvas (version 279, approved 2026-12-12), on the
Settings page in the column left of General:

- MacSettingsChanged
- MacSettingsChangedStates
- OmarchySettingsChanged
- OmarchySettingsChangedStates

The Windows look and the Linux classic look follow the Mac boards, with
Ctrl in place of ⌘, as the other panes do.

## What exists

- `SettingsPane` (`crates/tabletist-core/src/model.rs`) is General,
  Appearance, Editor, Keyboard, Agents and Updates. `listed()` leaves Agents
  out where `endpoint::AVAILABLE` is false.
  - `options()` gives each pane's options.
  - `reset_options()` gives what the pane's Reset to defaults puts back. It
    leaves out the language, the look and the agents' server switch.
  - `rows()` gives the terminal look's cursor rows, as a static slice.
- `OptionId` (`crates/tabletist-core/src/settings.rs`):
  - `ALL` lists 41 options, and `key()` is each one's place in
    settings.toml.
  - `default_value()` is `Settings::default().value(option)`.
  - `OptionValue::set` writes a value.
  - `OptionValue::for_look` leaves a look's own default unset.
- Shortcuts:
  - `Keymap::changed(layout, row)` says whether a row's keys differ from
    the defaults of the look's layout.
  - `keyboard::changed_count` gives how many rows differ.
  - `Action::ResetRow(row)` puts one row's keys back.
  - `Action::ResetAllKeys` puts every row's keys back, after
    `AskResetAllKeys`.
- Settings always opens on General: `Action::ShowSettings` sets
  `SettingsDialog::default()` in `src/app.rs`. Nothing remembers the pane
  that was shown last. The sticky on the canvas said otherwise; that was
  wrong.
- macOS and Windows (`src/ui/settings/sheet.rs`):
  - `nav` draws the sidebar.
  - `row` draws one option with its control.
  - `footer` asks Reset to defaults in place of its links.
- The Keyboard pane (`keyboard_sheet.rs`) draws key caps that record a new
  key when clicked.
- The Omarchy look (`src/ui/settings/terminal.rs`):
  - `nav` draws the pane list.
  - `option_row` draws one option row.
  - `stepped_text` gives a value's words.
  - The screen's keys are read in `settings/mod.rs::asked`. **R**
    (`SettingsReset`) resets the option under the cursor. **enter**
    (`SettingsOpenRow`) opens what the row shows.

## The pane

`SettingsPane::Changed` comes first in `listed()`. A rule separates it from
the other panes in the sidebar (Mac) or the pane list (Omarchy). Its name
is "Changed".

### What it lists

Rows come in the order the panes have them, grouped under each pane's name:
General, Appearance, Editor, Keyboard, Agents, Updates. A row is listed when
either:

- **It is changed:**
  - An option counts when its value as the look shows it differs from its
    default as the look shows it, and the look's own panes have a row for
    it. A value written equal to the look's own default, such as Theme set
    to System or Keywords set back to the look's case, does not count. For example, Interface
    scale is not listed in the Omarchy look and Font size is not listed in
    the Mac look, since neither pane shows them there.
  - A shortcut counts when `keymap.changed(layout, row)` for the look's
    layout.
- **Or it was listed earlier during this visit to the pane.** A row you
  reset, or set back to its default with its control, stays where it is,
  dimmed, until you show another pane or close Settings. Rows don't move
  under the pointer or the cursor. Coming back to the pane lists only what
  differs then.

The language, the look and the agents' server switch are listed like any
other option when they differ.

### Count

The sidebar entry shows how many rows are changed now. Dimmed rows that are
back at their default don't count.

- **Mac:** an accent pill after the name, as drawn. A screen reader hears
  "Changed, 8". With nothing changed there is no pill, and the reader hears
  "Changed".
- **Omarchy:** "changed 8", with the number in the accent.

### Opening Settings

Settings opens on Changed when at least one row is changed, and on General
when nothing is (Igor, 2026-12-12). This is for `Action::ShowSettings`, the
menu item and its key. Anything that opens Settings on a particular pane
still opens on that pane:

- the Agents tab (`ShowAgentSettings`);
- History's Open Settings › Editor (`ShowSettingsPane`);
- quick open's options (`asked`);
- `:update`.

## macOS and Windows

As MacSettingsChanged shows:

- **Header:**
  - The title "Changed".
  - The subtitle: "Every setting that differs from its default, from all
    panes. Change one here or reset it."
  - **Reset all…** at the right, disabled when nothing is changed.
- **Column headings:** Setting · Value · Default · and a narrow column for
  the reset button.
- **Groups:** each pane's name, with "Open <pane>" at the right end. The
  link shows that pane (`ShowSettingsPane`).
- **An option row:**
  - Its label and a changed dot.
  - In the Value column, the same control the option has in its own pane:
    the pane's `row`/`control`.
  - Theme takes the System / Light / Dark segments, since its tiles don't
    fit a row.
  - The Default column gives the default value in the words the control
    uses ("To the second", "1,000", "System").
- **A shortcut row:**
  - The command's name, then its scope when the Keyboard pane shows one
    ("Editor").
  - The key caps. Clicking them records a new key, as in the Keyboard pane,
    with the same refusals and swap offer.
  - The Default column gives the default keys as caps.
- **The reset button:**
  - A small icon button with the tooltip "Reset to <default>". For a
    shortcut, the tooltip is "Reset to default keys".
  - A screen reader hears "Reset <setting> to <default>".
  - It is hidden on a row that is already back at its default.
- **A row after a reset**, or set back to its default by its control:
  - The row is dimmed and the dot is gone. As the states artboard draws
    it, the control gives way to "Back to <default>" in the Value column,
    and the Default cell is empty.
  - An **Undo** link at the row's right end, where the reset button was,
    puts back the value the row had just before. It sets that option's
    value again, or that shortcut row's keys again, and nothing else.
    Reset all leaves an Undo on each row it reset. A later change to the
    row, from its control or the file, takes the Undo away: it would undo
    that change too (reviews on #448, 2026-12-14).
  - The row stays listed as described above.
- **Reset all…:** the footer asks, in place of its links, the way Reset to
  defaults asks today.
  - The question: "Reset N changed settings to their defaults?" N counts
    what Reset all will reset.
  - Reset all leaves the language, the look and the agents' server switch
    as they are, as each pane's Reset to defaults does (Igor, 2026-12-12).
    When any of the three is listed, the question names those in a line
    under it: "Language and Look stay as they are." Each keeps its own
    reset button.
  - Reset all also leaves how much query history is kept (Igor,
    2026-12-13): brought down to its default it would delete saved
    queries, which no Undo brings back. Editor's own Reset to defaults
    still resets it. When it is listed, the question adds "Query history
    stays as it is." Its row keeps its own reset button, which asks first
    where it would keep fewer than now, or from Don't keep (what that
    left may be more than the default), in the footer as Don't keep does:
    "Keep only the last 1,000 queries of each connection?" with a danger
    **Reset** and **Cancel**, and under it "The older ones are deleted for
    good." Its Undo asks the same where it would put back a smaller number
    than now, with **Undo** for Reset. Where the question and its answers
    do not fit side by side, the question goes under them too, wrapped
    (reviews on #448, 2026-12-13). A change to how much is kept, from the
    row's menu or the file, puts this question or Don't keep's away: it
    was asked of the number before (reviews on #448, 2026-12-14).
  - When the held-back options are the only changed rows, Reset all… is
    disabled.
  - The buttons: **Cancel** and a danger **Reset N**. Esc or a click
    outside the sheet answers Cancel.
  - Yes sets every other listed option to its default and resets every
    changed shortcut row. Connections and history are not settings and are
    left alone.
- **Nothing changed:**
  - The header is the same.
  - In place of the rows, the message "Every setting is at its default",
    and under it "Settings you change in any pane show up here."
  - Reset all… is disabled.
- **Footer:** as on the other panes (the settings.toml path, Reveal,
  Export…).

## Omarchy

As OmarchySettingsChanged shows:

- **Header:** "settings › changed".
- **Rows:** option · value · default, under each pane's name in lower case.
  - The value steps with h/l and toggles with space, as in the option's own
    pane (`option_row`).
  - The default is in the dim colour.
  - A shortcut row shows its command, its scope and its keys. Changing its
    keys is done in the Keyboard pane (enter); h/l does nothing on it.
- **The cursor row** gets the selection ground, and "· R resets" after its
  default.
- **Keys:**
  - j/k move.
  - h/l change.
  - space toggles.
  - **R** resets the row under the cursor: an option to its default, a
    shortcut row's keys (`ResetRow`).
  - **enter** opens the row in its own pane with the cursor on it. For a
    shortcut, that is the Keyboard pane at that row.
  - ctrl+e opens the file.
  - ctrl+h/l switches panes.
  - esc closes.
  - There is no key to reset everything; ctrl+e is the way to do that.
- **After R:**
  - The row is dimmed and reads "back to default".
  - The status line says "theme reset to system" for 4 s.
  - The row stays until you leave the pane.
  - There is no undo key; l or h sets the value again.
- **The aside:**
  - The settings.toml lines the listed rows have, under their table
    headings, as the file writes them.
  - The heading "changed lines".
  - The cursor row's line on the selection ground.
- **Footer:** j/k move · h/l change · space toggle · R reset option · enter
  open in its pane · ctrl+e open file in $EDITOR · esc close.
- **Nothing changed:** "nothing changed · every option is at its default"
  in place of the rows, and an empty aside.

## Words

New strings for the interface:

- Changed
- Every setting that differs from its default, from all panes. Change one
  here or reset it.
- Reset all…
- Setting
- Value
- Default
- Open {pane}
- Reset to {default}
- Reset to default keys
- Reset {setting} to {default}
- Back to {default}
- Undo
- Reset {count} changed settings to their defaults?
- {names} stay as they are. (One, two or all three of Language, Look and
  Agents; the line is said whole, not built from pieces.)
- Reset {count}
- Every setting is at its default
- Settings you change in any pane show up here.
- The Omarchy words:
  - changed
  - changed lines
  - back to default
  - {option} reset to {default}
  - nothing changed · every option is at its default
  - enter open in its pane
  - every option that differs from its default · enter on a row opens it
    in its pane

Some of these already exist. Each new one goes into the Russian and pt-BR
catalogues. The pt-BR ones join the native review that is still open.

## Tests

The tests are behaviour tests in the existing headless suites. No test
checks the design or pixels.

- **Core:**
  - The list for given settings and keymap, per look, including:
    - rows you reset during a visit stay listed;
    - an option the look has no row for is left out.
  - The count.
  - Settings opens on Changed when something differs and on General when
    nothing does. The other ways in keep their pane.
  - Reset all leaves the language, the look and the server switch, and its
    count leaves them out.
  - Undo puts back exactly one row.
- **macOS:**
  - Changed is the first nav item, named with its count.
  - Each row's control changes the setting in place.
  - The reset button resets the setting.
  - The row stays, dimmed, until the pane changes.
  - Undo works.
  - Reset all… asks, and Cancel and Esc leave everything as it was.
  - "Open General" shows General.
  - The empty state.
  - Recording a key from a shortcut row.
- **Omarchy:**
  - The nav and the rows.
  - h/l and space change the row.
  - R resets the row and sets the status line.
  - enter opens the pane at the row.
  - The aside's lines.
  - The empty state.

## Runs

Two runs, a PR each:

1. **Core and macOS/Windows:** the pane, its list and count, the reset
   and Undo, and Reset all…, plus the words for both looks.
2. **Omarchy:** the screen, its keys and the aside.

## Decisions

Igor answered three questions on 2026-12-12:

1. Settings opens on Changed when something differs, and on General when
   nothing does.
2. Reset all… leaves the language, the look and the agents' server switch
   alone, as the pane resets do.
3. Options a look has no control for are left out of that look's list.

On 2026-12-13, after review, Igor added: Reset all… also leaves how much
query history is kept.
