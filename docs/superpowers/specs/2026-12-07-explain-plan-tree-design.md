# Explain, and a plan as a tree (#341)

The issue asks for a plan shown as a tree of nodes: each node's type,
estimated and actual rows, cost and time, the slowest and most
mis-estimated nodes marked, branches that fold, a keyboard walk, and the
raw text one key away.

## What exists

- The issue says the SQL editor has Explain and Explain analyze (⌘E,
  ⌥⌘E). It does not: both are reserved commands
  (`crates/tabletist-core/src/keymap.rs`, `.reserved()`), bound but not
  built. Nothing answers them.
- A typed `EXPLAIN …` runs like any statement. It is a read without
  `ANALYZE`, and with `ANALYZE` it counts as the statement it explains
  (`tabletist_db::sql::kind`). It runs under the Read-only / Read-write
  switch. PostgreSQL's comes back as rows in one column, `QUERY PLAN`:
  one row per line of text, or one JSON cell under `FORMAT JSON`.
- Results draws the shown statement's rows in the grid
  (`src/ui/sql_results.rs`, `results`). The panes are Results and
  Messages (`ResultPane`).
- The design canvas has "macOS – Plan diagnosis" (`MacAiExplain`, page
  "agents"): an Explain tab, a View Tree | Raw switch, a summary strip, a
  "Where the time goes" bar, the tree as a table (Operation, Time (self),
  Rows, Estimate), marks ("92% of time", "152× off"), one node's details
  open under it, fast subtrees folded ("2 fast operations"), and a right
  column of Tips, an AI card and Compare with previous run.

## Design

Drawn on the canvas, page "SQL editor", group "Explain and the plan tree
(#341)" (2026-12-07; approved with the design on 2026-12-08):
`MacPlanTree` and `MacPlanRaw` (a run from the button), `MacPlanCost` (a
typed `EXPLAIN`), `MacExplainMenu`, `MacExplainWrite`, and the same five
as `Omarchy…`. What they show:

- Results bar: what ran ("Explain analyze · statement at line N · time ·
  rolled back" from the button, "Plan · statement at line N · time" when
  typed), a View Tree | Raw
  switch (⌃⌘1 / ⌃⌘2, Alt+1 / Alt+2 on Windows; Omarchy `t` / `r`), Copy
  plan (⌘C / `yy`: the whole plan as text) and Export.
- ANALYZE: Execution, Planning, Rows returned, Buffers (with BUFFERS),
  "Where the time goes" bar; columns Operation, Time (self), bar, Rows,
  Estimate. Plain EXPLAIN: Total cost, Estimated rows, "Estimates only:
  nothing ran", "Where the cost goes"; columns Operation, Cost (self),
  bar, Rows (est.), Width.
- Marks: the node with the most self time (or cost) in red with "92% of
  time"; an estimate off by 10× or more in yellow with "152× off".
- The selected node has the accent selection; Enter opens its details
  under it. Fast (cheap) branches start folded, named "1 fast operation
  inside".
- Keys: ↑↓ move, ← → fold / open (as the JSON tree), ↩ details, ⌘C copy
  plan; Omarchy j/k, h/l, za, enter, gg/G, yy, ctrl+k back to the editor.
- The Explain split button (boards `MacExplainMenu`, `MacExplainWrite`,
  `OmarchyExplainMenu`, `OmarchyExplainWrite`; the tree and raw boards show
  a run from it): its face names the mode picked last, **Explain ⌘E** or
  **Explain analyze ⌘E**, and runs it; ▾ opens a menu of the two modes.
  ⌥⌘E always runs Explain analyze. Omarchy: `ctrl+e` runs the mode picked
  last, and the menu takes j/k and enter.
- Explain wraps the statement at the caret in `EXPLAIN` and never runs
  it. Explain analyze adds `ANALYZE, BUFFERS`, and runs it in a
  transaction that is always rolled back, whatever the Read-only /
  Read-write switch says. Results' bar names the mode: "Explain analyze ·
  statement at line 1 · 1,287 ms · rolled back".
- A write is found by the server, never by the statement's name: Explain
  analyze first runs in a read-only transaction. When PostgreSQL refuses
  it as a write (SQLSTATE 25006), the app asks before running it again
  in a write transaction that is rolled back: Cancel, "Explain without
  running" (the estimates), "Run and roll back". The ask says what a
  rollback does not undo: sequences stay advanced, triggers' effects
  outside the database stay, and row locks are held while it runs.
- Where the session itself is read-only (`Access::ReadOnly`: a write run
  is `Error::ReadOnly` with nothing sent), the ask has no "Run and roll
  back": it says the connection is read-only and offers "Explain without
  running" and Cancel.
- Explain and History result tabs are not part of this work.

## Architecture

- **`tabletist_db::plan`** (new, pure): reads PostgreSQL's text or JSON
  plan into one `Plan`, a tree of nodes. A node has its operation, its
  detail ("on book_covers c"), startup and total cost, estimated rows and
  width, and, when analyzed, actual time, rows and loops; its buffers and
  other lines (Filter, Rows Removed by Filter, Sort Method…) as labelled
  properties. The plan has planning and execution time. Derived here:
  self time (a node's time × loops less its children's, with the three
  corrections of decision 8), self cost, the hottest node, how far off an estimate is (actual rows per loop against
  the estimate, either way; 10× or more is marked), and which branches
  start folded. No I/O; tested against captured plans.
- **The Explain statement:** the statement at the caret (as Run picks
  it), wrapped as `EXPLAIN (ANALYZE, BUFFERS) …` or `EXPLAIN …`. A new
  `ScriptMode` runs a read-write transaction that is always rolled back;
  only an Explain analyze uses it, and only after the ask.
- **Seeing a plan in Results:** on PostgreSQL, a statement's rows whose
  one column is `QUERY PLAN` are a plan, from the button or typed. When
  the parse fails, Results shows the grid as today.
- **`src/ui/plan_view.rs`** (new): the summary strip, the tree, Tree |
  Raw. `sql_results.rs` (4,900 lines) only hands a plan to it. Each
  result keeps its own view state: the selected node, what is folded,
  which details are open, Tree or Raw.
- **Keys:** Explain and Explain analyze are built (no longer reserved).
  The tree walk uses the JSON tree's commands (`StepInJson`,
  `FoldJsonNode`). New commands: Plan tree / Plan raw, and Open Explain
  menu (Omarchy `ctrl+shift+e`). Tree / Raw's ⌃⌘1 / ⌃⌘2 are the table
  views' chords in another scope; the keymap's conflict tests must pass
  with both.
