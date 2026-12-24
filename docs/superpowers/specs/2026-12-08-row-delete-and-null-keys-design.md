# Delete row on ⌘⌫, Set NULL on ⌫

In the macOS, Windows and Linux classic looks, Delete row is plain
Backspace/Delete today and Set NULL is Cmd/Ctrl+Backspace. Finder, Mail,
Numbers and most of the Mac put a destructive delete of a whole item on
⌘⌫ and leave plain ⌫ to clear what is selected; Excel and Google Sheets
clear the selected cells with Delete. Tabletist's own Connections list
already deletes a connection with ⌘⌫. This change swaps the two:

- **Delete row:** ⌘⌫ and ⌘⌦ (Ctrl+Backspace and Ctrl+Delete on Windows and
  Linux classic).
- **Set NULL:** ⌫ and ⌦ (Backspace and Delete), on a selected cell that is
  not being edited, and on every cell of a selected rectangle.

The Omarchy look keeps `dd` and `x`. Set to (designed, not built) keeps
⇧⌘⌫.

The design is on the canvas (version 257): MacSettingsKeyboard,
MacEditFlow, MacEditTypes, MacSetTo, MacSetToStates, MacDatePicker and
MacDatePickerStates. The Windows and Linux classic look is the Mac's with
Ctrl for ⌘. The Omarchy boards do not change.

## What exists

- `crates/tabletist-core/src/keymap.rs`:
  - `bind(C::SetNull, CELLS, keys(&[k("cmd+backspace")]).normal(), keys(&[k("x")]))`.
  - `bind(C::DeleteRow, GRID, keys(&[k("backspace"), k("delete")]), keys(&[k("dd")]))`.
  - Windows takes the Mac's keys with Ctrl for Cmd. GRID's Auto mode is
    normal mode, so neither command is read while a text field has the
    keyboard.
  - `DeleteConnection` is `cmd+backspace` in CONNECTIONS, `DiscardChanges`
    is `cmd+alt+backspace`, and `FormForgetPassword` is backspace/delete in
    PROMPT. None of them shares a scope with the two commands here.
- `src/ui/keys.rs`, the grid's keys: SetNull is read before DeleteRow, each
  chord with exactly its modifiers held (`held_is`), so ⌫ and ⌘⌫ never
  answer for each other. DeleteRow goes to `delete_selected`, which marks
  every selected row (up to 1,000) or restores them.
- `App::set_null` (`src/app/editing.rs`) sets the cursor's cell alone:
  - It refuses a NOT NULL column, and says why at the cell or under the
    row panel's field.
  - It does nothing with an editor open or on a locked cell.
  - On a cell that loaded NULL it reverts the pending change instead.
- There is no undo history. ⌘Z (`UndoCell`, `Action::RevertCell { cell: None }`)
  reverts the cursor's cell, or restores its row when that row is marked.
- A selection is the cursor plus a `Range`:
  - `Range::Cells` is a rectangle from an anchor, made by Shift with the
    arrows, a Shift-click or a drag.
  - `Range::Rows` is whole rows, made by a row number's click, ⇧Space or
    ⌘A.
- Hints that name the keys read them from the keymap, so they follow on
  their own:
  - the shortcuts dialog;
  - Settings › Keyboard;
  - the row panel's footer and its Restore line;
  - the table footer's add and delete hint.

## The change

1. **Keymap.** `DeleteRow` in GRID becomes `cmd+backspace`, `cmd+delete`.
   `SetNull` in CELLS becomes `backspace`, `delete`, still `.normal()`.
   The Omarchy keys stay.
2. **NULL across a rectangle.** With a `Range::Cells`, Set NULL acts on
   every cell of it, by today's rule for each cell:
   - A NOT NULL column's cells, locked cells and cells of a marked row are
     left as they are.
   - A cell that loaded NULL has its pending change reverted.
   - Any other cell becomes a pending NULL.

   Where the cursor's own cell is NOT NULL and no cell of the rectangle
   took a NULL, the cursor's cell says why, as today. From a field of the
   row panel, Set NULL is still that field's cell alone.
3. **⌘Z across a rectangle.** With a `Range::Cells`, Undo one cell reverts
   every cell of the rectangle, and restores each marked row the rectangle
   crosses. The selection stays after ⌫, so ⌘Z right after it takes the
   whole NULL back in one step: the "one undo step" the user chose. With
   no range or with whole rows it works as today.
