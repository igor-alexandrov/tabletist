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
  accent's soft tone behind the accent's strong tone, the status bar's text
  size at weight 500. The same in dark mode, from the dark palette.
- **Windows:** the same shape with corner radius 4, as Windows draws its
  small controls, from the Windows palette.
- It looks the same whether F6, a click or a shortcut put the keyboard
  there. It does not wait for focus to be shown, as the focus ring does.
- It changes in the frame the keyboard moves, and disappears in the frame a
  dialog takes the keyboard.

## Which pane it names

The pane the app's shortcuts reach, read the way `src/ui/keys.rs` routes
them. The first rule that holds wins:

1. A dialog is open (`app.dialog` is set, or egui has a modal layer up): no
   label.
2. The sidebar's filter field has focus: **Tables**.
3. A field of the row panel has focus (`row_panel::focused_field`): **Row
   panel**.
4. A SQL editor's script has focus (`sql_text::editor_id`): **SQL editor**.
5. `workspace.pane == Pane::Tree`: **Tables**.
6. Otherwise the view in front:
   - a table's Data view: **Data** (a cell being edited counts as Data),
   - its Structure view: **Structure**,
   - its DDL view: **DDL**,
   - a SQL tab showing its result grid: **Results**,
   - a SQL tab without one: **SQL editor**,
   - the Agents tab: **Agents**,
   - the start screen: **Start**.

Rules 2 to 5 are the order `pane_hints::Held::of` already reads for the
Omarchy status line, so both looks share one function and cannot disagree.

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
  has the keyboard (`None` under a dialog). `Held::of` keeps serving the
  Omarchy status line; the new function reads it and then the view.
- One widget draws the pill, in `src/ui/widgets.rs`, from the look and
  palette, so every status bar draws the same pill.
- Each of the five status bars draws the pill first, then lays out what it
  draws today to its right. A view takes the pane's name as an argument (a
  `&str` or `Option<&str>`), not `App`, as AGENTS.md asks.

## Testing

Harness tests (`crate::testing::Harness`) in a new
`src/ui/keyboard_pane_tests.rs`, on `Look::macos()` and `Look::standard()` (Windows),
reading `harness.painted`:

- A click on the tree and F6 to the tree both show **Tables**.
- A click on a row and F6 to the grid both show **Data**.
- Enter on a row of a table puts the keyboard in the row panel: **Row
  panel**; Esc back: **Data**.
- The Structure and DDL views show their names.
- A SQL editor: **SQL editor** while the script has the keyboard; after
  running it and moving to the results: **Results**.
- The Agents tab and the start screen show their names; with the tree
  focused they show **Tables**.
- A dialog (Keyboard shortcuts, `?`) hides the label; closing it brings
  the label back as it was.
- With the keyboard on an object tab, the label names the pane shortcuts
  reach.
- The Omarchy look draws no pill.

No design-conformance or pixel tests.

## Design canvas

Drawn on the canvas before this spec: the pill in the status bars of
"macOS – Table view, editable", "macOS – Dark mode, read-only", the newer
dark board and "Windows – Draft" (each shows **Data**), and a new board,
"Desktop – Which pane has the keyboard", on the States and platforms page:
every name and the no-label state under a dialog, in macOS light, macOS
dark and Windows.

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
