# Copy one part of a JSON value, or its path, by key (#370, run 2)

Run 1 (#400) gave each line of the row panel's JSON tree a right-click menu
with Copy value and Copy path. This run gives the tree the keyboard: the
keys step into it from its field, move by line, fold, copy the line's value
or its path, and open the line's menu.

## What exists

- **The row panel's fields** each have one keyboard stop
  (`row_panel::field_stop`). On a JSON document the stop is the field's
  pencil, because the value has clicks of its own. Up and Down walk the
  fields (`MoveField`; `j`/`k` in Omarchy), Enter edits (`EditCell`; `enter`
  and `i`), and Esc gives the keys to the grid (`BackToGrid`). A focused
  field's scope is `Inspector` alone (`ui::keys`). Left and Right do nothing
  on a field, and nor do `h` and `l`.
- **The tree's lines** are selectable labels (`json_view.rs`). egui takes
  the focusable flag off a selectable label, so a line can't take the keys.
  Only the fold toggle can. The tree keeps no list of its lines: `View::node`
  walks the document each frame, keeping each node's place (`place`) and its
  name (`meta.tags[0]`). A closing `}` or `]` line belongs to its node. Fold
  state is egui temporary data under the document's id.
- **The sidebar's tree** is one keyboard stop (`("tree-keys", tab)`,
  `Sense::focusable_noninteractive`, accesskit `Role::Tree`). Its cursor is
  `workspace.tree.cursor`, drawn as a 2 px accent ring while the keys are
  on it (`sidebar.rs`). Right unfolds and then steps in, and Left folds and
  then climbs to the parent (`App::tree_key`). In Omarchy it takes `j`/`k`,
  `za`, `zM` and `zR`.
- **Copying:**
  - The window turns ⌘C and Ctrl+C into `Event::Copy`. From a focused
    field, `ui::keys` reads that as the grid's copy.
  - In Omarchy, `yy` yanks the whole row from a field (`YankRow`) and `gy`
    copies it as something else (`CopyRowAs`).
  - Nothing copies a path, and `yp` is free.
  - The terminal header of a JSON field paints `za fold · v y copy`, but
    `v y` (`CopyCells`) holds only in the grid and the results.
- **Menus:**
  - No key opens a context menu anywhere in the app.
  - egui has no key for the keyboard's menu key.
  - `menu::under_id` opens a popup by key.
  - `no_windows_key_is_f10` (`src/menu/tests.rs`) refuses F10 with any
    modifier on Windows, because there F10 opens the menu bar.
- **The keymap:** a new command needs an entry in `commands!`, an `info()`
  arm and `bind(...)` lines (`crates/tabletist-core/src/keymap.rs`), and an
  answer in `src/ui/keys.rs`. The `?` list and Settings › Keyboard list
  every command by themselves. `docs/_reference/keyboard-shortcuts.md` and
  `docs/_guide/omarchy.md` are written by hand.

## The design canvas

Drawn for this design on 2026-11-29 (version 233), on the Table and editing
page in the section "Copy part of a JSON value", to the right of run 1's
boards:

