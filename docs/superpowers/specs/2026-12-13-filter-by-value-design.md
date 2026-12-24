# Filter by a cell's value

Filtering a table by a value on screen means opening the filter bar,
choosing the column and typing the value again. This adds it to the grid's
right-click menu and gives it keys: the cell's condition goes into the
filter bar and is applied, and is changed and removed there like one that
was typed.

## What it offers

Two rows at the end of the menu of a table's grid, after a rule. Each reads
as the condition it adds, with a long value shortened:

| The cell holds | The rows | The conditions |
|---|---|---|
| a value | `Filter by kind = print`, `Filter by kind ≠ print` | `=`, `≠` |
| NULL | `Filter by kind is NULL`, `Filter by kind is not NULL` | `is NULL`, `is not NULL` |

They are of the cell under the pointer, also when it stands in a larger
selection. A click on a row's number is on no cell, so its menu has
neither. `≠` is the filter bar's: it leaves out the rows that hold NULL.

A SQL result has no filter bar and no table behind it: its menu stays as
it is, and the keys do nothing there.

## Keys

| | `=` or `is NULL` | `≠` or `is not NULL` |
|---|---|---|
| macOS | ⇧⌘F | ⌥⌘F |
| Windows, Linux (Classic) | Ctrl+Shift+F | Ctrl+Alt+F |
| Omarchy | `gf` | `gF` |

They act on the cursor's cell and hold in a table's rows alone. ⇧⌘F formats
SQL in the SQL editor, which is another scope, beside ⌘F's filter bar here.
In Omarchy they are of the `g` family that acts on the cell (`gd`, `gy`),
with the capital for the other way, as `o` and `O`. A visual selection
holds them back, as it does what acts on one cell. Where the value cannot
be filtered by, the key says why in a toast.

## Into the filter bar

- The condition is added to those set, which are combined with AND. One
  that is there already, the same column, operator and value, is not added
  twice, and where the table is filtered so already nothing is read again.
- Rows of the bar without a value describe no condition, and go: the bar
  opens with one.
- An open bar is applied as it reads, as its Apply does. A closed one is
  put back to what the table is filtered by first, so a condition typed and
  never applied is not applied unseen (as removing a chip does).
- Raw WHERE is no mode of its own: it is combined with the conditions. It
  stays as it is, and the new condition joins it.
- The bar opens, in every look: the Omarchy look has no chips, so nothing
  else shows the condition there. The keyboard stays with the rows.

## Pending edits

- A cell with a change not yet saved is refused: the server holds another
  value than the one on screen. So is a cell of a row not saved yet.
- With changes elsewhere in the table, the question that filtering asks
  comes first (Save, Discard, Cancel), and the condition is added once it is
  answered. The action carries the condition, not the cell, so a page read
  again in between cannot change what it means.

## Values that cannot be compared

The condition takes the value the database sent, in full, never the text
the grid shows: a timestamp has its fraction, a number no grouping. The rows
stay in the menu, disabled, with the reason, where the bar's text would not
match the row it came from:

| Refused | Where | Why |
|---|---|---|
| empty text, or only spaces | everywhere | the filter bar reads an empty value as no condition |
| text with spaces or line breaks at either end | everywhere, but for the padding of PostgreSQL's `char(n)`, which its `=` ignores | the bar trims a value |
| over 256 KiB (`MAX_EDIT_BYTES`), hex included | everywhere | the bar's field is laid out every frame. The grid's own values are not cut |
| text with U+FFFD | everywhere | it may stand for bytes that are not UTF-8 |
| JSON | everywhere | PostgreSQL's `json` and BigQuery's have no `=`, MySQL's never equals a string |
| binary in a column that is not of a binary type, `bit`, spatial values | MySQL, SQLite | the bar reads `0x` hex as bytes in a binary column alone |
| `xml` and the geometric types | PostgreSQL | no `=`, or one that compares areas |
| lists, structs, maps, unions, intervals | DuckDB, BigQuery | the text shown is not one they read back |
| a number in a column with no declared type, or `BLOB` or `ANY` | SQLite | the bar's value is text, which equals no number without the column's affinity |
| a `FLOAT` that a double does not hold as it reads (`0.1`) | MySQL | `f = '0.1'` compares doubles. `1.5` is offered |
| more than 15 significant digits | SQLite `REAL` | SQLite promises to read back 15 |
| infinity, NaN | SQLite, BigQuery's NaN | equal to nothing there |
| a `TIMESTAMP` with a fraction, before 1698 or after 2241 | BigQuery | the API sends seconds as a float, which tells microseconds apart only from October 1697 to March 2242: outside the whole years between, the last digit shown may be another |

Binary values are offered: `=`, `≠` and `in` read a UUID and `0x` hex as the
bytes they stand for (`bytes_from_text`). PostgreSQL's arrays, enums, ranges
and `real` are too: their text reads back as the same value. MySQL's
`DECIMAL` and `BIGINT` compare exactly with text, past a double's digits.

`cell_filter/tests.rs` filters a table with a column of each type by every
value it offers, on SQLite and DuckDB, and on PostgreSQL and MySQL where a
server is set: `=` finds the cell's row and `≠` does not. BigQuery has no
server to test on, and its rules follow the query builder's.

NULL is offered for a column of any type.

## Where it lives

- `crates/tabletist-core/src/cell_filter.rs`: what a cell offers (`offer`)
  and why not (`Unfit`), matched by `Dialect` with every variant named.
- `model.rs`: `Action::FilterByValue { tab, object_tab, condition }`, and
  `ObjectTab::filtered_by`, the bar with the condition in it.
- `app.rs` applies it; `app/editing.rs` guards it, and
  `ui/write_prompts.rs` words the question as any filter's.
- `ui/copy_as.rs` draws the rows; `ui/grid.rs` says which cell the menu is
  of; `ui/keys.rs` reads the keys, which `keymap.rs` holds.

## Left out

- Filtering by several selected values (`in`). `in` splits on commas, so a
  text with one could not be written.
- The row panel's fields: the same cell is in the grid.
- Quick open's list of commands: it is about the window and the tab.
