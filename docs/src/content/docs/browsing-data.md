---
title: Browsing data
description: The sidebar, the data grid, sorting, filters, the row panel, and the Structure and DDL views.
---

Everything you do with a table short of changing it: find it in the sidebar,
page, sort and filter its rows, read one row in full, look at its structure
and DDL, and copy or export what you select. Changing it is in
[Editing data](/editing-data/).

## The sidebar

The sidebar shows the tables and views of one schema at a time. Tables
that share a prefix, such as `book_`, fold into a group. Inside an open
group the prefix is dropped (`book_covers` shows as `covers`), the group's
tables stand in from its name, and a line runs along them; the pointer
over one shows its full name. Groups have
one level: `book_cover_sizes` sits under `book_` as `cover_sizes`. You can
also list them flat, with full names.

Quick open (:key[Mod+P]{omarchy="Ctrl+P"}) finds any
table or view by name without the sidebar, in this connection or in every
open one. :look[On macOS and Windows the magnifier beside the sidebar's schema opens it (with the key beside it where there is room; a very narrow sidebar drops the magnifier too, and the key still opens it), and `>` typed first lists the commands instead (and, with a word after it, the settings); in the Omarchy look `/` in the sidebar filters its list, and the first line of the key hints under the tree names quick open's key.]{all}:look[The magnifier beside the sidebar's schema opens it (with the key beside it where there is room; a very narrow sidebar drops the magnifier too, and the key still opens it), and `>` typed first lists the commands instead (and, with a word after it, the settings).]{mac win linux}:look[In the sidebar, `/` filters its list, and the first line of the key hints under the tree names quick open's key.]{omarchy}

System schemas such as `pg_catalog` and `information_schema` are hidden.
[A setting](/settings-file/)
shows them.

## The data grid

A table opens on its data, with the keyboard on its rows, whether you
click it in the sidebar or press :key[Enter] on it. The grid marks primary keys and foreign keys,
shows JSON at a glance, and draws enum, CHECK and boolean values as colored
tags.

A text value that is a color has a swatch of it beside the text, here and
in the row panel, in place of a tag where its column would give it one. It
reads hex (`#3a7bd5`, with three, four, six or eight digits), `rgb()` and
`rgba()`, `hsl()` and `hsla()`, and `oklch()`, with commas or spaces as CSS
allows. The whole value has to be the color, and a name such as `red` gets
no swatch. The text itself stays as it is stored.

