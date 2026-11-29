# Which pane has the keyboard, on the desktop looks

Issue #378, split from #300. On the macOS and Windows looks nothing says
which pane will take a shortcut. The ring after F6 and the state after a
click look different, and the ring shows only after keyboard input. The
Omarchy look names the keys of the pane that has the keyboard on its status
line (501c4a85). The desktop looks have nothing like it.

The reporter's words: "maybe there's an area where you can place a label to
signify the current panel that is capturing keyboard shortcuts?"

## Scope

- The macOS and Windows looks' status bars:
  - the Data and Structure views' footer (`data_view::footer`),
  - the DDL view's footer (`ddl::footer`),
  - the SQL editor's footer (`sql_editor::footer`),
  - the Agents tab's status bar (`agents::status_bar`),
  - the start screen's status bar (`start::status_bar`).
- Not the Omarchy look: its status line already names the pane's keys.
- Not the History tab, which has no status bar on the desktop looks.

## The label

A pill at the left end of the status bar names the pane that has the
keyboard. What the bar says today ("Rows 1–13 of 13", "No table open",
"Ln 3, Col 9") follows it, one gap to its right.

- **macOS:** 20 high, 8 pt of padding on each side, corner radius 6, the
  accent's strong tone (`palette.accent_hover`) on its soft one
  (`palette.selection`), in the Tag role (11.5 pt, weight 500). The same in
  dark mode, from the dark palette.
- It is drawn, not announced: a screen reader already names what has the
  keyboard as it moves.
- **Windows:** the same shape with corner radius 4, as Windows draws its
  small controls, from the Windows palette.
- It looks the same whether F6, a click or a shortcut put the keyboard
  there. It does not wait for focus to be shown, as the focus ring does.
- It follows the keyboard as it moves, disappears while a dialog has the
  keyboard, and comes back as it was once the dialog closes.

## Room

Where a status bar runs short of room, the pill stays and the bar's right
end gives way:

- the table's footer: what is selected ("1 row selected", "read-only")
  first, then the query's time, counting the notes the left side draws
  (Filtered, Count, Unordered), before anything overlaps. While a count
  runs, the right end is the Cancel query button and its spinner, which
  stay, so the selection gives way against them. Where the notes that stay
  leave no room even for those, they meet, as before the pill;
- the DDL footer: what the definition leaves out ("Not included: …");
- the SQL editor's footer: its own order, with the pill counted in;
- the Agents tab's bar: "{key} shows this tab".

The start screen's bar needs nothing: "No table open" and "Start typing to
search" fit beside the pill at the narrowest window, in every language.

## Which pane it names

The pane the app's shortcuts reach, read the way `src/ui/keys.rs` routes
them. The first rule that holds wins:

1. A dialog is open (`app.dialog` is set, as `focus::dialog` was told
   before the frame was drawn): no label.
2. The keyboard is inside the start screen (its search field or one of its
   rows, by the focus region F6 counts from): **Start**. The start screen
   never takes the shortcuts from the tree (`workspace.pane` stays `Tree`),
   so this comes before the tree's rule.
3. The sidebar's filter field has focus: **Tables**.
4. A field of the row panel has focus (`row_panel::focused_field`): **Row
   panel**.
5. A SQL editor's script has focus (`sql_text::editor_id`): **SQL editor**.
6. `workspace.pane == Pane::Tree`, unless a text field in the view's own
   region has the keyboard: **Tables**. The DDL text takes the keyboard by
   F6 or a click without taking the tree's keys, so it is named by its
   region. (With no text field focused and the pane on the tree, rule 3
   has already said Tables.)
7. Otherwise the view in front:
   - a table's Data view: **Data** (a cell being edited counts as Data),
   - its Structure view: **Structure**,
   - its DDL view: **DDL**,
   - a SQL tab showing its result grid: **Results**,
   - a SQL tab without one: **SQL editor**,
   - the Agents tab: **Agents**,
   - the start screen: **Start**.

Rules 3 and 4, and 6 while no text field has the keyboard, are
`pane_hints::Held::of`, which the Omarchy status line already reads, so
both looks share one function and cannot disagree.

Showing the Agents tab gives it the shortcuts (`workspace.pane` becomes
`Grid`), as opening any tab does; the tree takes them back.

When the keyboard is on a control outside the panes (a connection chip, an
object tab, a toolbar button, the Data and Structure switch), the label
still names the pane that shortcuts reach from there.

## Words

The names are new strings for the interface: Tables, Data, Structure, DDL,
SQL editor, Results, Row panel, Agents, Start. Some already exist as
strings elsewhere; any new one goes into the Russian and pt-BR catalogues,
and the pt-BR ones join the native review still open for that run.

## Code

- One function, next to `Held` in `src/ui/pane_hints.rs`, says which pane
  has the keyboard, in the order of the rules above: a dialog (none), the
  start screen's region, `Held::of` (which keeps serving the Omarchy
  status line), the script, the tree, then the view.