- **Engines:** PostgreSQL only. MySQL and SQLite plans are later issues;
  on their connections the Explain button is not shown.

## Data flow

Explain analyze from the button:

1. The statement at the caret is wrapped in `EXPLAIN (ANALYZE, BUFFERS)`
   and run in a read-only transaction that is rolled back (today's
   Read-only run), whatever the tab's switch says.
2. It succeeds: the plan comes back as `QUERY PLAN` rows; Results parses
   them and shows the tree, labelled "Explain analyze · statement at
   line N · time · rolled back".
3. PostgreSQL refuses it with SQLSTATE 25006 (it writes): the app asks.
   "Run and roll back" runs it again in the rolled-back write mode;
   "Explain without running" runs plain `EXPLAIN`; Cancel runs nothing.

Explain (plain) never runs the statement, so it is a read and is never
asked about. A typed `EXPLAIN …` runs as any statement, under the tab's
switch; Results sees its rows as a plan in the same way.

## Errors

- **A plan that does not parse** (an odd format, a new version's change):
  Results shows the grid as today; nothing is lost.
- **A typed plan longer than the row limit:** its text is cut, so Results
  shows the grid with a line saying the plan was cut at the limit
  ("plan cut at 1,000 lines"). The button's runs take no row limit.
- **Timeout or cancel:** no plan; Messages says so as for any run.
  Explain analyze keeps the tab's timeout.
- **The statement at the caret is already an `EXPLAIN`:** the button says
  "This statement is already an EXPLAIN: run it with Run" and sends
  nothing. A courtesy check on the first word, never a protection; the
  server still decides what writes.
- **Any other server error** (a syntax error): Messages, with its line,
  as for any run.
- **A session that is read-only:** the ask offers only "Explain without
  running" and Cancel.

## Testing

- **`plan` unit tests** on captured text and JSON plans from PostgreSQL
  13 to 17, with Bookshop names: plain, ANALYZE, BUFFERS, loops above 1,
  InitPlan and SubPlan, CTEs, parallel workers, triggers. Self time, how
  far off an estimate is, the hottest node and the folding rule each
  checked against known numbers.
- **PostgreSQL server tests** in `tests/postgres.rs` (CI already lists
  it): Explain analyze of an `UPDATE` in a read-only transaction gets
  25006; in the rolled-back write mode it returns a plan and the table is
  unchanged after; the `QUERY PLAN` rows parse.
- **Headless UI tests:** a plan result draws the tree; ↑↓ / `j/k` move,
  ←→ / `h/l` fold and open, ↩ opens details, Tree | Raw switches; ⌘C /
  `yy` copies the plan's text; each of the ask's three answers does what
  it says; the button's face follows the menu's pick.
- No design or pixel checks.

## Runs

1. The plan model and parser, and the tree for a typed `EXPLAIN` in
   Results (Tree | Raw, marks, folds, keys, copy). Ships alone.
2. The Explain button and menu, ⌘E / ⌥⌘E / `ctrl+e` / `ctrl+shift+e`,
   the rolled-back write mode, and the ask before a write.

## Notes

1. **Omarchy keys.** `ctrl+shift+e` opens the Explain menu (free in the
   keymap); Explain analyze keeps no Omarchy key of its own.
2. **The canvas footer's "Compare ⌥⌘E"** on older boards clashes with
   ⌥⌘E = Explain analyze (settings-keyboard open question 1). The keymap
   wins; those boards are left as they are.

## Decisions

1. **An Explain command with a split button, and the tree for its plans
   and a typed EXPLAIN's.** ⌘E runs the mode picked last in the Explain ▾
   menu (keyboard decision 17); ⌥⌘E runs Explain analyze. Rationale:
   Igor's pick ("Add the button to this work and redraw the boards"),
   after he asked whether a button runs it. It replaces the first pick, a
   tree for typed EXPLAIN only.
2. **Tips, the AI card and Compare with previous run are left out.** The
   tree takes the full width. Rationale: Igor's pick; each gets its own
   issue.
3. **Explain analyze from the button always rolls back and asks first
   for a write; a typed `EXPLAIN ANALYZE` keeps the mode switch's rule**
   (rolled back in Read-only, committed in Read-write). Rationale: Igor's
   picks, "Roll back, ask for writes" for the command and "Keep the
   switch" for what is typed: the app runs what was typed. The write is
   found by the server's refusal in a read-only transaction, never by the
   statement's name (Igor, 2026-11-11: "We will not rely on statement
   names. Never.").
4. **PostgreSQL's text and JSON plans both get the tree in the first
   run.** Rationale: Igor's pick; plain `EXPLAIN ANALYZE …` is what most
   people type.
5. **The tree shows in Results, with a View Tree | Raw switch at the
   bar's right.** When the shown result is a plan, Results draws the tree
   in place of the grid; Raw shows the plan's text to read and copy.
   Rationale: Igor's pick; no new pane.
6. **The ask offers "Run and roll back" in both modes**, Read-only and
   Read-write alike. Rationale: Igor's pick ("Offer it in both"): the ask
   names what a rollback does not undo, and the answer is per statement.
7. **The button asks PostgreSQL for the text plan** (`EXPLAIN (ANALYZE,
   BUFFERS)` or `EXPLAIN`). One pure parser reads text and JSON into one
   plan model; Raw always shows PostgreSQL's own words. Rationale: Igor's
   pick ("Text"): Raw matches the boards, and the copied plan pastes into
   the tools people use for plans.
8. **Self time and cost follow how PostgreSQL counts, not the plain
   subtraction.** Under a Gather or Gather Merge, a node's time × loops is
   divided by Workers Launched + 1, so a parallel scan weighs its wall time
   and not every worker's CPU time. An InitPlan's or CTE's time is not
   taken from its parent, because the node that reads it already holds
   it; its cost still is. A Nested Loop's inner side is taken away once
   per outer row (its cost × the outer side's estimated rows). Rationale:
   the code review of run 1 found each case marking the wrong node as
   slowest; Igor took all three (2026-12-08). An InitPlan
   attached at the top of a query level is run by whichever node first
   reads its parameter (`$0`, or `(InitPlan 1).col1` from PostgreSQL 17),
   so its time comes off the nodes whose lines name a parameter of its,
   shared out first come first as a CTE's is; a reader under a Gather is
   the Gather, and with no reader shown (a target list without VERBOSE)
   it comes off the node it hangs under. An InitPlan under a Gather is
   exact: the Gather runs it.
