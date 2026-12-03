# Copy one part of a JSON value, or its path (#370)

From user feedback: "From a jsonb value, I cannot copy only a property value."
Let the row panel's JSON tree copy one property or item, and the expression
that reads it.

This is run 1 of two, a PR each: the right-click menu. Run 2 (the keyboard)
gets its own spec.

## What exists

- The row panel draws a JSON or JSONB value (and a text value that holds an
  object or an array) as a tree that folds (`src/ui/json_view.rs`). Each line
  is a selectable label; an object or array line has a fold toggle in its
  indent. The tree keeps strings as JSON literals cut at 2,000 characters,
  with hidden characters written out (`<U+202E>`), and numbers as serde
  formats them (`1e+300`), so it cannot give a part of the value back by
  itself.
- Copying the field gives the whole value. Nothing copies one part of it.
- Each node already has an accessible name that is a path from the column,
  `image_data.metadata.tags[0]` (`Slot::name`).
- `menu::context` opens a menu at the pointer on a secondary click (the
  grid's cell menu uses it). `toast::say` shows a toast; the terminal look
  says it in its status line. `Dialect::ident` writes a name bare when that
  is safe and quoted otherwise.
- The UI knows a MySQL connection is MariaDB from `workspace.server_version`
  (a version string holding "MariaDB"), loaded once the connection is open.
- `serde_json`'s `raw_value` feature is already on in the workspace
  (`tabletist-core`); the app's own dependency does not name it.

## The design canvas

The canvas drew the tree (Main, MacDark, Omarchy, MacValues) but no menu on
it. Added for this design (2026-11-28, Table and editing page, section "Copy
part of a JSON value"):

- **macOS – Copy part of a JSON value (#370)** (`MacJsonCopy`): the menu on a
  value line and on an object line (the line tinted), the whole document's
  menu with Copy value alone, the two toasts, the Copy path table by engine,
  and a dark crop.
- **Omarchy – Copy part of a JSON value (#370)** (`OmarchyJsonCopy`): the same
  menus as the terminal look's picker (`▌` on the row under the pointer, lower
  case), the status-line messages, and the table.

## The design

### The menu

- A secondary click on a line of the tree opens a menu at the pointer
  (`menu::context`), in both looks: **Copy value**, **Copy path**. Written
  through `look.label`, so the terminal look says `copy value`, `copy path`.
- A line belongs to one node: a value's line, an object's or array's first
  line, and its closing `}` or `]` line (which belongs to the container).
  A folded container is one line.
- The root (the whole document) offers **Copy value** alone: its path would
  be the column itself.
- While a node's menu is open its line keeps the hover tint
  (`palette.surface_hover` on macOS and Windows, `accent_soft` in the
  terminal look), so it is plain which node the menu is for. Two lines of a
  container (first and closing) are both tinted.
- The tree's labels stay selectable: a drag still selects text, and the
  look's copy key still copies a text selection.
- No key hints in the menu in this run (run 2 adds the keys).

### Copy value

Read from the value's stored text, not from the tree:

- A string: its text, without quotes, escapes undone, hidden characters as
  they are, a string past 2,000 characters whole.
- A number: as the stored text writes it (`1e300`, `1.50`).
- `true`, `false`, `null`: those words.
- An object or array: its exact slice of the stored text, key order and
  spacing kept (PostgreSQL's jsonb writes `{"a": 1, "b": [1, 2]}`).

A node is found by its place in the document (the third key, then the
second item), never by its key, so a `json` value that repeats a key copies
the one the line shows.

### Copy path

An expression with the column, ready to paste into a query. For a node at
`metadata → filename`, a value (string, number, boolean, null) and an object
or array:

| Engine | A value | An object or array |
| --- | --- | --- |
| PostgreSQL, DuckDB | `image_data->'metadata'->>'filename'` | `image_data->'metadata'` |
| MySQL, SQLite | `image_data->>'$.metadata.filename'` | `image_data->'$.metadata'` |
| MariaDB | `JSON_VALUE(image_data, '$.metadata.filename')` | `JSON_QUERY(image_data, '$.metadata')` |
| BigQuery | `JSON_VALUE(image_data, '$.metadata.filename')` | `JSON_QUERY(image_data, '$.metadata')` |

- The column is written by `Dialect::ident` (bare when safe, quoted
  otherwise): `"Image Data"->'metadata'`, `` `order`->>'$.id' ``.
- An array item: `->0` in an arrow chain, `[0]` in a `$` path.
- A key in an arrow chain is a SQL string literal (`'it''s'`). In a `$` path
  a key that is a plain word (`[A-Za-z_][A-Za-z0-9_]*`) is written bare
  (`$.metadata`), any other is quoted with `"` and `\` escaped
  (`$."cover art"`, `$."a\"b"`); then the whole path is a SQL string
  literal, its `'` doubled.
- A text column that holds JSON (`ValueKind::Text`) on PostgreSQL is cast
  first: `notes::jsonb->'tags'->>0`. The other engines read JSON from text
  as it is.
- MySQL or MariaDB is told apart by the server version. While it is not
  known the MySQL form is written.
- A SQL result's column may be an alias, not a column of a table; its
  expression is written all the same, with that name.

### What it says

The toast the other copies use, naming the node by its path from the column:
"Copied image_data.metadata.filename" and "Copied the path to
image_data.metadata.filename". The terminal look writes them through
`look.label` (`copied …`), in its status line for 4 s.

### Code

- `json_view::Doc` keeps the document's text (`source`), so a copy is made
  from it when asked and never every frame.
- `View` carries each node's steps (index, and key for an object member) as
  it draws; a secondary click on a line's label opens the menu for that
  node.
- A new `src/ui/json_copy.rs`, pure and unit-tested:
  - `value(source: &str, steps: &[Step]) -> Option<String>`: walks the text
    with `serde_json::value::RawValue` (by index, so a repeated key is kept
    apart) and gives the part as Copy value says.
  - `path(engine: Engine, column: &str, text_column: bool, steps: &[Step],
    container: bool) -> String`: the expression. `Engine` is the dialect,
    with MariaDB apart from MySQL.
- `json_view::show` takes what the path needs (the engine, whether the
  column is a text column) and does the copy and the toast itself
  (`ctx.copy_text`, `toast::say`). `row_panel` passes them in from the
  connection's dialect, its server version and the column's `ValueKind`.
- The app's `serde_json` dependency names `raw_value`.

### Tests

- `json_copy` unit tests: Copy value of a nested string, a number as
  written, `true`/`null`, an object and an array as their exact text, a
  string past 2,000 characters whole, hidden characters kept, a repeated key
  taken by place. Copy path for every engine, a value and an object, an
  array item, a key that needs quoting in each form, a quote in a key, a
  column that needs quoting, the PostgreSQL text cast, and MySQL against
  MariaDB.
- A headless row-panel test: open a row with a JSON value, right-click a
  nested value's line, pick Copy value, and read the clipboard and the toast;
  the same for Copy path on an object line; the root's menu has Copy value
  alone. In both looks.

### Docs and translations

- `docs/_guide/browsing-data.md`, The row panel: right-click a line of a
  JSON value to copy that part, or its path as an expression for the
  engine.
- The new words go into the Russian and pt-BR catalogues as the other
  strings do.

## Run 2, the keyboard (outline, its own spec)

The tree's lines take focus. On macOS and Windows, Up and Down move between
lines, Left and Right fold, the copy key copies the value, a key copies the
path, and the menu key (and Shift+F10) opens the menu. In the Omarchy look,
a key enters the tree from its field, `j`/`k` move, a yank copies the value
and another the path, Esc goes back to the field. Its keys are designed on
the canvas first.

## Decisions

- Copy path gives an expression with the column, ready to paste into a query:
  PostgreSQL and DuckDB `"image_data"->'metadata'->>'filename'`, MySQL and
  SQLite `image_data->>'$.metadata.filename'`, MariaDB and BigQuery
  `JSON_VALUE(image_data, '$.metadata.filename')`. An object or array ends in
  `->` (JSON), not `->>` (text). (Igor, 2026-11-28: paste-ready beats a bare
  path.)
- Copy value of an object or array gives that part as the database wrote it:
  its exact text in the stored value, key order and spacing kept. (Igor,
  2026-11-28.)
- Two runs, a PR each: run 1 the right-click menu, both looks, all engines;
  run 2 the keyboard (lines that take focus, copy keys, a key for the menu).
  (Igor, 2026-11-28.)
- The design above, as presented: the root offers Copy value alone, the line
  stays tinted while its menu is open, the value comes from the stored text,
  the toast names the node by its path, MariaDB is told from the server
  version, and a PostgreSQL text column is cast to jsonb. (Igor, 2026-11-28:
  "Looks right".)