A UUIDv7 or a ULID holds the moment it was made. Hold the pointer over one,
in a table or a SQL result, to read it: `Created 13 Dec 2026, 09:30 · 3 days
ago`. The [row panel](#the-row-panel) says the same under the value, without
the pointer. The time is in the zone of the
[Time zone for timestamptz](/settings-window/#time-zone-for-timestamptz)
setting, on every database. A UUIDv7 is recognized in a UUID column, as text
with its hyphens, and as 16 bytes. A ULID is recognized as text of 26
characters whose time is 2016 or later. UUIDs of other versions say nothing:
the older ones that hold a time, versions 1 and 6, are not read.

<a class="shot" href="/assets/images/macos-table.webp"><img src="/assets/images/macos-table.webp" alt="A table's data grid sorted by a column, with a row open in the row panel beside it" width="2560" height="1600" loading="lazy"></a>

- **Pages.** The grid loads 1,000 rows at a time unless you change
  [Rows per page](/settings-window/#rows-per-page)
  in Settings. :key[Mod+Alt+Left and Right]{omarchy="Ctrl+Alt+Left and Right"} move between pages.
- **Moving.** The arrows move a cell at a time. :look[Cmd/Ctrl with an arrow goes to the first or last row, or the first or last column, in the macOS and Windows looks.]{all}:look[:key[Mod] with an arrow goes to the first or last row, or the first or last column.]{mac win linux}
- **Sorting.** Click a column's header to sort by it: ascending, then
  descending, then not at all. The server does the sorting.
- **Counts.** The footer shows the range you are looking at and the
  table's size. For a large table the size is the database's estimate, such
  as `~1.2M`. Click **Count** for the exact number.
- **Cancel.** :key[Mod+.]{omarchy="Ctrl+C"} cancels a running query.
- **Reload.** :key[Mod+R]{omarchy="`R`"} loads the page again.

A table without a primary key is marked **Unordered**: its rows may move
between pages.

## Filters

Press :key[Mod+F]{omarchy="Ctrl+F"}, or click **Add filter**. A filter is a list of
conditions, and a row must match all of them. Each condition is a column,
an operator and a value:

| Operator | Matches |
| --- | --- |
| `=`, `≠`, `<`, `>`, `≤`, `≥` | A comparison with the value |
| `contains` | The value anywhere in the text. PostgreSQL ignores letter case, MySQL follows the column's collation, SQLite ignores the case of ASCII letters, and ClickHouse ignores letter case |
| `starts with` | Text that begins with the value |
| `in (a, b, …)` | Any of the values, separated by commas |
| `is NULL`, `is not NULL` | Whether there is a value at all |

For anything else, tick **Raw WHERE** and write the condition yourself:

```sql
id > 10 AND name LIKE 'A%'
```

<a class="shot" href="/assets/images/macos-filter.webp"><img src="/assets/images/macos-filter.webp" alt="The filter bar open above the grid, with one condition being written" width="2560" height="1600" loading="lazy"></a>

On MySQL, a raw WHERE reads `"..."` as a string, and names take backticks.
[ClickHouse](#clickhouse-tables) has no raw WHERE.

### Filter by a cell's value

Right-click a cell and pick **Filter by** to filter the table by what it
holds. The menu writes out the two conditions it can add: equal to the value
(`kind = print`) or not equal to it (`kind ≠ print`), and for a NULL
`is NULL` or `is not NULL`. From the keyboard,
:key[Mod+Shift+F]{omarchy="`gf`"} filters by the selected cell's value and
:key[Mod+Alt+F]{omarchy="`gF`"} leaves that value out.

The condition joins the ones you have set, and the filter bar opens with it,
so you can change it or remove it there. It takes the value as the database
holds it: a timestamp with its fraction, though the grid shows it to the
second. `≠` leaves out the rows that hold NULL as well.

Some cells cannot be filtered by, and the menu says why: one with a change
you have not saved, text that is empty or has spaces around it, a value over
256 KiB, JSON, and types the database cannot compare with text. SQLite's
`REAL` and MySQL's `FLOAT` columns, and BigQuery's `TIMESTAMP` outside 1698
to 2241, also refuse the values that would not be matched exactly. Use **Raw WHERE** for those.

## The row panel

Select a row and the panel on the right shows every one of its fields,
with long text and JSON documents laid out to read. :key[Mod+Shift+R]{omarchy="Ctrl+Shift+R"}
shows or hides it, and a connection opens with it as its window last
left it.

A very large value is shown up to 256 KiB. Copying it gives the whole
value.

Right-click a line of a JSON document for one part of it. **Copy value**
copies that part: a string without its quotes, a number as it is stored,
an object or an array as the database wrote it. **Copy path** copies an
expression that reads it, ready to paste into a query:
`image_data->'metadata'->>'filename'` on PostgreSQL,
`image_data->>'$.metadata.filename'` on MySQL and SQLite,
`image_data->>'/metadata/filename'` on a Files connection (DuckDB), and
`JSON_VALUE(image_data, '$.metadata.filename')` on MariaDB and BigQuery.
Until a MySQL connection's server has said whether it is MySQL or
MariaDB, the path is
`JSON_UNQUOTE(JSON_EXTRACT(image_data, '$.metadata.filename'))`, which both
read.
An object or an array reads as JSON (`->`, `JSON_QUERY`), a value as
text; on SQLite a number reads as a number, `true` and `false` as 1 and
0, and `null` as NULL. On PostgreSQL a text column that holds JSON is cast
to `jsonb` first.
The whole document's first and last lines offer only **Copy value**.
From the keyboard, press :key[Right]{omarchy="`l`"} on a JSON field to go into its tree, move to a line, and copy its value with :key[Mod+C]{omarchy="`yy`"} or its path with :key[Cmd+Alt+C]{win="Ctrl+Shift+C" omarchy="`yp`"}.
:look[In the macOS and Windows looks, Shift+F10 opens its menu.]{all}:look[:key[Shift+F10] opens its menu.]{mac win linux}

A foreign key has a link next to it that opens the row it points to.

Under a UUIDv7 or a ULID the panel says when it was made, as
[the grid](#the-data-grid) does under the pointer.

### What points at a row

Where foreign keys of other tables point at the table, a line at the foot
of the row panel says how many: **Referenced by 3 tables**. Open it, or press
:key[Mod+Alt+R]{omarchy="`gr`"}, for a line for each key, with the table, the
key's columns and the number of rows that point at the selected row. Choose a
line to open that table filtered to those rows. A key of the table to itself
is listed too, and a table of another schema is named with it.

Listing the keys asks the database for nothing. The rows are counted only
while the list is open, once the selection has rested on a row:

- A count stops at 1,000 rows and shows as **1,000+**.
- A count that takes longer than two seconds is cancelled and shows as
  **too slow to count**. PostgreSQL makes no index for a foreign key by
  itself, so this is what a large table without one comes to. The line still
  opens the rows.
- Counts wait for everything else. A page you ask for while one runs stops
  it, and it runs again afterwards. Moving to another row cancels it.
- A table you have no permission to read says **no permission**.

The first ten keys are listed and counted, and **Show all** lists the rest.
The list starts closed on every connection, production included, and the
counts are not kept in the history. It is there on PostgreSQL, MySQL,
MariaDB and SQLite. A new row, and a row that holds a NULL where a key
points, has nothing that points at it.

## Structure

Switch a table from **Rows** to **Structure** to read its columns, indexes
and foreign keys.

<a class="shot" href="/assets/images/macos-structure.webp"><img src="/assets/images/macos-structure.webp" alt="The Structure view of a table: its comment, the label for foreign keys, then its columns with their comments and its indexes" width="2560" height="1600" loading="lazy"></a>

On PostgreSQL and MySQL the view shows the comments written on the table
and its columns. The table's comment stands above everything else. Each
column's is in the **Comment** column, on one line: hold the pointer over
a comment that is cut to read all of it. SQLite keeps no comments, so its
tables have no Comment column. In a table's grid, hold the pointer over
a column's header to read its comment.

Above the columns, **Label for foreign keys** names the column that this
table's rows are read by in the list of a foreign key that points at it,
and says whether the app picked it (**Automatic**) or you did (**Set by
you**). The column itself is tagged **label**.
[Editing data](/editing-data/#the-label-column) says
what the label does.

:::look{mac win linux all}
- **Change…** (:key[Mod+L]) opens the chooser of columns.
- Click a column's line and press :key[Mod+Alt+L] to use that column, or
  right-click the line for **Use as label**. With the keyboard, :key[Tab] or :key[F6]
  comes to the columns, and :key[Up] and :key[Down] move between them.
- **Use Automatic** hands the pick back to the app.
:::

No cell is edited and nothing is written to the database, so this works on
a read-only connection. :look[The Omarchy look does the same with `gl` and the `:label` lines of [its Structure view](/keyboard-shortcuts/#the-structure-view).]{omarchy all}

## DDL

:look[Ctrl+Cmd+1, 2 and 3 show a table's rows, its structure and its DDL on macOS, and Alt+1, 2 and 3 on Windows.]{all}:look[:key[Ctrl+Cmd+1], :key[Ctrl+Cmd+2] and :key[Ctrl+Cmd+3] show a table's rows, its structure and its DDL.]{mac}:look[:key[Alt+1], :key[Alt+2] and :key[Alt+3] show a table's rows, its structure and its DDL.]{win linux}:look[`r`, `s` and `S` show a table's rows, its structure and its DDL, from any of them.]{omarchy}

**DDL**, the third view of a table, a view or a materialized view, shows
its definition as text you can select and copy but not change, in the SQL
editor's colours, with line numbers. Long lines do not wrap: scroll
sideways to read them. Each tab keeps the view it shows, and a tab the
window reopens comes back in it.

- On **PostgreSQL**, which has no `SHOW CREATE TABLE`, the text is built
  from the catalog in the order `pg_dump` writes it: the `CREATE TABLE`
  with its columns and constraints, then the indexes that back no
  constraint, the triggers (a disabled one followed by the `ALTER TABLE`
  that disables it) and the comments. Tables, types and functions are
  named with their schema, so the text runs whatever the search path. The
  owner, the grants, the row-level policies and the sequences the table
  owns are not included, as the footer says. Nor are an identity's
  sequence options (its start and step), a tablespace or a table's access
  method. Each table's foreign keys are in its own `CREATE TABLE`, so two
  tables that point at each other cannot be made from their texts as
  they are.
- On **MySQL** it is `SHOW CREATE TABLE` (or `SHOW CREATE VIEW`), then
  each trigger's `SHOW CREATE TRIGGER` under a `-- Triggers` line.
- On **SQLite** it is the text the file keeps for the table or view, then
  for its indexes and triggers. Indexes SQLite made by itself keep no
  text and are left out.

On MySQL and SQLite each statement is as the database returns it: the
view only ends one with `;` where it has none, and sets the statements
apart.

The definition is read once, the first time the view shows, and kept with
the tab: Reload:look[ (Cmd/Ctrl+R, or **Reload** over the text)]{all}:look[ (:key[Mod+R], or **Reload** over the text)]{mac win linux}:look[ (`R`)]{omarchy} reads it again,
with the rows and the structure, as Reload does in the other views.
Reading it only reads the catalog, and adds nothing to History. Where the
connection's user may not read it, the view shows the database's error
and **Try again**, never part of a text; Rows and Structure still work.

Over the text, **Table**, **Indexes**, **Triggers** and **Comments** go to
that part, with how many statements each holds; a part with nothing is not
listed, and the one at the top of the text is marked. A part near the end
cannot come to the top: its link stays marked until you scroll. **Copy**:look[ (Cmd/Ctrl+Shift+C)]{all}:look[ (:key[Mod+Shift+C])]{mac win linux}:look[ (`y`)]{omarchy} copies the selected text, or all of it
with nothing selected. **Open in SQL editor**:look[ (Alt+Enter, Option+Return on macOS)]{all}:look[ (:key[Option+Return])]{mac}:look[ (:key[Alt+Enter])]{win linux}:look[ (`e`)]{omarchy} puts
the text in a new SQL editor that runs nothing until you run it. It opens
read-only or not as Settings › Editor says for a new tab, and always
read-only on production or on a connection that cannot write. On
production, the table's name has the production badge beside it.

## Selecting

Each row has its number at the left of the grid.:look[ On macOS and Windows:]{all}

:::look{mac win linux all}
- Click a cell to select it. Drag over cells, Shift-click another cell,
  or hold :key[Shift] and press the arrows to select the cells between them.
  The footer says how many rows and columns they are.
- Click a row's number to select the row. Shift-click another number to
  select the rows between them, and :look[Cmd/Ctrl-click]{all}:look[Cmd-click]{mac}:look[Ctrl-click]{win linux} one to add it or take
  it out. :key[Shift+Space] selects the rows of the selected cells, and
  :key[Mod+A] every row loaded.
:::

:::look{omarchy all}
In the Omarchy look, `v` starts a selection of cells on the cursor's
cell, `Ctrl+V` a block, and `V` whole rows. The moves stretch it, the
status line says its mode (`-- VISUAL --`, `-- VISUAL BLOCK --`,
`-- VISUAL LINE --`) and its size, and :key[Esc] leaves it.
:::

A selection holds the rows loaded on the page. Filtering, sorting,
reloading and going to another page end it. A SQL result's rows are
selected the same way.

With two or more numbers selected, the footer also says their sum, their
average, the smallest and the largest. Decimals and big integers are added
exactly; only the average is rounded. :look[In the Omarchy look the status line says them while a visual selection is on.]{omarchy all}
:look[Click one of the numbers to copy it.]{mac win linux all}

- NULLs are skipped, as are text, dates and booleans. When some of the
  selected cells did not count, the footer says how many did: `3 of 4 cells`.
- A table's primary key and foreign keys are left out, as a sum of ids says
  nothing. A SQL result does not say which of its columns are keys, so there
  every numeric column counts.
- A change not yet saved counts as it now reads, and a row marked for
  deletion still counts.
- In a narrow window the largest goes first, then the smallest, the average
  and the sum.

## Copying

:look[On macOS and Windows, Cmd/Ctrl+C copies the selection with tabs between the values and a line for each row (the selected cell alone, without a selection), and Cmd/Ctrl+Shift+C its rows whole.]{all}:look[:key[Mod+C] copies the selection with tabs between the values and a line for each row (the selected cell alone, without a selection), and :key[Mod+Shift+C] its rows whole.]{mac win linux}
:look[In the Omarchy look `y` copies the selection, so `v` then `y` copies the cell, and `yy` copies the cursor's row.]{all}:look[`y` copies the selection, with tabs between the values and a line for each row, so `v` then `y` copies the cell, and `yy` copies the cursor's row.]{omarchy}
One cell alone is copied as it is: its tabs and line breaks
kept, a NULL as `NULL`, and a 16-byte value as the UUID the grid shows.
Anything more, rows or a range, is written with a tab, a line break, a
carriage return or a backslash inside a value as `\t`, `\n`, `\r` or
`\\`, a NULL left empty, and binary values in hex (`0x…`).

**Copy as** copies the selection in another format: CSV, TSV, JSON,
Markdown or SQL INSERT, or only the names of its columns, ready for a
`SELECT` list. Open it with :key[Mod+Alt+C]{omarchy="`gy`"} and
pick with one letter: `C`, `T`, `J`, `M`, `S` or `N`. A right-click on a
cell offers it too, as does **Copy row ▾** at the top of the row panel for
its row. With no range selected it copies the cursor's row. Values are
written as the database holds them, never as the grid formats them. A
change not yet saved is copied as it now reads, and SQL INSERT writes a
pending DEFAULT, or a new row's unset value, as a save would. SQL INSERT
writes into the table, or into `result` for a SQL result. The
toast says what was copied: "Copied 4 rows × 2 columns as Markdown".

The clipboard takes up to 10,000 rows and 20 MB. A larger selection is not
copied, and the toast says so. Copying records nothing in the history.

## Exporting

**Export…** writes a table, or a SQL editor's result, to a file or to
the clipboard: in the table's header:look[, in **File › Export…**,]{mac win all} or with :look[Cmd/Ctrl+Shift+E]{all}:look[:key[Mod+Shift+E]]{mac win linux}:look[`E`]{omarchy} on the table in front or the one selected in the
sidebar.:look[ In the Omarchy look press `E` on the rows or on a table in the sidebar, or type `:export`, or `:export json` to start in that format.]{all}:look[ Type `:export`, or `:export json` to start in that format.]{omarchy}

There are other ways in:

- **The sidebar:** right-click a table or view for **Open**,
  **Structure**, **DDL**, **Copy name** and **Export…**. **Import…** is
  there for later.
- **Quick open:** :look[`> Export reviews…` exports the table in front, and `> Export a table…` lists the connection's tables and views for you to pick one, which opens with the export over it.]{mac win linux all}
  :look[With]{mac win linux all}:look[with]{omarchy} a table or view picked in quick open, :key[Mod+Shift+E]{omarchy="Ctrl+E"}
  opens it with the export over it.:look[ **File › Export a Table…** is the same as the second row. It has no key of its own: give it one in **Settings › Keyboard**.]{mac win all}
- **The grid:** right-click a table's or a result's rows for **Export selection…**. It
  starts on the selected rows (on a single cell, its row). A block of
  cells starts on its own columns too, ticked under **Choose**, so the
  export holds just what you selected. With a range selected,
  :look[Cmd/Ctrl+Shift+E, `E`]{all}:look[:key[Mod+Shift+E]]{mac win linux}:look[`E`]{omarchy} and the header's **Export…** start the same way;
  with none they start on all the rows matching the filter.
- **Copy as:** when a table's selection is more than the clipboard takes,
  the toast offers **Export…**, which opens the export of that selection
  in the same format, to a file (Copy rows as TSV's, with every column).
  :look[In the Omarchy look the status line says `E export`, and the selection stays for `E`.]{omarchy all} A SQL result's copy offers the same.
- **The row panel:** **Copy row ▾** ends with **Export row…**:look[ (Cmd/Ctrl+Shift+E on the panel, `E` in the Omarchy look)]{all}:look[ (:key[Mod+Shift+E] on the panel)]{mac win linux}:look[ (`E`)]{omarchy}, which exports
  the panel's row alone, whatever else is selected.

The sheet asks for:

- **Format:** CSV, TSV, JSON, JSON Lines, SQL INSERT or Markdown, with the
  same options as Copy as. Each format keeps the options you last chose.
- **Rows:** the selected rows, the current page, all rows matching the
  filter (in the table's sort), or the whole table (in its key's order).
  The selected rows and the page are written as the grid loaded them. The
  others are read again from the database. **Count exactly** counts the
  rows matching a filter, which have no estimate.
- **Columns:** all of them, or **Choose** to leave some out and reorder
  them. :key[Space] includes or leaves out a column, :look[Alt+Up and Alt+Down move it (`K` and `J` in the Omarchy look), and in the macOS look a drag on its handle moves it too.]{all}:look[:key[Alt+Up] and :key[Alt+Down] move it, and a drag on its handle moves it too.]{mac win linux}:look[`K` and `J` move it.]{omarchy}
- **Destination:** a file, or the clipboard (up to 10,000 rows and 20 MB).

**Review SQL** shows the `SELECT` the export will run, before anything
runs. The export only reads: it runs on a read-only connection of its
own, so the table stays usable while it runs, and production and
read-only connections can export too. A change not yet saved is not
exported, and the sheet says so. Values are written as the database
holds them, and a value the grid cuts off at 256 KiB is written whole.

:look[In the macOS look the system's save panel names the file (on Linux, the desktop's).]{all}:look[The system's save panel names the file (on Linux, the desktop's).]{mac win}:look[The desktop's save panel names the file.]{linux}
:look[In the Omarchy look the sheet's **save to** line does: your downloads folder first, and a name you type without a folder goes there too. As you type, the line lists up to eight names of its folder that start with what you typed, folders first: :key[Ctrl+N] and :key[Ctrl+P] (or :key[Down] and :key[Up]) move in the list, :key[Enter] takes a name (a folder then lists its own), and :key[Esc] closes the list. Names starting with a dot are listed once you type the dot. :key[Ctrl+O] opens the desktop's save dialog instead; the name you choose there fills the line, and nothing is written until you press :key[Enter]. Changing the format changes the name's ending, and typing a known ending changes the format. `:w ~/Downloads/reviews.csv` writes the table straight away, in the format of its ending, with the filter and the sort, and `:w!` replaces a file of that name. `:w` alone still saves your changes to the database.]{omarchy all}

The file is written to a hidden temporary file beside it, then renamed
into place, so a cancel or a failure never leaves half a file under its
name. It is readable by your account only. While it runs the toast shows
how far it is (hide it with ×; the pill at the bottom right brings it
back), with **Cancel**:look[; the Omarchy status line shows it too, and `:export cancel` stops it]{omarchy all}. When it is done the toast offers :look[**Show in Finder** (**Show in folder** on Windows and Linux, `go` in the Omarchy look)]{all}:look[**Show in Finder**]{mac}:look[**Show in folder**]{win linux}:look[**Show in folder** (`go`)]{omarchy}. A failure stays until you dismiss it,
with what to do next: **Try again**, **Choose folder…** or **Review SQL**.
:look[In the Omarchy look `:export` does what the line offers: it tries again, shows the SQL after a timeout, or opens the float for another name, and :key[Esc] puts the line away.]{omarchy all}

Tabletist sets no time limit on an export, but the server's own still
applies: on PostgreSQL an export is one statement, so a
`statement_timeout` set for your role or database bounds the time until
the server has sent the last row. The server waits while the file is
written, so slow writing counts too, up to the last rows; writing them
out after that does not. An export it ends fails with **Review SQL**;
ask for a longer limit, or export fewer rows at a time.

Several exports can run at once, each on its own connection.
:look[In the macOS and Windows looks their toasts stack at the bottom, the newest last, each with its own **Cancel** and ×, and each hidden one is a pill of its own at the bottom right. Cmd/Ctrl+Shift+E and **File › Export…** always open the sheet for one more, and quick open finds **Cancel exporting reviews.csv** (**Cancel copying** for the clipboard) for each one running, once you type a word or `>`.]{all}:look[Their toasts stack at the bottom, the newest last, each with its own **Cancel** and ×, and each hidden one is a pill of its own at the bottom right. :key[Mod+Shift+E] and **File › Export…** always open the sheet for one more, and quick open finds **Cancel exporting reviews.csv** (**Cancel copying** for the clipboard) for each one running, once you type a word or `>`.]{mac win}:look[Their toasts stack at the bottom, the newest last, each with its own **Cancel** and ×, and each hidden one is a pill of its own at the bottom right. :key[Mod+Shift+E] always opens the sheet for one more, and quick open finds **Cancel exporting reviews.csv** (**Cancel copying** for the clipboard) for each one running, once you type a word or `>`.]{linux}
:look[The Omarchy status line names them all while two or more run (`2 exports · reviews.csv 58% · events.jsonl 4,000 rows · :export cancel`), and `:export cancel` then asks which: a digit, or :key[Ctrl+N] and :key[Ctrl+P] then :key[Enter], cancels the one picked, and :key[Esc] closes it. An end takes the line while it shows, the last to end first, and `go`, :key[Esc] and `:export` act on that one.]{omarchy all}

An export to the clipboard that turns out larger than the clipboard
takes offers **Export…** to a file instead:look[ (`:export` in the Omarchy look)]{all}:look[ (`:export`)]{omarchy}.

:look[In the macOS and Windows looks Cmd/Ctrl+Shift+' moves the keyboard to the newest export's toast (or to Copy as's offer): Tab and Shift+Tab go round every toast's buttons, top to bottom, Return or Space presses one, and Esc gives the keyboard back to where it was.]{all}:look[:key[Mod+Shift+'] moves the keyboard to the newest export's toast (or to Copy as's offer): :key[Tab] and :key[Shift+Tab] go round every toast's buttons, top to bottom, :key[Enter] or :key[Space] presses one, and :key[Esc] gives the keyboard back to where it was.]{mac win linux}

When an export to a file finishes while Tabletist is not the window in
front, it tells you: a desktop notification on Linux ("Exported 31,400
rows to reviews.csv", which mako shows on Omarchy), the Dock icon's
bounce on macOS, and the taskbar button's flash on Windows.

The history keeps the statement an export ran, as an **Export** entry,
never its rows. Exporting the loaded rows runs nothing, and records
nothing. :look[**File › Import…** is there for later and does nothing yet.]{mac win all}

### Exporting a SQL result

A [SQL editor's](/sql-editor/) result exports as a table
does: **Export…** at the right of the results bar (on Results and on
Messages), :look[Cmd/Ctrl+Shift+E, `E` on the result's rows or `:export` in the Omarchy look]{all}:look[:key[Mod+Shift+E]]{mac win linux}:look[`E` on the result's rows or `:export`]{omarchy}, **Export selection…** on the rows' right-click menu:look[, and `> Export result of Query 1…` in quick open, and **File › Export…** with the editor in front]{mac win all}:look[, and `> Export result of Query 1…` in quick open]{linux}. **Copy as** beside it opens
the [Copy as](#copying) menu on the cells you picked. The sheet is
**Export result**, and its file is named `query-1.csv` (for Query 1).

Its rows are:

- **Selected rows:** the cells or rows you selected, as loaded.
- **Rows already loaded:** the result as the editor shows it, up to its
  row limit ("limit reached" when the limit cut it). Nothing runs.
- **Run again without the limit:** the statement runs again as you wrote
  it, with no row limit and no timeout from **Settings › Editor**, on the
  export's own read-only connection, and every row it returns is
  streamed to the file. The rows are counted as they come. It is offered
  just where **Show all** is: for a result the limit cut, of a run that
  only read, while the editor still holds the statement as it ran.
  Otherwise it is greyed and says why ("this run changed data", "every
  row is loaded", or "the statement was edited since it ran"). A
  statement that writes is never run again, whatever it looks like: the
  export refuses it.

SQL INSERT writes into a table named `result`, with no `CREATE TABLE`
(there is no table to read one from). Nothing exports while the editor
runs, nor a result with no rows. :look[`:w ~/Downloads/query-1.csv` writes the rows already loaded, at once.]{omarchy all} Running it again is recorded in
the history as an **Export** of the editor ("Query 1"); exporting the
loaded or selected rows records nothing.

## ClickHouse tables

A [ClickHouse](/connections/#clickhouse) table is browsed like any other,
and never edited. These are the differences.

- **Order.** Rows come in the order of the columns the table's sorting key
  starts with, or of your sort. Neither is unique, so the footer always says
  **Order may change**: rows that are equal in it may move between pages, and
  a row may show twice or not at all.
- **Counts.** Nothing is counted until you click **Count**.
- **Columns.** `ALIAS` and `MATERIALIZED` columns are in **Structure** and
  not among the rows. Name them in the [SQL editor](/sql-editor/#sql-on-clickhouse)
  to read them.
- **Size.** A page takes up to 64 MiB of memory. A larger one is an error
  and not a part of the page: set fewer
  [rows per page](/settings-window/#rows-per-page), or name the columns you
  need in the SQL editor.

### ClickHouse filters

Every condition but **Raw WHERE** works. Conditions written in SQL are not
run on ClickHouse, as one could read a file of the server's or another
server.

A value goes to the server beside the statement and never in it. It has to
be one the column can hold: `300` for a `UInt8` or `2026-02-30` for a `Date`
is refused, where ClickHouse would quietly compare with another value.

| Column | Write the value as |
| --- | --- |
| Integers, `Decimal` | Digits, with no exponent |
| `Float32`, `Float64` | A number, with an exponent if you like, or `inf` |
| `Bool` | `true` or `false` |
| `Date`, `Date32` | `2026-01-31`, from 1900 to 2299 |
| `DateTime`, `DateTime64` | `2026-01-31 12:30:00.123456789`, in the column's time zone. The seconds and the fraction may be left out. From 1900 to 2299, or to 2261 with nine digits of a fraction |
| `UUID`, `IPv4`, `IPv6` | The whole value |
| `Array`, `Map`, `Tuple`, `JSON` and others | The text ClickHouse writes for it. `<`, `>`, `≤` and `≥` are refused |

An aggregate function's state (`AggregateFunction`) equals nothing you can
type. **Filter by** is greyed on one, and on JSON, an array, a map, a tuple,
an interval, a `NaN` and a `FixedString` that ends in zero bytes.

### ClickHouse values

Values are shown as the server holds them: integers and decimals of any
size with every digit. Bytes that are not text show as their size in the
grid, and are copied in hex.

- **Dates and times** are shown in the time zone their column names, or in
  the server's where it names none. The
  [Time zone for timestamptz](/settings-window/#time-zone-for-timestamptz)
  setting does not move them. ClickHouse writes no offset, so in the hour a
  clock change repeats, two different moments read the same.
- **Fractions** are kept to the nanosecond. The grid leaves them out unless
  [Timestamps](/settings-window/#timestamps) says full precision. The row
  panel, a copy and an export have all of it.
- **Intervals** are a number, with the unit in the column's type.

### ClickHouse exports

Copying works as [above](#copying). **Export…** writes only rows that are
already loaded: the page, the rows you selected, or a SQL result as it is
shown. The choices that would read the table again are greyed: "Not offered:
only rows already loaded are exported here". For more rows, raise the SQL
editor's **Limit** and export its result, up to 64 MiB.

## Next

[Edit a table's values](/editing-data/).