4. **⌫ on whole rows.** With a `Range::Rows` selected and the keys on the
   grid, ⌫ and ⌦ set no NULL. A toast says "{key} deletes the selected
   rows", with the key read from the keymap (⌘⌫, Ctrl+Backspace). This
   catches the press of someone used to ⌫ deleting rows, at the place
   where they meant it.
5. **Docs.** `editing-data.md` and `keyboard-shortcuts.md` move the keys
   and say what ⌫ does on a selection.

## Departures, each for a yes

| # | The design or the earlier plan | This change | Why |
| --- | --- | --- | --- |
| D1 | "One undo step" for a NULL across several cells. | ⌘Z on the same rectangle reverts all of it (change 3). There is still no undo history: after the selection moves, ⌘Z reverts one cell again. | No undo history exists, and the Set to runs planned "one undo step per pick" without one. A history is its own project. |
| D2 | MacSetTo: "⌫ NULL … on every selected cell". | On whole rows (`Range::Rows`), ⌫ sets nothing and a toast names ⌘⌫ (change 4). | NULL across every column of whole rows is never what a row selection means, and it was ⌫'s delete until now. |
| D3 | Set to run 2 planned NULL on selections, with the status line and `:null`. | Only the key's NULL on a rectangle comes here. Set to's menu, `:null`, `:default` and ⌘' on a rectangle stay in Set to run 2. | Keeps this change to the keys. ⌘' on one cell is unchanged. |
| D4 | — | Cells left as they were (NOT NULL, locked) are not counted or said, unless no cell took a NULL and the cursor's own cell is NOT NULL. | The column's reason already shows on the cursor's cell where it matters. A count would be a new message for a rare case. |

## Runs

Two runs, a PR each. Each ships on its own:

1. **NULL and ⌘Z across a rectangle** (changes 2 and 3), on today's keys:
   ⌘⌫ sets a rectangle NULL and ⌘Z takes it back. No key moves, and no
   doc changes except the multi-cell sentence.
2. **The key move** (changes 1, 4 and 5): the keymap, the toast, every
   test that presses the keys, and the docs.

Run 1 first: shipped alone, it adds a feature. Run 2 alone would make ⌫ on
a rectangle NULL only the cursor's cell.

## Tests

Run 1:
- A rectangle over `email` (NOT NULL) and `meta` (nullable) of four rows:
  - every `meta` cell becomes a pending NULL;
  - `email` stays unchanged, with no reason said;
  - with the cursor on `email` and no `meta` cell in the rectangle, the
    reason is said.
- A rectangle whose `meta` cells loaded NULL and hold a typed value:
  Set NULL reverts each of them.
- ⌘Z on the rectangle reverts all of its cells. With no range it reverts
  only the cursor's cell, as today.
- From a row panel field, Set NULL sets that field's cell alone, even with
  a rectangle standing.
- A marked row inside the rectangle stays marked under Set NULL, and ⌘Z
  restores it.

Run 2:
- Keymap: Delete row's keys in the grid are `cmd+backspace`,
  `cmd+delete`, which the Mac writes ⌘⌫, ⌘⌦ and Windows Ctrl+Backspace,
  Ctrl+Delete. Set NULL's normal-mode keys are `backspace`, `delete`, and
  neither is read in an open editor.
- The grid, in both desktop looks:
  - ⌫ and ⌦ set the selected cell NULL;
  - ⌘⌫ and ⌘⌦ mark the row, and again restore it;
  - ⌘⌫ marks a run of rows;
  - ⌫ on whole rows marks nothing and toasts the key.
- In an open editor, ⌫ deletes text and ⌘⌫ marks no row.
- The shortcuts dialog lists "⌫, ⌦ Set NULL" on the Mac and "Backspace,
  Delete Set NULL" on Windows.
- Omarchy: `dd` and `x` unchanged. The existing tests stay as they are.

## Release note

> **Delete row moves to ⌘⌫ (Ctrl+Backspace on Windows and Linux).**
> Backspace and Delete now set the selected cells to NULL, on one cell or a
> whole rectangle, and ⌘Z takes it back. A row selection answers ⌫ with a
> reminder of the new key. Both can be rebound in Settings › Keyboard.
> The Omarchy look keeps `dd` and `x`.

## Left out

- An undo history (D1).
- Set to's menu and its other keys on selections (D3, Set to run 2).
- The website's pictures of the row panel. Their footer reads ⌫ until
  the pictures are next made (see the website screenshots recipe). They
  are not tests.
