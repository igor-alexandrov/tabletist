# Sidebar search in the schema header

On macOS and Windows the sidebar opens with a box that looks like a search
field: a magnifier, "Find any object…" and ⌘P (Ctrl+P on Windows). It is a
button. A click opens quick open, and it never shows a caret, so it reads
as a text field that does not work. Its ⌘P is the part worth keeping: it is
the one place the window says how to reach quick open.

This change takes the row out. Quick open's way in becomes a small button
in the schema header, a magnifier and the key, beside the tree/flat switch
and Reload. The tree starts 52 pt higher. The Omarchy look keeps its real
filter line, and its key hints under the tree gain a line naming ctrl+p.

The design is on the canvas (version 276), on the SQL editor page under
"Sidebar search, option C": `MacSidebarSearch`, `MacSidebarSearchDark` and
`OmarchySidebarSearch`. Windows is the Mac's with Ctrl+P, drawn on the Mac
boards' last column.

## What exists

- `src/ui/sidebar.rs`:
  - `show` draws, at the top, `find_field` (macOS and Windows) or the
    terminal look's `/` filter line, then `schema_header`, the tree, and
    the footer (`sql_button` and `agents_button`, or `terminal_footer` and
    `agents_line`).
  - `find_field` is a field-shaped button: a click, or Enter or Space
    while it has the keyboard, opens quick open; a letter typed on it
    opens quick open with the letter in its field
    (`Action::QuickOpenTyped`). It claims `focus::Region::Search`, so F6
    and `FilterObjects` step to it. Its screen-reader name is "Find any
    object…".
  - `schema_header` draws a rule above itself on macOS and Windows, then
    the schema picker, and from the right Reload (28 square) and the
    tree/flat switch. The picker's name is cut to fit what the two leave.
  - `terminal_footer` paints four key hints (hide, tree, open, export
    table) in a box two lines tall (`FOOTER`).
- `src/ui/keys.rs`: on the start screen a typed letter goes to the start
  screen's search, unless `find_field_id` has the keyboard.
- `src/ui/workspace.rs` calls `sidebar::show` with seven arguments.
  Quick open is `App::dialog == Some(Dialog::QuickOpen(_))`.
- `docs/src/content/docs/browsing-data.md` says the sidebar's
  "Find any object…" field opens quick open.

## The design

### macOS and Windows

- **No row above the schema header.** The sidebar starts with the header,
  10 above and 6 below its 28 pt row, with no rule over it (it is the
  sidebar's first line).
- **The find button.** In the header, right to left: Reload, 2, the
  tree/flat switch, 2, the button. It is 28 tall: 6, a 14 pt magnifier, 5,
  the keycap, 4. The keycap is the key as the keymap writes it (⌘P,
  Ctrl+P, or the person's own key) in the shortcut text, 3 in from a 1 pt
  border with a 4 pt radius, 16 tall.
- **States**, as the icon buttons beside it have them: the hover fill and
  a brighter magnifier under the pointer, the pressed fill while held, and
  the focus ring drawn by `focus.rs`. While quick open shows, the button is
  lit: the selection fill, the magnifier, keycap text and keycap border in
  the accent.
- **What it does.** A click, or Enter or Space while it has the keyboard,
  opens quick open. A letter typed while it has the keyboard opens quick
  open with the letter in its field, as the old field did. It claims
  `focus::Region::Search`, so F6 reaches it where it reached the field
  (and `FilterObjects`, where a key is bound to it: macOS and Windows bind
  none). Tab reaches it in its place on the row: after the
  schema menu (the field came before it), then Reload and the switch.
- **Tooltip and name.** The tooltip is "Find any object" and the key at
  65%, the Components' tooltip. A screen reader reads a button named "Find
  any object", pressed while quick open shows.
- **Room.** The keycap shows when the schema's whole name, and its badge,
  fit beside the button with the keycap. Otherwise the button is the 28 pt
  magnifier alone, and only then is the schema name cut. Where not even
  "…" and the badge fit beside the magnifier (a production schema's badge
  beside a long name, or a sidebar near its narrowest), the button goes
  too: the menu keeps its name and badge, and quick open's key still opens
  quick open. With no schema shown yet the same steps go by the button's
  own room. The tooltip names the key either way.

### Omarchy

- The `/ filter objects` line and the schema line stay as they are.
- The key hints under the tree gain a first line of their own:
  `ctrl+p find any object`, the key as the keymap writes it. The other four
  hints wrap under it as before. The line wraps to the footer's width, and
  the box grows to three lines, or to as many as the text wraps to (a
  narrow sidebar wraps both to two each).
- The key is in the text colour like the other keys, and in the accent
  while the tree has the keys; "find any object" is muted. A command with
  no key has no line: the hints move up, and the box stays three lines.

## Departures and decisions

| The canvas | What is built | Why |
| --- | --- | --- |
| The rules strip says a click, Space or Enter opens quick open | A typed letter does too, as the old field did | Keeps what the field did; the canvas board's rules text says so since version 276 |
| The Omarchy board's footer reads "ctrl+b hide · o other · t tree · enter open" | The app's four hints stay ("hide · tree · open · export table") under the new line | The board copied the older Main footer; only the new line is this change |
| Mac boards draw Data and Other tabs under the header | No tabs | The app has none; not part of this change |
| The boards draw the button at every width | Near the sidebar's narrowest, or beside a production badge that would be dropped, the button goes | The schema menu ran under the button below about 172 pt, and a long production schema lost its badge at the default width on Windows. The badge is a safety signal; ⌘P stays |

## Not in this change

- The website's screenshots still show the old field. They are retaken
  with the next round of site pictures.

## Tests

- The button opens quick open by click, Enter and typing (the field's test,
  moved to the button), and the old "Find any object…" field is gone.
- The button sits in the schema header's row, and is pressed while quick
  open shows.
- The button gives way: at the default width the button is wider than 28;
  narrowed, it is 28 with the name still drawn left of it; at the
  narrowest it is gone and the menu clears the switch.
- A production schema keeps its badge beside the button at the default
  width, and the menu clears the button at the narrowest.
- Omarchy: "find any object" is painted in the footer, its key in the text
  colour, and in the accent once the tree has the keys.
- The tests that found the field by name (`tab_reaches_the_main_controls`,
  `f6_steps_through_the_parts_of_the_window`, the window-size test) name
  the button. `widen_sidebar`, which dragged from right of the full-width
  field, drags from right of Reload.