- `src/ui/focus.rs` answers two questions for it: whether a dialog has the
  keyboard this frame (`dialog_open`, from what `focus::dialog` was told),
  and which region the keyboard is in (`focused_region`). The second is
  noted once a frame is drawn, as the focus ring is painted, and a change
  asks for one more frame. It finds the focused widget by the rect egui
  laid it out at, never by working out its response: a response reads the
  frame's clicks, and a click elsewhere takes a text field's focus away
  (an editor's Format link closed the editor in the first draft). F6's own
  lookup reads the rect the same way now.
- One widget draws the pill, in `src/ui/widgets.rs`, from the look and
  palette, so every status bar draws the same pill.
- Each of the five status bars draws the pill first, then lays out what it
  draws today to its right. None takes `App`, as AGENTS.md asks: the
  table's and the SQL editor's footers, which hold the workspace, ask
  `Named::of` themselves; the DDL footer and the Agents and start screen
  bars are handed an `Option<Named>` by their callers. The DDL footer's
  object and driver now come as one `(object, driver)` argument.

## Testing

Harness tests (`crate::testing::Harness`) in a new
`src/ui/keyboard_pane_tests.rs`, on `Look::macos()` and `Look::standard()` (Windows),
reading `harness.painted`:

- A click on the tree and F6 to the tree both show **Tables**.
- A click on a row and F6 to the grid both show **Data**.
- Mod+I on a row of a table puts the keyboard in the row panel: **Row
  panel**; Esc back: **Data**.
- A cell being edited: **Data**.
- The Structure and DDL views show their names.
- A SQL editor: **SQL editor** while the script has the keyboard; after
  running it and moving to the results: **Results**.
- The Agents tab and the start screen show their names; with the tree
  focused they show **Tables**.
- In a 1000 pt window the table's footer keeps the pill and the query time
  and drops "1 row selected"; at 1280 pt it keeps all three.
- With every note the table's footer has (read-only, a row selected,
  Filtered, Count, Unordered), nothing in it overlaps from 720 pt to 1400
  pt, with the row panel shut and open.
- F6 from the tree to the DDL text: **DDL**.
- The DDL, SQL editor, Agents and start screen bars, in English, Russian
  and pt-BR, from 720 pt to 1400 pt: nothing overlaps or runs past the
  window's edge.
- A dialog (Keyboard shortcuts, `?`) hides the label; closing it brings
  the label back as it was.
- With the keyboard on a control, the label names the pane the shortcuts
  reach: on the Data/Structure/DDL switch after the rows, **Data**; on the
  table's tab after the tree, **Tables**.
- The Omarchy look draws no pill.

No design-conformance or pixel tests.

## Design canvas

Drawn on the canvas before this spec: the pill in the status bars of
"macOS – Table view, editable", "macOS – Dark mode, read-only", the newer
dark board and "Windows – Draft" (each shows **Data**), and a new board,
"Desktop – Which pane has the keyboard", on the States and platforms page:
every name, the no-label state under a dialog and a narrow bar whose
selection note has given way, in macOS light, macOS dark and Windows.

## Departures from the design canvas

None: the canvas was updated first.

## Decisions

- **Marker: a name in the status bar (option A).** Picked over an accent
  edge along the pane, and over both. It names the pane, as the reporter
  asked, in one place, like the Omarchy status line.
- **Names: the on-screen ones** (Tables, Data, Structure, DDL, SQL editor,
  Results, Row panel, Agents, Start), not Settings › Keyboard's scope names
  (Sidebar, Table, Inspector…). They name what the user sees.
- **On a control: name where the shortcuts go**, not nothing, so the label
  always answers "which pane takes a shortcut".
- **History: no label.** It has no status bar and only one pane.
- **Look: an accent pill** at the bar's left end, not a keyboard glyph with
  the name in grey.
- **Design: "Yes, draw it".** Approved as presented, with the canvas drawn
  before the spec.
- **The three drafting finds: "Yes to all".** The start screen and the DDL
  text are named by the focus region the keyboard is in, and a narrow
  bar's right end gives way (see "Found while drafting"). Each keeps the
  pill answering where a shortcut goes, and nothing overlapping.

## Found while drafting

The draft found three things the design did not say. Igor said yes to all
three ("Yes to all"), and the canvas board now draws a narrow bar:

1. **The start screen by its focus region.** The start screen's search and
   rows take the keyboard without taking `workspace.pane` from the tree, so
   by the rules as first written the pill said Tables there. It says Start.
2. **What gives way.** A 1000 pt window with the row panel open had the
   pager run into "1 row selected" once the pill stood before it. The
   bars' right ends now give way, as listed under Room. One case still runs past the window's edge (clipped, nothing
   overlapping): Russian, every note shown and the row panel open, at 720
   to 740 pt. The base overlapped in more places than this.
3. **The DDL text by its region.** F6 or a click on the desktop DDL text
   gives it the keyboard but leaves `workspace.pane` on the tree, so the
   pill said Tables. It says DDL: the keyboard is in the view's region.
