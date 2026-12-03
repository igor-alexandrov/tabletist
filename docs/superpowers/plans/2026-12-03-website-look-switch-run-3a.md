# The website's look switch, run 3a: implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use rubypowers:subagent-driven-development (recommended) or rubypowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Mark the Use pages (Browsing data, Editing data, SQL editor, Agents), so each look reads its own keys and sentences there, and the reading with every look written out stays today's text but for where a key is written.

**Architecture:** Run 1's and run 2's markers (`:key`, `:look`, rows made of passages) do all of it: no code changes. A key table for the classic looks alone is written twice, as today for the reading with every look written out and with Mod for macOS and Windows.

**Tech Stack:** Astro 7.3.6, Starlight 0.43.2, `node --test`.

**Spec:** `docs/superpowers/specs/2026-12-02-website-look-switch-design.md` (How it ships, and Decisions "While building run 3a"). Run 2's plan: `docs/superpowers/plans/2026-12-03-website-look-switch-run-2.md`.

This is run 3a of 4. It builds on run 2 (#426); run 3b marks Connections and the other pages, run 4 the Looks group.

## Files

- Modify `docs/src/content/docs/browsing-data.md`, `editing-data.md`, `sql-editor.md`, `agents.md`, and the spec.
- `editing-files.md` stays as it is: it speaks of Windows the system alone.

Run `npm`, `node` and `npx` from `docs/` and `git` from the repository root. Every commit builds.

## The rules, in the order they come up

- A key in a sentence is `:key`, with the Omarchy look's key where the label has Mod: `:key[Mod+R]{omarchy="`R`"}`. Where that look's key is Windows', it is written once (`:key[Mod+F]{omarchy="Ctrl+F"}` reads "Cmd/Ctrl+F").
- "X does it. In the Omarchy look the key is Y." becomes `:key[X]{omarchy="Y"} does it.`: the reading with every look written out says "X (Y in the Omarchy look) does it".
- A parenthesis with keys for several looks is a version per look beside the `{all}` one, its space inside: `**Copy**:look[ (Cmd/Ctrl+Shift+C)]{all}:look[ (:key[Mod+Shift+C])]{mac win}:look[ (`y`)]{omarchy}`. A value of several backticked letters (`` `r`, `s` and `S` ``) is one look's words, not a `:key` value.
- A sentence for one look keeps its words: `:look[In the Omarchy look ...]{omarchy all}`; a paragraph or a list is a `:::look` block.
- Text that mixes looks gets a version per look beside the `{all}` one. A version keeps the facts the page gave for every look and drops only the other looks'.
- A key table for the classic looks alone is in `:::look{all}` as today and again in `:::look{mac win}` with Mod. A key table every look sees stays as written; a row for some looks is a row made of passages.

---

### Task 1: Browsing data

**Files:**
- Modify: `docs/src/content/docs/browsing-data.md`

- [ ] **Step 1: Mark the page**

````diff
diff --git a/docs/src/content/docs/browsing-data.md b/docs/src/content/docs/browsing-data.md
index e7a06aa6..807dbe3c 100644
--- a/docs/src/content/docs/browsing-data.md
+++ b/docs/src/content/docs/browsing-data.md
@@ -16,15 +16,11 @@ group the prefix is dropped (`book_covers` shows as `covers`), the group's
 tables stand in from its name, and a line runs along them; the pointer
 over one shows its full name. Groups have
 one level: `book_cover_sizes` sits under `book_` as `cover_sizes`. You can
-also list them flat, with full names. On macOS and Windows, the objects you opened recently
-are listed above them.
+also list them flat, with full names. :look[On macOS and Windows, the objects you opened recently are listed above them.]{all}:look[The objects you opened recently are listed above them.]{mac win}
 
-Quick open (Cmd+P on macOS, Ctrl+P on Windows and Omarchy) finds any
+Quick open (:key[Mod+P]{omarchy="Ctrl+P"}) finds any
 table or view by name without the sidebar, in this connection or in every
-open one. On macOS and Windows the sidebar's "Find any object…" field
-opens it, and `>` typed first lists the commands instead (and, with a
-word after it, the settings); in the Omarchy look `/` in the sidebar
-filters its list.
+open one. :look[On macOS and Windows the sidebar's "Find any object…" field opens it, and `>` typed first lists the commands instead (and, with a word after it, the settings); in the Omarchy look `/` in the sidebar filters its list.]{all}:look[The sidebar's "Find any object…" field opens it, and `>` typed first lists the commands instead (and, with a word after it, the settings).]{mac win}:look[In the sidebar, `/` filters its list.]{omarchy}
 
 System schemas such as `pg_catalog` and `information_schema` are hidden.
 [A setting](/tabletist/settings-file/)
@@ -40,26 +36,22 @@ tags.
 
 - **Pages.** The grid loads 1,000 rows at a time unless you change
   [Rows per page](/tabletist/settings-window/#rows-per-page)
-  in Settings. Cmd/Ctrl+Alt+Left and Right move between pages.
-- **Moving.** The arrows move a cell at a time. Cmd/Ctrl with an arrow
-  goes to the first or last row, or the first or last column, in the
-  macOS and Windows looks.
+  in Settings. :key[Mod+Alt+Left and Right]{omarchy="Ctrl+Alt+Left and Right"} move between pages.
+- **Moving.** The arrows move a cell at a time. :look[Cmd/Ctrl with an arrow goes to the first or last row, or the first or last column, in the macOS and Windows looks.]{all}:look[:key[Mod] with an arrow goes to the first or last row, or the first or last column.]{mac win}
 - **Sorting.** Click a column's header to sort by it: ascending, then
   descending, then not at all. The server does the sorting.
 - **Counts.** The footer shows the range you are looking at and the
   table's size. For a large table the size is the database's estimate, such
   as `~1.2M`. Click **Count** for the exact number.
-- **Cancel.** Cmd/Ctrl+. cancels a running query. In the Omarchy look
-  the key is Ctrl+C.
-- **Reload.** Cmd/Ctrl+R loads the page again. In the Omarchy look the
-  key is `R`.
+- **Cancel.** :key[Mod+.]{omarchy="Ctrl+C"} cancels a running query.
+- **Reload.** :key[Mod+R]{omarchy="`R`"} loads the page again.
 
 A table without a primary key is marked **Unordered**: its rows may move
 between pages.
 
 ## Filters
 
-Press Cmd/Ctrl+F, or click **Add filter**. A filter is a list of
+Press :key[Mod+F]{omarchy="Ctrl+F"}, or click **Add filter**. A filter is a list of
 conditions, and a row must match all of them. Each condition is a column,
 an operator and a value:
 
@@ -84,7 +76,7 @@ On MySQL, a raw WHERE reads `"..."` as a string, and names take backticks.
 ## The row panel
 
 Select a row and the panel on the right shows every one of its fields,
-with long text and JSON documents laid out to read. Cmd/Ctrl+Shift+R
+with long text and JSON documents laid out to read. :key[Mod+Shift+R]{omarchy="Ctrl+Shift+R"}
 shows or hides it, and a connection opens with it as its window last
 left it.
 
@@ -108,10 +100,8 @@ text; on SQLite a number reads as a number, `true` and `false` as 1 and
 0, and `null` as NULL. On PostgreSQL a text column that holds JSON is cast
 to `jsonb` first.
 The whole document's first and last lines offer only **Copy value**.
-From the keyboard, press Right on a JSON field to go into its tree (`l`
-in the Omarchy look), move to a line, and copy its value with Mod+C or its
-path with Cmd+Alt+C on macOS and Ctrl+Shift+C on Windows (`yy` and `yp`).
-In the macOS and Windows looks, Shift+F10 opens its menu.
+From the keyboard, press :key[Right]{omarchy="`l`"} on a JSON field to go into its tree, move to a line, and copy its value with :key[Mod+C]{omarchy="`yy`"} or its path with :key[Cmd+Alt+C]{win="Ctrl+Shift+C" omarchy="`yp`"}.
+:look[In the macOS and Windows looks, Shift+F10 opens its menu.]{all}:look[:key[Shift+F10] opens its menu.]{mac win}
 
 A foreign key has a link next to it that opens the row it points to.
 
@@ -136,20 +126,20 @@ you**). The column itself is tagged **label**.
 [Editing data](/tabletist/editing-data/#the-label-column) says
 what the label does.
 
-- **Change…** (Cmd/Ctrl+L) opens the chooser of columns.
-- Click a column's line and press Cmd/Ctrl+Alt+L to use that column, or
-  right-click the line for **Use as label**. With the keyboard, Tab or F6
-  comes to the columns, and Up and Down move between them.
+:::look{mac win all}
+- **Change…** (:key[Mod+L]) opens the chooser of columns.
+- Click a column's line and press :key[Mod+Alt+L] to use that column, or
+  right-click the line for **Use as label**. With the keyboard, :key[Tab] or :key[F6]
+  comes to the columns, and :key[Up] and :key[Down] move between them.
 - **Use Automatic** hands the pick back to the app.
+:::
 
 No cell is edited and nothing is written to the database, so this works on
-a read-only connection. The Omarchy look does the same with `gl` and the
-`:label` lines of [its Structure view](/tabletist/omarchy-keys/#the-structure-view).
+a read-only connection. :look[The Omarchy look does the same with `gl` and the `:label` lines of [its Structure view](/tabletist/omarchy-keys/#the-structure-view).]{omarchy all}
 
 ## DDL
 
-Ctrl+Cmd+1, 2 and 3 show a table's rows, its structure and its DDL on
-macOS, and Alt+1, 2 and 3 on Windows.
+:look[Ctrl+Cmd+1, 2 and 3 show a table's rows, its structure and its DDL on macOS, and Alt+1, 2 and 3 on Windows.]{all}:look[:key[Ctrl+Cmd+1], :key[2] and :key[3] show a table's rows, its structure and its DDL.]{mac}:look[:key[Alt+1], :key[2] and :key[3] show a table's rows, its structure and its DDL.]{win}:look[`r`, `s` and `S` show a table's rows, its structure and its DDL, from any of them.]{omarchy}
 
 **DDL**, the third view of a table, a view or a materialized view, shows
 its definition as text you can select and copy but not change, in the SQL
@@ -180,7 +170,7 @@ view only ends one with `;` where it has none, and sets the statements
 apart.
 
 The definition is read once, the first time the view shows, and kept with
-the tab: Reload (Cmd/Ctrl+R, or **Reload** over the text) reads it again,
+the tab: Reload:look[ (Cmd/Ctrl+R, or **Reload** over the text)]{all}:look[ (:key[Mod+R], or **Reload** over the text)]{mac win}:look[ (`R`)]{omarchy} reads it again,
 with the rows and the structure, as Reload does in the other views.
 Reading it only reads the catalog, and adds nothing to History. Where the
 connection's user may not read it, the view shows the database's error
@@ -189,8 +179,8 @@ and **Try again**, never part of a text; Rows and Structure still work.
 Over the text, **Table**, **Indexes**, **Triggers** and **Comments** go to
 that part, with how many statements each holds; a part with nothing is not
 listed, and the one at the top of the text is marked. A part near the end
-cannot come to the top: its link stays marked until you scroll. **Copy** (Cmd/Ctrl+Shift+C) copies the selected text, or all of it
-with nothing selected. **Open in SQL editor** (Alt+Enter, Option+Return on macOS) puts
+cannot come to the top: its link stays marked until you scroll. **Copy**:look[ (Cmd/Ctrl+Shift+C)]{all}:look[ (:key[Mod+Shift+C])]{mac win}:look[ (`y`)]{omarchy} copies the selected text, or all of it
+with nothing selected. **Open in SQL editor**:look[ (Alt+Enter, Option+Return on macOS)]{all}:look[ (:key[Option+Return])]{mac}:look[ (:key[Alt+Enter])]{win}:look[ (`e`)]{omarchy} puts
 the text in a new SQL editor that runs nothing until you run it. It opens
 read-only or not as Settings › Editor says for a new tab, and always
 read-only on production or on a connection that cannot write. On
@@ -198,20 +188,24 @@ production, the table's name has the production badge beside it.
 
 ## Selecting
 
-Each row has its number at the left of the grid. On macOS and Windows:
+Each row has its number at the left of the grid.:look[ On macOS and Windows:]{all}
 
+:::look{mac win all}
 - Click a cell to select it. Drag over cells, Shift-click another cell,
-  or hold Shift and press the arrows to select the cells between them.
+  or hold :key[Shift] and press the arrows to select the cells between them.
   The footer says how many rows and columns they are.
 - Click a row's number to select the row. Shift-click another number to
-  select the rows between them, and Cmd/Ctrl-click one to add it or take
-  it out. Shift+Space selects the rows of the selected cells, and
-  Cmd/Ctrl+A every row loaded.
+  select the rows between them, and :look[Cmd/Ctrl-click]{all}:look[Cmd-click]{mac}:look[Ctrl-click]{win} one to add it or take
+  it out. :key[Shift+Space] selects the rows of the selected cells, and
+  :key[Mod+A] every row loaded.
+:::
 
+:::look{omarchy all}
 In the Omarchy look, `v` starts a selection of cells on the cursor's
 cell, `Ctrl+V` a block, and `V` whole rows. The moves stretch it, the
 status line says its mode (`-- VISUAL --`, `-- VISUAL BLOCK --`,
-`-- VISUAL LINE --`) and its size, and Esc leaves it.
+`-- VISUAL LINE --`) and its size, and :key[Esc] leaves it.
+:::
 
 A selection holds the rows loaded on the page. Filtering, sorting,
 reloading and going to another page end it. A SQL result's rows are
@@ -219,11 +213,9 @@ selected the same way.
 
 ## Copying
 
-On macOS and Windows, Cmd/Ctrl+C copies the selection with tabs between
-the values and a line for each row (the selected cell alone, without a
-selection), and Cmd/Ctrl+Shift+C its rows whole. In the Omarchy look `y`
-copies the selection, so `v` then `y` copies the cell, and `yy` copies the
-cursor's row. One cell alone is copied as it is: its tabs and line breaks
+:look[On macOS and Windows, Cmd/Ctrl+C copies the selection with tabs between the values and a line for each row (the selected cell alone, without a selection), and Cmd/Ctrl+Shift+C its rows whole.]{all}:look[:key[Mod+C] copies the selection with tabs between the values and a line for each row (the selected cell alone, without a selection), and :key[Mod+Shift+C] its rows whole.]{mac win}
+:look[In the Omarchy look `y` copies the selection, so `v` then `y` copies the cell, and `yy` copies the cursor's row.]{all}:look[`y` copies the selection, with tabs between the values and a line for each row, so `v` then `y` copies the cell, and `yy` copies the cursor's row.]{omarchy}
+One cell alone is copied as it is: its tabs and line breaks
 kept, a NULL as `NULL`, and a 16-byte value as the UUID the grid shows.
 Anything more, rows or a range, is written with a tab, a line break, a
 carriage return or a backslash inside a value as `\t`, `\n`, `\r` or
@@ -231,7 +223,7 @@ carriage return or a backslash inside a value as `\t`, `\n`, `\r` or
 
 **Copy as** copies the selection in another format: CSV, TSV, JSON,
 Markdown or SQL INSERT, or only the names of its columns, ready for a
-`SELECT` list. Open it with Cmd/Ctrl+Alt+C (`gy` in the Omarchy look) and
+`SELECT` list. Open it with :key[Mod+Alt+C]{omarchy="`gy`"} and
 pick with one letter: `C`, `T`, `J`, `M`, `S` or `N`. A right-click on a
 cell offers it too, as does **Copy row ▾** at the top of the row panel for
 its row. With no range selected it copies the cursor's row. Values are
@@ -247,36 +239,28 @@ copied, and the toast says so. Copying records nothing in the history.
 ## Exporting
 
 **Export…** writes a table, or a SQL editor's result, to a file or to
-the clipboard: in the table's header, in **File › Export…**, or with
-Cmd/Ctrl+Shift+E on the table in front or the one selected in the
-sidebar. In the Omarchy look press `E` on the rows or on a table in the
-sidebar, or type `:export`, or `:export json` to start in that format.
+the clipboard: in the table's header:look[, in **File › Export…**,]{mac win all} or with :look[Cmd/Ctrl+Shift+E]{all}:look[:key[Mod+Shift+E]]{mac win}:look[`E`]{omarchy} on the table in front or the one selected in the
+sidebar.:look[ In the Omarchy look press `E` on the rows or on a table in the sidebar, or type `:export`, or `:export json` to start in that format.]{all}:look[ Type `:export`, or `:export json` to start in that format.]{omarchy}
 
 There are other ways in:
 
 - **The sidebar:** right-click a table or view for **Open**,
   **Structure**, **DDL**, **Copy name** and **Export…**. **Import…** is
   there for later.
-- **Quick open:** `> Export reviews…` exports the table in front, and
-  `> Export a table…` lists the connection's tables and views for you to
-  pick one, which opens with the export over it. With a table or view
-  picked in quick open, Cmd/Ctrl+Shift+E (`Ctrl+E` in the Omarchy look)
-  opens it with the export over it. **File › Export a Table…** is the
-  same as the second row. It has no key of its own: give it one in
-  **Settings › Keyboard**.
+- **Quick open:** :look[`> Export reviews…` exports the table in front, and `> Export a table…` lists the connection's tables and views for you to pick one, which opens with the export over it.]{mac win all}
+  :look[With]{mac win all}:look[with]{omarchy} a table or view picked in quick open, :key[Mod+Shift+E]{omarchy="Ctrl+E"}
+  opens it with the export over it.:look[ **File › Export a Table…** is the same as the second row. It has no key of its own: give it one in **Settings › Keyboard**.]{mac win all}
 - **The grid:** right-click a table's or a result's rows for **Export selection…**. It
   starts on the selected rows (on a single cell, its row). A block of
   cells starts on its own columns too, ticked under **Choose**, so the
   export holds just what you selected. With a range selected,
-  Cmd/Ctrl+Shift+E, `E` and the header's **Export…** start the same way;
+  :look[Cmd/Ctrl+Shift+E, `E`]{all}:look[:key[Mod+Shift+E]]{mac win}:look[`E`]{omarchy} and the header's **Export…** start the same way;
   with none they start on all the rows matching the filter.
 - **Copy as:** when a table's selection is more than the clipboard takes,
   the toast offers **Export…**, which opens the export of that selection
   in the same format, to a file (Copy rows as TSV's, with every column).
-  In the Omarchy look the status line says `E export`, and the selection
-  stays for `E`. A SQL result's copy offers the same.
-- **The row panel:** **Copy row ▾** ends with **Export row…**
-  (Cmd/Ctrl+Shift+E on the panel, `E` in the Omarchy look), which exports
+  :look[In the Omarchy look the status line says `E export`, and the selection stays for `E`.]{omarchy all} A SQL result's copy offers the same.
+- **The row panel:** **Copy row ▾** ends with **Export row…**:look[ (Cmd/Ctrl+Shift+E on the panel, `E` in the Omarchy look)]{all}:look[ (:key[Mod+Shift+E] on the panel)]{mac win}:look[ (`E`)]{omarchy}, which exports
   the panel's row alone, whatever else is selected.
 
 The sheet asks for:
@@ -289,9 +273,7 @@ The sheet asks for:
   others are read again from the database. **Count exactly** counts the
   rows matching a filter, which have no estimate.
 - **Columns:** all of them, or **Choose** to leave some out and reorder
-  them. Space includes or leaves out a column, Alt+Up and Alt+Down move it
-  (`K` and `J` in the Omarchy look), and in the macOS look a drag on its
-  handle moves it too.
+  them. :key[Space] includes or leaves out a column, :look[Alt+Up and Alt+Down move it (`K` and `J` in the Omarchy look), and in the macOS look a drag on its handle moves it too.]{all}:look[:key[Alt+Up] and :key[Alt+Down] move it, and a drag on its handle moves it too.]{mac win}:look[`K` and `J` move it.]{omarchy}
 - **Destination:** a file, or the clipboard (up to 10,000 rows and 20 MB).
 
 **Review SQL** shows the `SELECT` the export will run, before anything
@@ -301,32 +283,16 @@ read-only connections can export too. A change not yet saved is not
 exported, and the sheet says so. Values are written as the database
 holds them, and a value the grid cuts off at 256 KiB is written whole.
 
-In the macOS look the system's save panel names the file (on Linux, the
-desktop's). In the Omarchy look the sheet's **save to** line does: your downloads folder
-first, and a name you type without a folder goes there too. As you type,
-the line lists up to eight names of its folder that start with what you
-typed, folders first: Ctrl+N and Ctrl+P (or Down and Up) move in the
-list, Enter takes a name (a folder then lists its own), and Esc closes
-the list. Names starting with a dot are listed once you type the dot.
-Ctrl+O opens the desktop's save dialog instead; the name you choose there
-fills the line, and nothing is written until you press Enter. Changing the
-format changes the name's ending, and typing a known ending changes the
-format. `:w ~/Downloads/reviews.csv` writes the table straight away, in
-the format of its ending, with the filter and the sort, and `:w!` replaces
-a file of that name. `:w` alone still saves your changes to the database.
+:look[In the macOS look the system's save panel names the file (on Linux, the desktop's).]{all}:look[The system's save panel names the file (on Linux, the desktop's).]{mac win}
+:look[In the Omarchy look the sheet's **save to** line does: your downloads folder first, and a name you type without a folder goes there too. As you type, the line lists up to eight names of its folder that start with what you typed, folders first: :key[Ctrl+N] and :key[Ctrl+P] (or :key[Down] and :key[Up]) move in the list, :key[Enter] takes a name (a folder then lists its own), and :key[Esc] closes the list. Names starting with a dot are listed once you type the dot. :key[Ctrl+O] opens the desktop's save dialog instead; the name you choose there fills the line, and nothing is written until you press :key[Enter]. Changing the format changes the name's ending, and typing a known ending changes the format. `:w ~/Downloads/reviews.csv` writes the table straight away, in the format of its ending, with the filter and the sort, and `:w!` replaces a file of that name. `:w` alone still saves your changes to the database.]{omarchy all}
 
 The file is written to a hidden temporary file beside it, then renamed
 into place, so a cancel or a failure never leaves half a file under its
 name. It is readable by your account only. While it runs the toast shows
 how far it is (hide it with ×; the pill at the bottom right brings it
-back), with **Cancel**; the Omarchy status line shows it too, and
-`:export cancel` stops it. When it is done the toast offers **Show in
-Finder** (**Show in folder** on Windows and Linux, `go` in the Omarchy
-look). A failure stays until you dismiss it,
+back), with **Cancel**:look[; the Omarchy status line shows it too, and `:export cancel` stops it]{omarchy all}. When it is done the toast offers :look[**Show in Finder** (**Show in folder** on Windows and Linux, `go` in the Omarchy look)]{all}:look[**Show in Finder**]{mac}:look[**Show in folder**]{win}:look[**Show in folder** (`go`)]{omarchy}. A failure stays until you dismiss it,
 with what to do next: **Try again**, **Choose folder…** or **Review SQL**.
-In the Omarchy look `:export` does what the line offers: it tries again,
-shows the SQL after a timeout, or opens the float for another name, and
-Esc puts the line away.
+:look[In the Omarchy look `:export` does what the line offers: it tries again, shows the SQL after a timeout, or opens the float for another name, and :key[Esc] puts the line away.]{omarchy all}
 
 Tabletist sets no time limit on an export, but the server's own still
 applies: on PostgreSQL an export is one statement, so a
@@ -336,27 +302,14 @@ written, so slow writing counts too, up to the last rows; writing them
 out after that does not. An export it ends fails with **Review SQL**;
 ask for a longer limit, or export fewer rows at a time.
 
-Several exports can run at once, each on its own connection. In the
-macOS and Windows looks their toasts stack at the bottom, the newest
-last, each with its own **Cancel** and ×, and each hidden one is a pill
-of its own at the bottom right. Cmd/Ctrl+Shift+E and **File › Export…**
-always open the sheet for one more, and quick open finds **Cancel
-exporting reviews.csv** (**Cancel copying** for the clipboard) for each
-one running, once you type a word or `>`. The Omarchy status line
-names them all while two or more run (`2 exports · reviews.csv 58% ·
-events.jsonl 4,000 rows · :export cancel`), and `:export cancel` then asks
-which: a digit, or Ctrl+N and Ctrl+P then Enter, cancels the one picked,
-and Esc closes it. An end takes the line while it shows, the last to end
-first, and `go`, Esc and `:export` act on that one.
+Several exports can run at once, each on its own connection.
+:look[In the macOS and Windows looks their toasts stack at the bottom, the newest last, each with its own **Cancel** and ×, and each hidden one is a pill of its own at the bottom right. Cmd/Ctrl+Shift+E and **File › Export…** always open the sheet for one more, and quick open finds **Cancel exporting reviews.csv** (**Cancel copying** for the clipboard) for each one running, once you type a word or `>`.]{all}:look[Their toasts stack at the bottom, the newest last, each with its own **Cancel** and ×, and each hidden one is a pill of its own at the bottom right. :key[Mod+Shift+E] and **File › Export…** always open the sheet for one more, and quick open finds **Cancel exporting reviews.csv** (**Cancel copying** for the clipboard) for each one running, once you type a word or `>`.]{mac win}
+:look[The Omarchy status line names them all while two or more run (`2 exports · reviews.csv 58% · events.jsonl 4,000 rows · :export cancel`), and `:export cancel` then asks which: a digit, or :key[Ctrl+N] and :key[Ctrl+P] then :key[Enter], cancels the one picked, and :key[Esc] closes it. An end takes the line while it shows, the last to end first, and `go`, :key[Esc] and `:export` act on that one.]{omarchy all}
 
 An export to the clipboard that turns out larger than the clipboard
-takes offers **Export…** to a file instead (`:export` in the Omarchy
-look).
+takes offers **Export…** to a file instead:look[ (`:export` in the Omarchy look)]{all}:look[ (`:export`)]{omarchy}.
 
-In the macOS and Windows looks Cmd/Ctrl+Shift+' moves the keyboard to
-the newest export's toast (or to Copy as's offer): Tab and Shift+Tab go
-round every toast's buttons, top to bottom, Return or Space presses one,
-and Esc gives the keyboard back to where it was.
+:look[In the macOS and Windows looks Cmd/Ctrl+Shift+' moves the keyboard to the newest export's toast (or to Copy as's offer): Tab and Shift+Tab go round every toast's buttons, top to bottom, Return or Space presses one, and Esc gives the keyboard back to where it was.]{all}:look[:key[Mod+Shift+'] moves the keyboard to the newest export's toast (or to Copy as's offer): :key[Tab] and :key[Shift+Tab] go round every toast's buttons, top to bottom, :key[Enter] or :key[Space] presses one, and :key[Esc] gives the keyboard back to where it was.]{mac win}
 
 When an export to a file finishes while Tabletist is not the window in
 front, it tells you: a desktop notification on Linux ("Exported 31,400
@@ -371,10 +324,7 @@ nothing. **File › Import…** is there for later and does nothing yet.
 
 A [SQL editor's](/tabletist/sql-editor/) result exports as a table
 does: **Export…** at the right of the results bar (on Results and on
-Messages), Cmd/Ctrl+Shift+E, `E` on the result's rows or `:export` in the
-Omarchy look, **Export selection…** on the rows' right-click menu, and
-`> Export result of Query 1…` in quick open, and **File › Export…** with
-the editor in front. **Copy as** beside it opens
+Messages), :look[Cmd/Ctrl+Shift+E, `E` on the result's rows or `:export` in the Omarchy look]{all}:look[:key[Mod+Shift+E]]{mac win}:look[`E` on the result's rows or `:export`]{omarchy}, **Export selection…** on the rows' right-click menu:look[, and `> Export result of Query 1…` in quick open, and **File › Export…** with the editor in front]{mac win all}. **Copy as** beside it opens
 the [Copy as](#copying) menu on the cells you picked. The sheet is
 **Export result**, and its file is named `query-1.csv` (for Query 1).
 
@@ -396,8 +346,7 @@ Its rows are:
 
 SQL INSERT writes into a table named `result`, with no `CREATE TABLE`
 (there is no table to read one from). Nothing exports while the editor
-runs, nor a result with no rows. `:w ~/Downloads/query-1.csv`
-writes the rows already loaded, at once. Running it again is recorded in
+runs, nor a result with no rows. :look[`:w ~/Downloads/query-1.csv` writes the rows already loaded, at once.]{omarchy all} Running it again is recorded in
 the history as an **Export** of the editor ("Query 1"); exporting the
 loaded or selected rows records nothing.
 
````

- [ ] **Step 2: Check**

Run: `npm run check`
Expected: PASS, `check: 24 pages`.

Compare `dist/browsing-data.md` with the page before this task, spaces collapsed and the title line dropped. Expected: quick open's key reads `(Cmd/Ctrl+P)`; Cancel, Reload and Right give the Omarchy look's key in a parenthesis where a sentence said it; the JSON path's keys are each look's (`Cmd/Ctrl+C (`yy` in the Omarchy look)`, not `Mod+C`); quick open's export key is `Ctrl+E` without backticks.

- [ ] **Step 3: Commit**

```bash
git add docs/src/content/docs/browsing-data.md
git commit -m "Mark the Browsing data page for each look"
```

### Task 2: Editing data

**Files:**
- Modify: `docs/src/content/docs/editing-data.md`

- [ ] **Step 1: Mark the page**

````diff
diff --git a/docs/src/content/docs/editing-data.md b/docs/src/content/docs/editing-data.md
index 7629e510..ec3dc98a 100644
--- a/docs/src/content/docs/editing-data.md
+++ b/docs/src/content/docs/editing-data.md
@@ -16,17 +16,15 @@ connection are edited the same way; what a save writes to the file is in
 
 ## Change a value
 
-Select a cell and press Enter or F2, double-click it, or simply start
-typing. Tab moves to the next cell and keeps your change. In the Omarchy
-look `i` edits the cell, and its other keys are
-[its own](/tabletist/omarchy-keys/#editing).
+:look[Select a cell and press Enter or F2, double-click it, or simply start typing. Tab moves to the next cell and keeps your change. In the Omarchy look `i` edits the cell, and its other keys are [its own](/tabletist/omarchy-keys/#editing).]{all}:look[Select a cell and press :key[Enter] or :key[F2], double-click it, or simply start typing. :key[Tab] moves to the next cell and keeps your change.]{mac win}:look[`i` edits the cell, and :key[Tab] moves to the next cell and keeps your change. The other keys are [the Omarchy look's own](/tabletist/omarchy-keys/#editing).]{omarchy}
 
 Switching to another app leaves the editor open with what you typed, and
 you go on typing when you are back.
 
-To edit a long value, press Cmd/Ctrl+I (Enter in the Omarchy look) to
+To edit a long value, press :key[Mod+I]{omarchy="Enter"} to
 reach the row panel's fields, or double-click the value there.
 
+:::look{all}
 | To | Press |
 | --- | --- |
 | Set the value to NULL | Cmd/Ctrl+Backspace |
@@ -35,11 +33,23 @@ reach the row panel's fields, or double-click the value there.
 | Put the cell back as it was | Cmd/Ctrl+Z |
 | Leave the editor without the change | Esc |
 
+:::
+
+:::look{mac win}
+| To | Press |
+| --- | --- |
+| Set the value to NULL | Mod+Backspace |
+| Set the value to the column's DEFAULT | Mod+' |
+| Flip a boolean: true, false, NULL | Space |
+| Put the cell back as it was | Mod+Z |
+| Leave the editor without the change | Esc |
+
+:::
+
 Set NULL on a column that cannot be NULL does nothing, and the cell says
 why. Pressed on a field of the row panel, the field says it.
 
-The Omarchy look uses vim keys for these. They are in
-[Omarchy keys](/tabletist/omarchy-keys/#editing).
+:look[The Omarchy look uses vim keys for these. They are in [Omarchy keys](/tabletist/omarchy-keys/#editing).]{all}:look[`x` sets the value to NULL and `D` to the column's DEFAULT, :key[Space] flips a boolean, `u` puts the cell back as it was, and :key[Ctrl+C] leaves the editor without the change. The rest are in [Omarchy keys](/tabletist/omarchy-keys/#editing).]{omarchy}
 
 What you type is checked against the column's type before anything is
 sent: numbers and their ranges, booleans, enum values, the maximum length,
@@ -51,7 +61,7 @@ table it points at, as a [warning](#foreign-keys).
 A date, a time or a timestamp is typed, and a line under the editor says
 what will be stored as you type: `Thu 15 Jan 2026, 09:30 EST · sent as
 2026-01-15 09:30:00-05`. What is sent is always written the same way for
-the column's type, whatever you typed. Enter is refused while the text is
+the column's type, whatever you typed. :key[Enter] is refused while the text is
 no value of the column, and the line says why: `There is no 30 February.`
 
 | Column | PostgreSQL | MySQL | SQLite (declared type) |
@@ -112,11 +122,8 @@ where it has one, which apply at once, and on PostgreSQL **−∞** and **∞**
 for a date or a timestamp. A pick rewrites the field's text, as typing
 would: what the line says is still what is stored.
 
-The Omarchy look draws the month, and a timestamp's time, under its
-line, which says the day before the edit too (`was 15 jan`); they take no
-click, and their keys come later. Turn the calendar off with **Show a
-calendar when editing dates** in Settings › General, or `:set
-nocalendar` in the Omarchy look: the line stays.
+:look[The Omarchy look draws the month, and a timestamp's time, under its line, which says the day before the edit too (`was 15 jan`); they take no click, and their keys come later.]{omarchy all}
+:look[Turn the calendar off with **Show a calendar when editing dates** in Settings › General, or `:set nocalendar` in the Omarchy look: the line stays.]{all}:look[Turn the calendar off with **Show a calendar when editing dates** in Settings › General: the line stays.]{mac win}:look[Turn the calendar off with **calendar for dates** in Settings › General, or `:set nocalendar`: the line stays.]{omarchy}
 
 #### Zones
 
@@ -187,8 +194,8 @@ The cell shows the word until you save, and what the database stored
 after. Review SQL shows the keyword as it is sent.
 
 - In a text column these are text: `NULL` there is four letters. Use
-  Cmd/Ctrl+Backspace for NULL and Cmd/Ctrl+' for DEFAULT (`x` and `D` in
-  the Omarchy look). PostgreSQL's `citext` is a text column.
+  :key[Mod+Backspace]{omarchy="`x`"} for NULL and :key[Mod+']{omarchy="`D`"} for DEFAULT.
+  PostgreSQL's `citext` is a text column.
 - In a JSON column `null` is a JSON document. `NULL` and `DEFAULT` in
   capitals are the database's.
 - The same goes for a type that is no number, boolean, date or time and
@@ -204,8 +211,7 @@ after. Review SQL shows the keyword as it is sent.
   **now** button beside it sets the same thing. So does a MySQL
   `TIMESTAMP`'s while its session's zone is not known, as the calendar
   has no **Now** there. The calendar's **Now** is the time it is as you
-  click it. The Omarchy look has no button: type
-  `now()` there.
+  click it. :look[The Omarchy look has no button: type `now()` there.]{omarchy all}
 - In a new row, a cell you leave alone is its default already, so
   `DEFAULT` there takes the value out again.
 
@@ -230,14 +236,14 @@ by its key. An id you type or paste in full is taken as it is.
 
 The first row is highlighted when what you typed is in its name or is its
 id. When the rows only begin with what you typed in their ids, none is, and
-Enter keeps your text: `12` stays 12 and does not become row 120.
+:key[Enter] keeps your text: `12` stays 12 and does not become row 120.
 
-Press Enter on a cell without typing (`i` in the Omarchy look) to see the
+Press :key[Enter]{omarchy="`i`"} on a cell without typing to see the
 table's first rows, with the row the cell points at now on top.
 
 The list holds up to 50 rows and shows eight at a time. Its last line says
 when the table has more: type more to narrow them. Where the column takes
-NULL, **Set NULL** under the list sets it, as Cmd/Ctrl+Backspace does.
+NULL, **Set NULL** under the list sets it, as :key[Mod+Backspace]{omarchy="`x`"} does.
 
 The picker is on the cells of the grid and on the fields of the row panel,
 in a new row and in a copy too. A key of several columns is edited as text.
@@ -246,17 +252,16 @@ in a new row and in a copy too. A key of several columns is edited as text.
 
 The label column is what a row of the other table is read by: each line of
 the list shows it beside the row's id, and it is what your text is searched
-in. The foot of the list names it, **Label name · Automatic**. The Omarchy
-look names it in the status line.
+in. :look[The foot of the list names it, **Label name · Automatic**. The Omarchy look names it in the status line.]{all}:look[The foot of the list names it, **Label name · Automatic**.]{mac win}:look[The status line names it.]{omarchy}
 
 Automatic is the table's first text column that is not a key. To pick
-another, press Cmd/Ctrl+L or click the label at the foot. A chooser opens
+another, press :look[Cmd/Ctrl+L or click the label at the foot]{all}:look[:key[Mod+L] or click the label at the foot]{mac win}:look[:key[Ctrl+L]]{omarchy}. A chooser opens
 beside the list. The cell stays in edit, with your text as you left it.
 
 | To | Press |
 | --- | --- |
-| Move in the chooser | Up, Down (`j` and `k` too in the Omarchy look) |
-| Jump to a column | Type the letter its name begins with (not in the Omarchy look, where letters are keys) |
+| Move in the chooser | Up, Down:look[ (`j` and `k` too in the Omarchy look)]{all}:look[ (`j` and `k` too)]{omarchy} |
+| :look[Jump to a column]{mac win all} | Type the letter its name begins with:look[ (not in the Omarchy look, where letters are keys)]{all} |
 | Choose the highlighted line | Enter, or click it |
 | Close the chooser and keep the label | Esc |
 
@@ -278,15 +283,13 @@ The same choice can be made with no cell open, in the table's
 read-only connection, where no cell opens, that is where it is made.
 
 When a column you chose is renamed or dropped, the label goes back to
-Automatic and the list says so once (the status line does, in the Omarchy
-look). A table that has only its key column has nothing to choose, and
+Automatic and :look[the list says so once (the status line does, in the Omarchy look)]{all}:look[the list says so once]{mac win}:look[the status line says so once]{omarchy}. A table that has only its key column has nothing to choose, and
 says so.
 
 An id you type yourself is looked up when you leave the cell. If no row
 has it, the cell gets an outline and says so under the pointer, the row
 panel says it under the field ("No publisher with id 12"), and the bar
-counts it where it has the room: "1 value names no row". The Omarchy look
-says it in the line under the grid, with a `?`.
+counts it where it has the room: "1 value names no row". :look[The Omarchy look says it in the line under the grid, with a `?`.]{omarchy all}
 
 It is a warning, not a mistake to fix. You can still save, and the
 database decides: a row may be there by then, and a table that points at
@@ -298,12 +301,11 @@ from the list is not looked up again.
 Nothing is written while you edit. Your changes stay pending, and a bar
 appears with what you can do with them.
 
-- **Save** (Cmd/Ctrl+S) writes all of them in one transaction. Either
+- **Save** (:key[Mod+S]{omarchy="Ctrl+S"}) writes all of them in one transaction. Either
   every change is written or none is.
-- **Discard all** drops them, and shows its key (`:e!` in the Omarchy
-  look). In the macOS and Windows looks, Esc on the grid with no cell
-  being edited asks before it drops them.
-- **Review SQL** (Cmd/Ctrl+Shift+D; `:diff` in the Omarchy look) shows the
+- **Discard all** drops them, and shows its key:look[ (`:e!` in the Omarchy look)]{all}:look[ (`:e!`)]{omarchy}.
+  :look[In the macOS and Windows looks, Esc on the grid with no cell being edited asks before it drops them.]{all}:look[:key[Esc] on the grid with no cell being edited asks before it drops them.]{mac win}
+- **Review SQL**:look[ (Cmd/Ctrl+Shift+D; `:diff` in the Omarchy look)]{all}:look[ (:key[Mod+Shift+D])]{mac win}:look[ (`:diff`)]{omarchy} shows the
   statements a save will run.
   **Copy SQL** in that panel copies them.
 
@@ -334,19 +336,17 @@ screen.
 
 ## Add a row
 
-Press **Add row** in the table's header, or Cmd/Ctrl+N while the rows are
-in front. The new row appears at the top of the grid, with the cursor in
-its first value that has to be given. In the Omarchy look, `o` opens the
-row below the cursor's row and `O` above it.
+Press **Add row** in the table's header:look[, or Cmd/Ctrl+N while the rows are in front]{all}:look[, or :key[Mod+N] while the rows are in front]{mac win}. The new row appears at the top of the grid, with the cursor in
+its first value that has to be given. :look[In the Omarchy look, `o` opens the row below the cursor's row and `O` above it.]{omarchy all}
 
 A new row is green until it is saved, and each of its cells says what the
 database will do if you leave it alone:
 
-- **required** (a red `*` after the column's name in the Omarchy look):
+- **required**:look[ (a red `*` after the column's name in the Omarchy look)]{all}:look[ (a red `*` after the column's name)]{omarchy}:
   the column cannot be NULL and has no default. Save waits for a value.
-  The Omarchy look's status line names the column, while you type too.
+  :look[The Omarchy look's status line names the column, while you type too.]{omarchy all}
 - A fainter value: the column's default. Where the column lists its
-  values it is the value's tag, faded (dimmed text in the Omarchy look).
+  values it is the value's tag, faded:look[ (dimmed text in the Omarchy look)]{all}:look[ (dimmed text)]{omarchy}.
   Slanted, it is a default the database works out for each row, like
   `CURRENT_TIMESTAMP`.
 - **NULL**: the column takes NULL and has no default.
@@ -354,18 +354,17 @@ database will do if you leave it alone:
   it does for an identity column or a computed one. Such a cell cannot be
   typed into.
 
-Fill it as you edit any row. Cmd/Ctrl+Z on a cell (`u` in the Omarchy
-look) takes its value out again. Esc leaves the editor and keeps the row.
-While new rows wait to be saved, the Omarchy look counts them at the right
-of the table's header: `+1`.
+Fill it as you edit any row. :key[Mod+Z]{omarchy="`u`"} on a cell
+takes its value out again. :key[Esc] leaves the editor and keeps the row.
+:look[While new rows wait to be saved, the Omarchy look counts them at the right of the table's header: `+1`.]{omarchy all}
 
 The row is saved with everything else that is pending, in the same
 transaction. Only the columns you set are sent, and **Review SQL** shows
 the `INSERT`. After the save the row shows what the database stored: its
 id, its defaults. It stays where it was until the next reload or sort.
 
-- Backspace or Delete drops a new row that is not saved yet (`dd` in the
-  Omarchy look). **Discard all** drops every new row with the other changes.
+- :look[Backspace or Delete drops a new row that is not saved yet (`dd` in the Omarchy look).]{all}:look[:key[Backspace] or :key[Delete] drops a new row that is not saved yet.]{mac win}:look[`dd` drops a new row that is not saved yet.]{omarchy}
+  **Discard all** drops every new row with the other changes.
 - If the database refuses the row, nothing is written. The row stays, in
   red, with the database's words on it.
 - On a table with a trigger, and on MySQL where the new row cannot be
@@ -383,29 +382,41 @@ alone, as its cell does: **required**, the default with **from DEFAULT**,
 `CURRENT_TIMESTAMP on save` for a default the database works out, and
 **Assigned by the database on save**.
 
-Click a value to edit it there, or press Cmd/Ctrl+I (Enter in the Omarchy
-look) and then Enter. Enter takes what you typed and goes on to the next
+Click a value to edit it there, or press :key[Mod+I]{omarchy="Enter"}
+and then :key[Enter]. :key[Enter] takes what you typed and goes on to the next
 field. **Discard new row**
-drops the row, and **Add another** adds one more. The Omarchy look has
-its keys for both, `dd` and `o`, and they work from a field of the form
-too.
+drops the row, and **Add another** adds one more. :look[The Omarchy look has its keys for both, `dd` and `o`, and they work from a field of the form too.]{omarchy all}
 
 On a table without a primary key the form says at its top that the row
 cannot be edited or deleted once it is saved.
 
 ## Duplicate a row
 
-Select a row and press Cmd/Ctrl+D, or **Duplicate** in the row panel's
+:::look{mac win all}
+Select a row and press :key[Mod+D], or **Duplicate** in the row panel's
 footer, under the row's fields. A copy of the row appears at the top of
-the grid as a new row, to be changed and saved like any other. The
-Omarchy look has neither the key nor the button. There, `yy` yanks the
+the grid as a new row, to be changed and saved like any other.
+:::
+
+:::look{all}
+The Omarchy look has neither the key nor the button. There, `yy` yanks the
 cursor's row, and `p` puts a copy below the cursor's row, `P` above it.
 The yanked row stays for the next `p`, through a reload too. `yy` also
 puts the row on the clipboard, unless it is a new row that is not saved
 yet.
+:::
 
-With several rows selected, Cmd/Ctrl+D copies each of them: the copies
+:::look{omarchy}
+`yy` yanks the cursor's row, and `p` puts a copy below the cursor's row,
+`P` above it, as a new row to be changed and saved like any other. The
+yanked row stays for the next `p`, through a reload too. `yy` also puts
+the row on the clipboard, unless it is a new row that is not saved yet.
+:::
+
+:::look{mac win all}
+With several rows selected, :key[Mod+D] copies each of them: the copies
 stand at the top in the grid's order, and the first is the one to edit.
+:::
 
 A new row is copied the same way, by the keys: its form has no
 **Duplicate** button.
@@ -425,8 +436,8 @@ cursor was in.
 
 Where an added row's cell says **required**, the copy's says **required ·
 unique** in a column it cleared for being unique or of the primary key,
-and so does that column's field in the row panel, in every look. In the
-Omarchy look the grid has the column's red `*` in place of the words.
+and so does that column's field in the row panel, in every look.
+:look[In the Omarchy look the grid has the column's red `*` in place of the words.]{omarchy all}
 
 Binary values are not copied, and neither is text over 256 KiB. A column
 whose structure the app does not know is not copied either, and the form
@@ -434,34 +445,38 @@ calls it unknown. The row panel, as the copy's form, says at its top
 which columns were copied (the first of them where there are many), which
 were cleared and why, and which were not copied and why.
 
-In the Omarchy look, `yy` and `p` copy one row at a time.
+:look[In the Omarchy look, `yy` and `p` copy one row at a time.]{omarchy all}
 
 ## Delete a row
 
-Select a row and press Backspace (Delete works too), or press **Delete**
-in the row panel. In the Omarchy look the key is `dd`. The row is marked:
+:look[Select a row and press Backspace (Delete works too), or press **Delete** in the row panel. In the Omarchy look the key is `dd`.]{all}:look[Select a row and press :key[Backspace] (:key[Delete] works too), or press **Delete** in the row panel.]{mac win}:look[Select a row and press `dd`, or press **Delete** in the row panel.]{omarchy}
+The row is marked:
 it stays where it is, struck through on a red tint, until you save.
 Nothing has reached the database yet.
 
 Press the key again on a marked row to restore it, or press **Restore**
-in the row panel, or undo (Mod+Z, `u`). Edits you had made to the row are
+in the row panel, or undo:look[ (Cmd/Ctrl+Z, `u` in the Omarchy look)]{all}:look[ (:key[Mod+Z])]{mac win}:look[ (`u`)]{omarchy}. Edits you had made to the row are
 kept while it is marked and come back with it. They are not saved while
 it is.
 
 A new row that is not saved yet is dropped by the same key, and leaves
 nothing to save.
 
+:::look{mac win all}
 To delete several rows at once, select them first: click a row's number
-and Shift-click or Cmd/Ctrl-click others, or select cells across the rows
-(hold Shift and press the Up or Down arrow). The footer says how many are
-selected. Backspace then marks every row the selection covers. Pressed again
+and Shift-click or :look[Cmd/Ctrl-click]{all}:look[Cmd-click]{mac}:look[Ctrl-click]{win} others, or select cells across the rows
+(hold :key[Shift] and press the :key[Up] or :key[Down] arrow). The footer says how many are
+selected. :key[Backspace] then marks every row the selection covers. Pressed again
 it restores them all, and where only some of them were marked it marks the
 rest. New rows among them are dropped. One press takes up to 1,000 rows:
 for more, delete with a statement in the SQL editor.
+:::
 
+:::look{omarchy all}
 In the Omarchy look, press `V` on a row, move to the last row with `j` or
 `k`, and press `d`. A count does the same from the cursor down: `3dd`
 marks three rows.
+:::
 
 Save writes the deletes with everything else that is pending, in one
 transaction: new rows first, then changed rows, then deleted rows.
@@ -482,8 +497,7 @@ count is in a line stands without its number.
   and a line says which row was already gone.
 - If the database refuses a delete because a foreign key still points
   at the row, nothing is saved. The row stays marked and says how many
-  rows of which table point at it, and **Open rows** opens them (`gd` in
-  the Omarchy look). Any other refusal shows the database's message.
+  rows of which table point at it, and **Open rows** opens them:look[ (`gd` in the Omarchy look)]{all}:look[ (`gd`)]{omarchy}. Any other refusal shows the database's message.
 - Where a table's rows point at other rows of the same table, a row is
   deleted before the row it points at, so marking a parent and its
   children deletes them together.
@@ -503,14 +517,14 @@ versions side by side: what you loaded, what the server holds now, and
 yours. Then you choose:
 
 - **Keep mine, reload row** loads the row again and keeps your change
-  pending. Esc does the same.
+  pending. :key[Esc] does the same.
 - **Use server values** drops your change to that row.
 - **Overwrite** writes your values over the server's.
 
 <a class="shot" href="/tabletist/assets/images/macos-edit-conflict.webp"><img src="/tabletist/assets/images/macos-edit-conflict.webp" alt="The question about a row that changed on the server: what was loaded, what the server holds now and your values, side by side" width="2560" height="1600" loading="lazy"></a>
 
 If someone deleted the row, there is nothing to reload or overwrite:
-**Discard my changes** drops your change, and Esc leaves it pending.
+**Discard my changes** drops your change, and :key[Esc] leaves it pending.
 
 ## What cannot be edited
 
````

- [ ] **Step 2: Check**

Run: `npm run check`
Expected: PASS. `dist/editing-data.md` against the page before: the Omarchy look's keys move into a parenthesis beside each key (`Cmd/Ctrl+Backspace (`x` in the Omarchy look)`), and undo reads `(Cmd/Ctrl+Z, `u` in the Omarchy look)`, not `(Mod+Z, `u`)`. The key table reads as today.

- [ ] **Step 3: Commit**

```bash
git add docs/src/content/docs/editing-data.md
git commit -m "Mark the Editing data page for each look"
```

### Task 3: SQL editor and Agents

**Files:**
- Modify: `docs/src/content/docs/sql-editor.md`, `docs/src/content/docs/agents.md`

- [ ] **Step 1: Mark the pages**

````diff
diff --git a/docs/src/content/docs/agents.md b/docs/src/content/docs/agents.md
index 6c820f72..248c885c 100644
--- a/docs/src/content/docs/agents.md
+++ b/docs/src/content/docs/agents.md
@@ -110,7 +110,7 @@ claude mcp add tabletist -- "C:\Users\Ada Lovelace\AppData\Local\Programs\Tablet
 
 Copy gives the one your Tabletist needs.
 
-In the Omarchy look, `y` on the Agents pane copies Claude Code's command.
+:look[In the Omarchy look, `y` on the Agents pane copies Claude Code's command.]{omarchy all}
 
 ## Allow a connection
 
@@ -123,8 +123,7 @@ least rows per answer and statement timeout of the Files connection's
 and theirs. **Read** lets agents read a connection. Set
 it in any of these places:
 
-- In Connections: a row's "…" menu, or `a` on a row in the Omarchy
-  look.
+- In Connections: :look[a row's "…" menu, or `a` on a row in the Omarchy look.]{all}:look[a row's "…" menu.]{mac win}:look[a row's "…" menu, or `a` on a row.]{omarchy}
 - In the connection's form: its **Agents** section, which also has the
   rows per answer and the statement timeout.
 - In the connection's Agents tab, while it says agents can't use it:
@@ -230,9 +229,7 @@ waits for your answer: see [below](#changes-made-outside-tabletist).
 ## See what agents do
 
 Each connection window has an Agents tab for its connection. It opens
-from the **Agents** entry at the bottom of the sidebar, from Cmd+Option+A
-on macOS, Ctrl+Alt+A on Windows, or `ga` and `:agents` in the Omarchy
-look, from quick open on macOS and Windows, from Connections, and from
+from the **Agents** entry at the bottom of the sidebar, from :look[Cmd+Option+A on macOS, Ctrl+Alt+A on Windows, or `ga` and `:agents` in the Omarchy look, from quick open on macOS and Windows]{all}:look[:key[Mod+Alt+A], from quick open]{mac win}:look[`ga` and `:agents`]{omarchy}, from Connections, and from
 **Show Agents tab** in **Settings › Agents**. Nothing an agent does opens
 it for you.
 
@@ -263,8 +260,7 @@ how long it took, and how it ended. Rows themselves are never logged. The
 log is read from its file, so it shows past calls with the server off and
 with agents' access off. **Settings › Agents › Keep the activity log**
 says for how many days a call is kept. Open it with **Show log** or the
-switch at the tab's top, or `l` in the Omarchy look, and `:agents log`
-from anywhere in the window.
+switch at the tab's top:look[, or `l` in the Omarchy look, and `:agents log` from anywhere in the window]{all}:look[, or `l`, and `:agents log` from anywhere in the window]{omarchy}.
 
 A call that brought a statement is in its connection's
 [History tab](/tabletist/sql-editor/#history) too, among what you
@@ -280,10 +276,7 @@ agent of those that called or **All agents**, one way a call ended
 **stopped**) or **All results**, and **Search requests…**, which finds
 the text anywhere in a statement or in the tables `describe_schema` was
 asked for, English letters in either case. The count then says how many
-calls match. In the Omarchy look, `L` switches between this connection
-and all of them, and `/` opens the other filters over the list, with the
-keyboard in the search: Tab moves to the agents and the results, Enter
-or Space picks one, and Esc closes them and keeps them. A line under the
+calls match. :look[In the Omarchy look, `L` switches between this connection and all of them, and `/` opens the other filters over the list, with the keyboard in the search: :key[Tab] moves to the agents and the results, :key[Enter] or :key[Space] picks one, and :key[Esc] closes them and keeps them.]{omarchy all} A line under the
 bar says what they are set to.
 
 ### A call's details
@@ -297,13 +290,12 @@ database: this one for a call on this connection, another that is open,
 or one that opens and connects for it. Its values come first, as the log
 keeps them, in a comment line each (`-- $1 = 9100000000000000004` on
 PostgreSQL, `?1` on SQLite, `? #1` on MySQL), for you to put in its
-placeholders. A call on a connection deleted since cannot be opened. In
-the Omarchy look `j` and `k` move among the calls, Enter shows the
-details, `o` opens the statement, and Esc closes them.
+placeholders. A call on a connection deleted since cannot be opened.
+:look[In the Omarchy look `j` and `k` move among the calls, :key[Enter] shows the details, `o` opens the statement, and :key[Esc] closes them.]{omarchy all}
 
 ### Export
 
-**Export…**, at the bar's right, or `E` in the Omarchy look, saves every
+**Export…**, at the bar's right,:look[ or `E` in the Omarchy look,]{all}:look[ or `E`,]{omarchy} saves every
 call that passes the filters, not only those on the screen, the newest
 first as the list shows them. Name the file `.jsonl` (or `.ndjson`) for
 JSON Lines, one object a line; anything else is CSV, with a line of the
@@ -329,5 +321,4 @@ Agents cannot change Tabletist's files through MCP. A program that edits
 until you answer: see
 [The connections file](/tabletist/connections-file/#agent-access-changed-outside-tabletist).
 
-The Omarchy look's keys for the Agents tab and the Settings screen are in
-[Omarchy keys](/tabletist/omarchy-keys/#the-agents-tab).
+:look[The Omarchy look's keys for the Agents tab and the Settings screen are in [Omarchy keys](/tabletist/omarchy-keys/#the-agents-tab).]{omarchy all}
diff --git a/docs/src/content/docs/sql-editor.md b/docs/src/content/docs/sql-editor.md
index 8488c056..0cba68d9 100644
--- a/docs/src/content/docs/sql-editor.md
+++ b/docs/src/content/docs/sql-editor.md
@@ -3,18 +3,18 @@ title: SQL editor
 description: Run statements, choose between read-only and read-write runs, and read the results and messages.
 ---
 
-Press Cmd/Ctrl+T for a new SQL editor. Each one is a tab named
+Press :key[Mod+T]{omarchy="Ctrl+T"} for a new SQL editor. Each one is a tab named
 **Query 1**, **Query 2** and so on, and belongs to the connection it was
 opened on.
 
 ## Run
 
-- **Run** (Cmd/Ctrl+Return) runs the statement the cursor is in, or the
+- **Run** (:key[Mod+Enter]{omarchy="Ctrl+Enter"}) runs the statement the cursor is in, or the
   whole script where **Settings › Editor** says so. With text selected,
   it runs what you selected, exactly.
-- **Run all** (Cmd/Ctrl+Shift+Return) runs the whole script, or what you
+- **Run all** (:key[Mod+Shift+Enter]{omarchy="Ctrl+Shift+Enter"}) runs the whole script, or what you
   selected.
-- Cmd/Ctrl+. cancels a run. In the Omarchy look the key is Ctrl+C.
+- :key[Mod+.]{omarchy="Ctrl+C"} cancels a run.
 
 <a class="shot" href="/tabletist/assets/images/macos-sql.webp"><img src="/tabletist/assets/images/macos-sql.webp" alt="A SQL editor with two statements, the result of the one at the cursor under it" width="2560" height="1600" loading="lazy"></a>
 
@@ -30,8 +30,7 @@ follows it.
 
 ## Read-only and read-write
 
-The toolbar's switch (Cmd/Ctrl+Shift+M; `:ro` and `:rw` in the Omarchy
-look) sets what a run may do.
+The toolbar's switch:look[ (Cmd/Ctrl+Shift+M; `:ro` and `:rw` in the Omarchy look)]{all}:look[ (:key[Mod+Shift+M])]{mac win}:look[ (`:ro` and `:rw`)]{omarchy} sets what a run may do.
 
 - **Read-only.** The run happens in a read-only transaction that is
   rolled back. Nothing is changed.
@@ -52,9 +51,8 @@ an `UPDATE` or a `DELETE` with no `WHERE` or `LIMIT` of its own (a
 table with its `ON` counts as one), and a `TRUNCATE`. The
 question names the table and, where the sidebar has the database's count
 of its rows, about how many it holds: "Update every row in
-book_covers?". **Cancel** sends nothing; **Run anyway** runs it. In the
-Omarchy look the question takes the status line's place: `y` runs, `n`,
-Enter or Esc does not. **Settings › Editor** can stop the question for
+book_covers?". :look[**Cancel** sends nothing; **Run anyway** runs it. In the Omarchy look the question takes the status line's place: `y` runs, `n`, Enter or Esc does not.]{all}:look[**Cancel** sends nothing; **Run anyway** runs it.]{mac win}:look[The question takes the status line's place: `y` runs, `n`, :key[Enter] or :key[Esc] does not.]{omarchy}
+**Settings › Editor** can stop the question for
 `UPDATE` and `DELETE`; a `TRUNCATE` always asks.
 
 A new tab opens in Read-only. With **New tabs run in** set to Follow
@@ -78,7 +76,7 @@ run that was rolled back leaves the sidebar as it is.
 ## Results and messages
 
 **Results** shows the rows of the statement you ran. Select a row and
-press Cmd/Ctrl+Shift+R (Enter in the Omarchy look) to read every field of
+press :key[Mod+Shift+R]{omarchy="Enter"} to read every field of
 it in the row panel. When the limit cut a result short, it says "Limited
 to 1,000 rows", and **Show all** runs that statement again, alone, with no
 limit (it keeps the timeout). It is offered for a run that only read,
@@ -105,25 +103,23 @@ back.
 
 ## Format
 
-**Format** (Cmd/Ctrl+Shift+F; in the Omarchy look `=` with the keyboard
-out of the text, and with [vim keys](#vim) `==` and `gg=G`) lays
+**Format**:look[ (Cmd/Ctrl+Shift+F; in the Omarchy look `=` with the keyboard out of the text, and with [vim keys](#vim) `==` and `gg=G`)]{all}:look[ (:key[Mod+Shift+F])]{mac win}:look[ (`=` with the keyboard out of the text, and with [vim keys](#vim) `==` and `gg=G`)]{omarchy} lays
 queries out in river style, with reserved words in the case
-**Settings › Editor** sets (upper case on macOS and Windows and lower
-case in the Omarchy look until you choose, or as you typed them), the
+**Settings › Editor** sets:look[ (upper case on macOS and Windows and lower case in the Omarchy look until you choose, or as you typed them)]{all}:look[ (upper case until you choose, or as you typed them)]{mac win}:look[ (lower case until you choose, or as you typed them)]{omarchy}, the
 commas of a `SELECT`'s or a `WITH`'s list trailing or leading, and a
 `CASE`'s parts in by the indent set. It formats the statements in the selection, or the whole
 script when nothing is selected. Only whitespace and the case of
 keywords change, and one undo takes it back.
 
-Tab puts in an indent (two spaces until you set four or a tab), at the
+:key[Tab] puts in an indent (two spaces until you set four or a tab), at the
 start of every line a selection touches when there is one (blank lines
-stay blank), and Shift+Tab takes one off. Enter starts the new line
+stay blank), and :key[Shift+Tab] takes one off. :key[Enter] starts the new line
 with the spaces and tabs the line it breaks starts with, so what follows
-the cursor keeps its column. While the completion list is open, Tab
+the cursor keeps its column. While the completion list is open, :key[Tab]
 accepts its row first.
 
 A bracket or a quote you type gets its closing one, which you type over,
-or delete with Backspace while the pair is empty. Typed over a selection,
+or delete with :key[Backspace] while the pair is empty. Typed over a selection,
 the two go round it. **Settings › Editor** turns this off. There, Wrap
 wraps long lines at the editor's width, each numbered once.
 
@@ -131,9 +127,8 @@ wraps long lines at the editor's width, each numbered once.
 
 With **Settings › Editor › Keybindings** set to Vim (the Omarchy look's
 own), the editor has vim's modes. A new tab is in insert mode, where you
-type as in any editor and the status line (on macOS and Windows, the
-footer) says `-- INSERT --`. Esc (or Ctrl+[) goes to normal mode, where
-the cursor is a block and keys are commands; Esc there gives the keyboard
+type as in any editor and the :look[status line (on macOS and Windows, the footer)]{all}:look[footer]{mac win}:look[status line]{omarchy} says `-- INSERT --`. :key[Esc] (or :key[Ctrl+\[]) goes to normal mode, where
+the cursor is a block and keys are commands; :key[Esc] there gives the keyboard
 up, to the results and the sidebar, where the keys of the results and of
 the error marks (`]e`, `[e`) work. Coming back, the editor is in the mode
 it was left in.
@@ -149,8 +144,8 @@ In normal mode:
   lines (`dd`, `cc`, `yy`); `>` and `<` indent and outdent the same way;
   `x` `X` `D` `Y`, `p` `P` to put back what was deleted or yanked, `J`
   to join lines, `r` to replace a character, `~` to change its case.
-- `u` undoes and Ctrl+R redoes: a command is a step, and so is an
-  insert, from the key that started it to Esc. Moving the cursor is not.
+- `u` undoes and :key[Ctrl+R] redoes: a command is a step, and so is an
+  insert, from the key that started it to :key[Esc]. Moving the cursor is not.
   The last 100 steps are kept, holding no more than 16 MB of script
   together: a very large script keeps fewer.
 - `==` formats the statement at the cursor, `gg=G` the whole script, and
@@ -164,31 +159,29 @@ selection, `o` goes to its other end, and `d` (or `x`), `c` (or `s`),
 `y`, `>`, `<`, `=`, `J`, `~`, `u`, `U` and `p` act on it. What a visual
 selection holds is what Run runs. Text objects (`iw`, `i(`), `.`,
 search, registers, marks, macros and paging (`Ctrl+F`, `Ctrl+D`) are not
-there; the field's own keys (copy, paste, select all, Page Up and Page
-Down) work in every mode.
+there; the field's own keys (copy, paste, select all, :key[Page Up] and :key[Page Down])
+work in every mode.
 
 ## Completion
 
 Keywords, schemas, tables, views and the columns of the tables in your
-statement are offered while you type. Ctrl+Space asks for the list
-anywhere, and so does Cmd/Ctrl+I on macOS and Windows. **Settings ›
+statement are offered while you type. :key[Ctrl+Space] asks for the list
+anywhere:look[, and so does Cmd/Ctrl+I on macOS and Windows]{all}:look[, and so does :key[Mod+I]]{mac win}. **Settings ›
 Editor** can have the list open only when you ask, or never, and sets
 the case keywords are offered in.
 
 <a class="shot" href="/tabletist/assets/images/macos-sql-complete.webp"><img src="/tabletist/assets/images/macos-sql-complete.webp" alt="The completion list under a table name being typed, offering the tables that match" width="2560" height="1600" loading="lazy"></a>
 
-Tab accepts the highlighted row, and Esc closes the list. Enter accepts
+:key[Tab] accepts the highlighted row, and :key[Esc] closes the list. :key[Enter] accepts
 too once you moved in the list or asked for it. When the list opened by
 itself and its row is only a guess (it does not begin with what you
-typed), or is what you typed already, Enter stays a line break.
+typed), or is what you typed already, :key[Enter] stays a line break.
 
 ## History
 
 Each connection window has a **History** tab: every statement run on the
-connection, the newest first and grouped by day. Show it with Cmd/Ctrl+Y,
-**View › History** on macOS, the clock at the right of the sidebar's SQL
-Editor button, `> History` in quick open, or `:history` in the Omarchy
-look. It never opens by itself, and closes like any tab.
+connection, the newest first and grouped by day. :look[Show it with Cmd/Ctrl+Y, **View › History** on macOS, the clock at the right of the sidebar's SQL Editor button, `> History` in quick open, or `:history` in the Omarchy look.]{all}:look[Show it with :key[Mod+Y], **View › History**, the clock at the right of the sidebar's SQL Editor button, or `> History` in quick open.]{mac}:look[Show it with :key[Mod+Y], the clock at the right of the sidebar's SQL Editor button, or `> History` in quick open.]{win}:look[Show it with `:history`.]{omarchy}
+It never opens by itself, and closes like any tab.
 
 It keeps every source, each marked as such:
 
@@ -225,9 +218,7 @@ editor, which runs nothing until you switch it to read-write and run it.
 
 The filters above the list choose a source and a result, and **Search
 SQL…** finds a text in the statements, in any case; an agent's entry is
-found by its agent and tool alone. In the Omarchy look `/` opens the same
-filter as a line: plain words search the SQL, and `source:` and `result:`
-choose.
+found by its agent and tool alone. :look[In the Omarchy look `/` opens the same filter as a line: plain words search the SQL, and `source:` and `result:` choose.]{omarchy all}
 
 The history is kept on this computer, never with a result's rows: the
 last 1,000 statements of each connection, which **Settings › Editor ›
````

- [ ] **Step 2: Check**

Run: `npm run check`
Expected: PASS. `dist/sql-editor.md`: `Cmd/Ctrl+Return` is `Cmd/Ctrl+Enter`, twice, and cancel says `Cmd/Ctrl+. (Ctrl+C in the Omarchy look)`. `dist/agents.md`: no difference.

- [ ] **Step 3: Commit**

```bash
git add docs/src/content/docs/sql-editor.md docs/src/content/docs/agents.md
git commit -m "Mark the SQL editor and Agents pages for each look"
```

### Task 4: Check by eye, then the pull request

Not a test: in headless Chromium (`playwright-core`, `executablePath: '/usr/bin/chromium'`, outside the repository), with `npx astro preview --port 4329`:

1. Each look on the four pages: the words of another look left in a view are about systems (mako, the Dock, the taskbar, paths) or say the Omarchy look's own setting (Vim keybindings); no space before a full stop or a comma where a passage is hidden.
2. The Omarchy look's reading: no sentence leans on one it hides.
3. No console error.

Stop the preview after. Screenshots stay out of the repository. Commit this plan and the spec, push, and open the pull request against `main`, saying it holds run 2's commits until #426 merges.