- **macOS – Copy part of a JSON value, by key (#370)** (`MacJsonKeys`)
  draws:
  - the field with the keys, then the tree with the ring on its root;
  - the moves;
  - the three toasts;
  - the ⇧F10 menu with its keys;
  - the keys by layout, for macOS and Windows;
  - a dark Windows crop.
- **Omarchy – Copy part of a JSON value, by key (#370)**
  (`OmarchyJsonKeys`) draws:
  - the field's new hint;
  - the tree with the ring, and the status line's hints;
  - the keys;
  - the three status-line messages;
  - the right-click picker with its keys.

## The design

### The tree takes the keys

- **One stop:** the tree becomes a single keyboard stop, as the sidebar's
  tree is. It takes the keys only by the key that enters it, not by Tab. The
  lines stay selectable labels, so a drag still selects text in them.
- **The cursor** is kept in egui temporary data under the document's id: a
  node's place, and whether it sits on the node's first line or its closing
  one.
- **Its line** takes the sidebar's ring, a 2 px accent stroke inside the
  line with the look's radius less 2, in every look. The tint from run 1
  stays on a line while its menu is open, so a line can show both.
- **Getting in:** Right on a JSON field (`l` in Omarchy) steps into its
  tree. The cursor lands on the line it left, while the same row's document
  shows, and otherwise on the root. A field whose value is not drawn as a
  tree does nothing on Right.
- **Handing the keys back to the field:** Esc does it from any line, and a
  second Esc gives them to the grid, as today. A step to another row, a save
  or a reload does it too.

### Moving

The cursor walks every line the eye sees, in order, closing lines included.
A folded node is one line.

| Key (Omarchy) | On | Does |
|---|---|---|
| Up, Down (`k`, `j`) | any line | the line above, below; they stop at the first and last lines |
| Home, End (`gg`, `G`) | any line | the first line, the last |
| Right (`l`) | a folded node | unfolds it |
| Right (`l`) | an open node's first line | its first child's line |
| Right (`l`) | a value, or a closing line | nothing |
| Left (`h`) | an open node, either of its lines | folds it; the cursor goes to its line |
| Left (`h`) | a value, or a folded node | its parent's first line |
| Left (`h`) | the folded root | back to the field |
| (`za`) | any line | folds or unfolds the line's node |

In Omarchy, `za` inside the tree is the line's node. On the field it still
folds the documents, as `FoldDocuments` does today.

### Copying

| | macOS | Windows | Omarchy |
|---|---|---|---|
| Copy value | ⌘C | Ctrl+C | `yy` |
| Copy path | ⌥⌘C | Ctrl+Shift+C | `yp` |

- **What it copies:** each key copies what the line's menu item copies
  (run 1), and says so with the same toast or status-line message. ⌥⌘C
  matches Finder's Copy as Pathname, and Ctrl+Shift+C matches Explorer's
  Copy as path.
- **The root:** the path key copies nothing and says "The whole document
  has no path" (a new string), because the root's path would be the column
  itself.
- **Omarchy:** inside the tree, `yy` copies the line's value and not the
  row.
- **A drag selection:** text selected by a drag in a line still copies as
  that text with the look's copy key. The keys aren't on the tree then.
  The survey couldn't confirm this works today, since `ui::keys` may hand a
  ⌘C from a focused field to the grid's copy first. A test settles it, and
  this run fixes it if it fails.

### The line's menu by key

- **Opening it:** Shift+F10 (⇧F10) on macOS and Windows opens the menu of
  the cursor's line, under that line, with its first item lit. Up and Down
  move, Enter picks, and Esc closes it and leaves the keys on the line.
- **Omarchy** has no menu key: its yanks do both.
- **Keys in the items:** the menu's items name their keys on the right,
  however the menu was opened, in every look: "Copy value ⌘C" and "Copy path
  ⌥⌘C", or `copy value yy` and `copy path yp` in Omarchy's picker. The keys
  come from the keymap in force (`keys::written_in`), so a key the person
  set in Settings › Keyboard shows there.
- **A loosened rule:** `no_windows_key_is_f10` changes to refuse F10 only
  on its own, the key that opens the menu bar. Shift+F10 is Windows' own
  key for a context menu.

### Hints

- **Omarchy's JSON field:** its header hint becomes `l tree · za fold`. It
  was `za fold · v y copy`, and `v y` does nothing in a field.
- **Omarchy, inside the tree:** the status line's hints are `j/k line · h/l
  fold · yy value · yp path · esc field` (`pane_hints`).
- **macOS and Windows:** the status bar's pane label still says "Row
  panel", and the `?` list and Settings › Keyboard show the new commands.

### Screen readers

- The tree's stop is `Role::Tree`, named by the column.
- Each line is a `Role::TreeItem` with its level and whether it is expanded.
  It is named by the node's path and value, the name run 1 gave its menu's
  toast, and a closing line adds "end".
- The cursor's line is the tree's active descendant, so a screen reader
  speaks each line as the cursor reaches it.

### The keymap

New commands, each held in the `Inspector` scope when the tree has the
keys (a new `When`):

- `MoveInJson`: the moves above.
- `EnterJson`: Right or `l` on a JSON field.
- `FoldJsonNode`: `za` in the tree.
- `CopyJsonValue`.
- `CopyJsonPath`.
- `OpenJsonMenu`: Shift+F10. Omarchy has none.

Esc in the tree goes back to the field through `BackToGrid`'s keys. Each
command gets a name in the catalogs and a row in the `?` list. The keymap's
tests that check every command (stable id, no two sharing a key where both
can be read, keys or none on purpose) cover the new ones.

## Docs and translations

- `docs/_reference/keyboard-shortcuts.md`: the tree's keys under the row
  panel.
- `docs/_guide/omarchy.md`, The row panel: `l` into the tree, `j`/`k`,
  `h`/`l`, `za`, `yy`, `yp`, `esc`.
- `docs/_guide/browsing-data.md`: the paragraph from run 1 says the keys
  too.
- The new command names and "The whole document has no path" go into the
  Russian and pt-BR catalogs.

## Tests

Headless, in every look (`Look::ALL`), on the fake SQLite connection's
`users.meta`:

- **Getting in and out:**
  - Right or `l` on the JSON field puts the cursor on the root.
  - Esc goes to the field, and a second Esc to the grid.
  - Left on the folded root goes to the field.
  - Coming back lands on the line that was left, and on the root after a
    row step.
  - A field that isn't a tree does nothing on Right.
- **Moving:**
  - Down and Up cover every line, closing lines included, and stop at the
    ends.
  - Home and End, and `gg` and `G`, go to the first and last lines.
  - Right unfolds and steps in; Left folds and climbs; `za` toggles.
- **Copying:**
  - The value and the path of a string, a number, an object from its
    first line, and the same object from its closing line, each with its
    toast.
  - The path key on the root copies nothing and says so.
  - In Omarchy, `yy` copies the value and not the row.
  - A drag selection in a line copies as text with the copy key.
- **The menu:**
  - Shift+F10 opens the cursor's line's menu with the first item lit.
    Down and Enter copy the path, and Esc leaves the keys on the line.
  - Each item names its key, in every look.
  - On Windows, F10 alone stays refused and Shift+F10 is allowed.
- **Hints:**
  - The Omarchy field's hint says `l tree · za fold`.
  - The status line's hints inside the tree.
- **Screen readers:** the cursor's line is the active descendant, named by
  its path.

## Not in this run

- A hand test, in both looks, on the Bookshop demo database.
- The keys for the sidebar's object menu (Copy name has no key). It is the
  same kind of menu, but its own issue.

## Decisions

- **Getting in on macOS and Windows:** Right on a JSON field steps into its
  tree, on its first line. Inside, Up and Down move by line and Left and
  Right fold or climb, as in the sidebar. Left on the root, or Esc, goes
  back to the field. (Igor, 2026-11-29: "Right arrow".) Reason: it is the
  sidebar's tree's way, and Left and Right are free on a field.
- **Copying on macOS and Windows:** ⌘C copies the line's value and ⌥⌘C its
  path; on Windows, Ctrl+C and Ctrl+Shift+C. (Igor, 2026-11-29.) Reason:
  they are Finder's and Explorer's keys for copying a path.
- **Omarchy:** `l` on the JSON field enters its tree, and `h` or `esc` goes
  back. `j`/`k` move, `za` folds the line's node, `yy` copies the value and
  `yp` the path. (Igor, 2026-11-29.) Reason: vim's way, and `yp` is free.
- **The menu key:** Shift+F10 opens the line's menu on macOS and Windows,
  and Up, Down and Enter pick from it. Omarchy has no menu key, since its
  yanks do both. (Igor, 2026-11-29.) Reason: egui can't see the keyboard's
  menu key, and Shift+F10 is the context-menu key Windows already uses.
- **The design as presented**, with the three points put up for a yes: the
  path key on the root says "The whole document has no path";
  `no_windows_key_is_f10` refuses only F10 on its own; and Omarchy's JSON
  field hint becomes `l tree · za fold`. Also as presented: the sidebar's
  ring on the line, closing lines in the walk, the cursor kept for the row,
  keys named in the menu's items, and the drag-selection test. (Igor,
  2026-11-29: "Looks right".)
