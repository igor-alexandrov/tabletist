# Rows that point at the selected row: design

A foreign key can be followed forward from the grid and the row panel. This
is the way back: the row panel lists the foreign keys that point at the
selected row, with how many rows hold it through each ("book_reviews 12"),
and choosing one opens that table filtered to those rows.

## What exists and is used as it is

- `Structure::referenced_by`: the keys of any table that point at a table,
  read with its structure. Nothing more is asked of the catalog.
- `edit::pointing_at`: the filters that find the rows that hold a row
  through a key, which a delete's counts are made of.
- `Action::OpenFiltered`: the open table, and the question where it holds
  unsaved changes.

## The section

- It stands between the panel's fields and its footer and does not scroll
  with the fields. At the end of a long row's fields it would count rows
  nobody sees.
- Closed, it is one line: "Referenced by 3 tables". It is closed on a new
  connection, and stays as it was left for every table of the connection
  while the window's tab is open. It is not written to disk.
- Open, it has a line for each key: the table, the key's columns and the
  count. A table of another schema is named with it. Columns are always
  named, so that two keys of one table, and a key of a table to itself, read
  apart. It takes at most two fifths of the panel and scrolls inside.
- More than 10 keys: the first 10, and "Show all 23". Only listed keys are
  counted.
- No section: where no key points at the table, on a new row, on a SQL
  result's row, and where the row holds a NULL in every column pointed at. A
  key whose own columns are NULL in the row has no line: nothing can point
  there.

## When it counts

Listing costs nothing. Counting costs a statement for each key, so:

- Nothing is counted while the section is closed.
- A row is counted once it has been selected for 300 ms. Rows passed over
  send nothing. Leaving a row cancels what is still out for it.
- A count stops at 1,001 rows (`SELECT count(*) FROM (SELECT 1 ... LIMIT
  1001)`) and is shown as "1,000+".
- A count runs for at most 2 seconds, then is cancelled and shown as "too
  slow to count". Its line still opens the rows. PostgreSQL does not index a
  foreign key by itself, so this is where a large table without one ends.
- A count gives way. A session runs one statement at a time, so counts are
  a new backend command (`CountUpTo`) that runs only while nothing else
  waits for the session. When something arrives while one runs, the count has
  what is left of the session's grace (about what a cancel costs there, see
  `Running::grace`) and is then cancelled, and runs again once the session is
  free. A count through an index is over long before that.

**Production** is no exception. Nothing runs there until the section is
opened on that connection, and then each read is read-only, bounded and gives
way to everything else.

**History** does not hold these reads: they are the app's own, as a delete's
counts and the lookups are.

## Keys

| | macOS | Windows, Linux (Classic) | Omarchy |
|---|---|---|---|
| Show what points at the row | Option+Cmd+R | Ctrl+Alt+R | `gr` |

From the rows or a field of the panel. It shows the panel if it is hidden,
opens the section and puts the keyboard on its first line. The arrows move
between the lines (`j` and `k` too in the Omarchy look), Enter opens one, Esc
gives the keyboard back to the rows.
With nothing to show it says why.

## The cases

- **Several columns**: one condition for each column.
- **A unique column that is not the primary key**: the condition takes the
  column the key points at.
- **A table that points at itself**: a line like any other. It opens in the
  table's own tab.
- **Partitions (PostgreSQL)**: a key of a partitioned table is listed once,
  on the parent. A partition of a table that is pointed at lists the parent's
  keys as its own: the read of `referenced_by` left them out and is changed.
- **Pending changes**: counted by what the database holds, not by what is
  pending. A row marked for deletion keeps its section. A save counts again.
- **A value the filter bar cannot hold** (empty text, text with spaces at its
  ends): counted, but not opened. The line says why when chosen.
- **A table the user may not read**: "no permission" in the count's place.
  Any other failure is "not counted", with the database's words on hover.

## Engines

| | |
|---|---|
| PostgreSQL, MySQL, MariaDB, SQLite | yes |
| DuckDB files | no: the app reads no foreign keys from them, forward either |
| BigQuery | no: its keys are not enforced, and a count is billed by what it scans |
| Redis | no tables |

`references::listed` says so by `Dialect`, naming each.
