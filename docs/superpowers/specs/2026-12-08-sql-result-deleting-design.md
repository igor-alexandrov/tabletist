# Deleting rows from a SQL editor's result

Date: 2026-12-08. Status: approved, not built. The tab's switch was
decided on 2026-12-08: Read-write only.

## Intent

A SQL editor's result is read-only. A user who finds rows with
`SELECT * FROM books WHERE price > 200` has to open `books`, filter it
again and delete there. This slice lets them mark the result's rows and
delete them, with the marking, Review SQL, production confirmation and
save a table's grid already has
(`2026-10-12-deleting-rows-design.md`, `2026-10-13-deleting-many-rows-design.md`).

Success: on PostgreSQL, MySQL (and MariaDB) and SQLite, a user on a
writable connection runs a `SELECT` from one table, marks rows, reads the
`DELETE` statements and what they take in other tables, saves, and sees
the rows leave the result; a result whose rows cannot be deleted safely
says why, in words that say what to change; and nothing in the app
deletes a row the result did not show.

Editing values in a result is a later slice. It reuses everything here
and adds the cell editors and the conflict check on changed values.

## Why deleting first

A delete needs only the row's key. The save locks the row by its key and
deletes it; it compares no other column, and a row already gone is
reported, not a conflict (`2026-10-12-deleting-rows-design.md`, "SQL").
So against editing values, deleting has:

- no cell editors, and no locks for computed, generated, binary or
  repeated columns;
- no question whether a value decodes the same in the result and in the
  save (only the key's values are sent, and the key types a save cannot
  match exactly are refused already);
- no conflict prompt about changed values;
- nothing to map back into the result after a save: the rows leave it.

## Why "it has a primary key" is not enough

The result must hold *that table's* key, read as it is. Each of these has
a table with a key and would delete other rows than the ones shown:

| Query | What a naive rule would delete |
|---|---|
| `SELECT author_id AS id, title FROM books` | books whose id equals an author's id |
| `SELECT a.id, b.title FROM books a JOIN books b ON b.id = a.sequel_id` | the row of `a` while the user reads `b` |
| `SELECT * FROM cheap_books` (a view) | rows found by the view's columns, which SQLite and MySQL report as the base table's |
| `SELECT id FROM books UNION SELECT id FROM archived_books` | `books` rows for the archived ids (SQLite reports the leftmost table for every row) |
| `SET search_path = tenant_42; SELECT * FROM orders` in a read-only run | `public.orders` rows: the `SET` is rolled back with the run, so the name now finds another table |

The first four are caught by reading the statement's text. The last is
not: the text names `orders`, and which `orders` it was depends on the
session as it stood during the run. So the table is taken from what the
database said about the result's columns, and the text decides the rest.

## Decisions

| Question | Decision |
|---|---|
| Engines | PostgreSQL, MySQL, MariaDB, SQLite. Every other `Driver` refuses in an arm of its own. |
| Who may delete | A writable connection, and only while the tab's switch is Read-write (decided 2026-12-08), see below. |
| Which results | The one the Results pane shows (the last statement of the run that returned rows), when it is one `SELECT` from one table, the table the database names for the key columns, and the result shows that table's whole key as plain columns. |
| Which runs | A read-only run, or a read-write run that committed. A read-write run that rolled back, committed in part or failed to commit can show rows that are not on the server. |
| The table | From the driver: the key columns' origin, which each engine reports with the result at no extra cost (PostgreSQL's needs one catalog read to name it). The text is not trusted to name it. |
| The key columns | From the text: each is a plain reference to the column, or comes from `*` / `t.*`, and its name is in the result once. |
| Saving | One `ChangeSet` with `deletes` only, through the save a table's grid uses. Each delete carries the values the result showed in every column read from the table (`RowDelete::expected`); the save compares them with the row it locks, and a row that no longer holds them refuses the save (decided 2026-12-09, see "The value check"). |
| Which runs, further | In a read-write run, the shown statement must be the run's last: a later statement can change what the keys on screen name. |
| After a save | Deleted rows leave the result. Rows the save found gone leave it too. Table tabs of that table load again when next shown. |
| Leaving with marked rows | A new run, closing the tab, switching it to Read-only, a reconnect: asked about as leaving a page with pending changes is. |
| Inserting, duplicating, editing values | Out of scope. |

Rejected: taking the table from the text alone (the `SET search_path`
case above, and a table of the same name in `temp` on SQLite); taking the
key columns from the driver's origins alone (SQLite reports a view's and
a `UNION`'s columns as a base table's, and no engine but MySQL tells two
uses of one table apart).

### The tab's switch

Decided on 2026-12-08: a result's rows are deleted only while the tab's effective
mode is Read-write. The toolbar's switch reads "Read-only transaction" on
a tab in Read-only; a delete from under it contradicts what the tab
shows. A production connection's tabs start Read-only
(`2026-10-05-sql-editor-writes-design.md`, "The tab's mode"), so there
the user switches first, then marks, then confirms the save as on a
table.

Rejected: following the connection alone, as a table's grid does. A
Read-only tab would then write.

## The value check

Decided on 2026-12-09, after reviews built, on real servers, results that
passed every check above and still showed keys naming other rows: a
MySQL stored function that makes a `TEMPORARY` table the run then reads
(the text names no temporary table, and the run's end drops it); and a
read-write run whose later statement changes the keys (`SELECT * FROM t;
UPDATE t SET id = ...`), or swaps the table (`RENAME TABLE`). Each check
closes what it was built for, and the run can still do something none of
them sees.

So the checks above only decide whether a result may be offered for
deleting, and the save decides each row: every `RowDelete` of a result
carries `expected`, the result's values for every column the database
said was read from the table (by its origin, not its name), and the save
compares them with the row it reads and locks by its key, as decoded
`Value`s (floats by their bits), the way it compares an edited row's
changed columns. A row that differs refuses the whole save with nothing
written, and says which rows: "N rows changed since the run. Run it
again to delete them." A row already gone is reported gone, as today.

The cost: a row someone changed since the run cannot be deleted from the
result until it is run again. A table's grid sends no `expected`, and
deletes as it does today.

With the value check, a MySQL temporary table a stored function makes is
not detected by its own check: a row read from it is refused by the save
unless it holds exactly what the table's row with that key holds, and
then deleting that row is what the user saw.

## Out of scope

- Editing values in a result (the next slice).
- Joins, `UNION` and other set operations, `WITH`, derived tables, table
  functions, views.
- Inserting and duplicating rows from a result.
- Results of BigQuery, Files (DuckDB) and Redis connections, and an
  agent's run.
- A temporary table (PostgreSQL `relpersistence = 't'`, SQLite `temp`,
  a MySQL or MariaDB `TEMPORARY` table) and an attached SQLite database:
  only `main` is written today.
- Results other than the one shown.

## When a result's rows can be deleted

One function decides, as `edit::Table::never` and `row_lock` do for a
table. The reasons for the whole result come first, in this order, so
every row says the same:

1. **Engine.** PostgreSQL, MySQL, MariaDB and SQLite go on; every other
   `Driver` arm: "Rows of this connection's results can't be deleted".
2. **Read-only connection:** the table's own "This connection opens
   read-only".
3. **Read-only tab:** "This editor runs
   read-only. Switch it to Read-write to delete rows from its result."
4. **The run did not keep what it read:** a `ScriptMode::Write` run whose
   `ScriptEnd` is not `Committed`: "This result came from a run that was
   rolled back, so it may show rows the database doesn't hold."
5. **Shape:** `sql::one_table` answers `None` (below): "Only rows of a
   SELECT from one table can be deleted."
6. **The table:** the columns the database gave a table do not all name
   one and the same table, or that table is not the one the `FROM` names
   (a view resolved to its base table): the same words as 5. A column
   with no table (an expression) does not count. A subquery's column
   that SQLite gives its own table refuses the result: safe, and rare.
7. **Loading:** "The table's structure is still loading" (the table's own).
8. **Not a table:** a view or a materialized view: "Views cannot be
   edited" (the table's own); a temporary table or one outside SQLite's
   `main`: "Rows of a temporary or attached table can't be deleted from a
   result". On MySQL and MariaDB the same words refuse every result of a
   run one of whose statements creates a temporary table (its words
   include `CREATE` and `TEMPORARY`, unquoted): a `TEMPORARY` table
   shadows a base table of the same name, its columns' definitions name
   it as they would the base table, and the run's end drops it (the
   session is reset), so the name would then find the base table and a
   delete would take its rows by keys read from the copy. A temporary
   table lives only in the run that made it. A stored function can
   make one too (`SELECT f()`), which the text does not show: the value
   check catches what that leaves.
9. **No key:** the table's own `NoKey` words.
10. **The key is not shown as it is:** "This result doesn't show
    {table}'s key ({columns}) as it is stored, so a row can't be targeted
    safely. Add it to the SELECT." The columns are listed with the
    locale's list separator.
11. **Key type** a save cannot match (MySQL `timestamp`, `bit`, `float`):
    the table's own `KeyType` words.
12. **A save is running:** the table's own `Saving` words.

Then each row, with the table's own reasons unchanged: a NULL in the key
(`KeyIsNull`), a SQLite key with U+FFFD (`KeyInexact`), and a row already
marked, which the same key restores.

### The statement's shape (`tabletist-db`)

Beside `sql::kind`:

    pub struct OneTable {
        /// As the text names it, with the quoting it was written with.
        pub schema: Option<Ident>,
        pub name: Ident,
        pub alias: Option<Ident>,
        /// The select list: `Wildcard` for `*` or `<table>.*`, `Column`
        /// for a plain reference (with its alias, if any), `Other` for
        /// every other item.
        pub items: Vec<Item>,
    }
    sql::one_table(dialect, statement) -> Option<OneTable>

It parses the shown statement's text with `sqlparser` in the connection's
dialect (as `agent.rs` already does) and answers `None` unless:

- the text is one statement, a query whose body is a plain `SELECT`: no
  `WITH`, no set operation, no `VALUES`, no `SELECT ... INTO`;
- its `FROM` is one item, a named table, with no join, no derived table,
  no table function, no `LATERAL`;
- a qualified reference in the select list (`b.id`, `b.*`) names that
  table or its alias.

Subqueries in `WHERE`, `HAVING` or the select list are allowed: they are
`Other` items, or no item at all.

The key test (reason 10) is then made against the table's structure and
the result's column names, as the driver returned them:

- each key column's name is the name of exactly one result column;
- and the select list has a `Wildcard`, or exactly one `Column` item
  referring to that key column with no alias or an alias equal to its
  name.

Together these leave no way for that one result column to be anything
but the stored key: an expression the engine names after a column (on
PostgreSQL `id::text` and `(SELECT id FROM t)` are both named `id`) is an
`Other` item, so either the key's own reference is also there and the
name appears twice, or it is not there and nothing makes the key. Names
are compared exactly as the structure and the driver spell them. MySQL
returns a column as the select list spells it, so `SELECT ID FROM books`
refuses; the open questions take that up.

### Where the table comes from (`tabletist-db`)

    pub enum TableOrigin {
        /// PostgreSQL: the `RowDescription`'s table OID.
        Oid(u32),
        /// MySQL, MariaDB, SQLite: as the database reported it.
        Named(ObjectRef),
    }

    StatementOutcome::Rows {
        columns: Vec<ColumnMeta>,
        rows: Vec<Vec<Value>>,
        truncated: bool,
        /// Each column's table, where the database says; as long as
        /// `columns`.
        tables: Vec<Option<TableOrigin>>,
    }

A field of the outcome and not of `ColumnMeta`: `ColumnMeta` is built by
hand in many places and goes into agents' answers
(`crates/tabletist-mcp/src/answer.rs`), which this changes nothing in.

- **PostgreSQL.** tokio-postgres 0.7.18's `Column::table_oid()`, from the
  prepare every statement of a run already makes (`pg/script.rs`,
  `run_statement` and the cursor flight). No round trip is added to a
  run.
- **MySQL and MariaDB.** The column definitions the result already
  carries: their `schema` and `org_table` bytes (mysql_common 0.37.3);
  `None` where `org_table` is empty, and where either is not UTF-8 (read
  with U+FFFD, it could name another table). They cannot tell a
  `TEMPORARY` table from the base table it shadows: reason 8 refuses a
  run that makes one.
- **SQLite.** rusqlite's `column_metadata` feature (one line in
  `crates/tabletist-db/Cargo.toml`, with its reason), which builds the
  bundled SQLite with `SQLITE_ENABLE_COLUMN_METADATA`. From
  `Statement::columns_with_metadata`: the database name and the table.
- **Every other driver** fills `None`.

The backend gains one request for a result's table:

    Command::DescribeResultTable { session, request, table: TableOrigin }
    Event::ResultTableDescribed { session, request, result: Result<(ObjectRef, ObjectKind, Structure)> }

On PostgreSQL it names the OID first (`pg_class` joined to
`pg_namespace`, with `relkind` and `relpersistence`; a relation that is
gone is an error), then describes it as a table tab's structure is read.
Elsewhere it describes the `ObjectRef` it was given. A temporary
PostgreSQL relation and a SQLite table outside `main` answer an error the
reducer turns into reason 8.

Reason 6's comparison with the `FROM`: the described table's name equals
the text's, compared as the dialect folds an unquoted name (PostgreSQL
lower case, MySQL and SQLite without case), and its schema equals the
text's where the text gives one.

## The core and the app

### The result's target

`SqlTab` gains:

    pub edits: Edits,
    pub target: Option<ResultTarget>,

    pub struct ResultTarget {
        /// What the text said (`sql::one_table`), kept for the checks
        /// that wait on the structure.
        pub shape: OneTable,
        pub request: Option<RequestId>,
        pub table: Fetch<(ObjectRef, ObjectKind, Structure)>,
        /// Why no row of the result can be deleted, once known.
        pub refused: Option<Lock>,
    }

When a run finishes, the reducer works out reasons 1 to 6 that need no
structure. With none, and the columns that have a table all naming one,
it sends `DescribeResultTable` for that table. When the answer comes,
reasons 6 to 11 are decided. A new run drops `edits` and `target` (after
asking, see "Leaving"); an answer for a target no longer there is
dropped.

### `edit::Table` over a result

`Table` holds `page: &RowPage`. A result's rows are inside its
`StatementOutcome`, so `Table` reads `columns: &[ColumnMeta]`,
`rows: &[Vec<Value>]` and `positions: Option<&Positions>` instead, which a
table's page and a result both lend without a copy.
`Table::of_result(workspace, sql_tab)` builds one with the target's
structure and kind, `added` empty and `refreshing` false. Its `key()`,
`row_lock`, `no_delete` and `sweep` then answer for a result unchanged,
after the result's own reasons. Reason 10 passing is what makes
`Table::key` (which finds a key column by its name, once) find the right
columns.

New `Lock` variants, worded in `cell_editor::lock_text` with the rest:

    Lock::ResultEngine, Lock::EditorReadOnly, Lock::RolledBack,
    Lock::NotOneTable, Lock::NotThisTable, Lock::KeyNotShown

### The reducers

`src/app/editing.rs` reaches the page it acts on as an `ObjectTab`. The
delete transitions (`mark`, `restore`, the sweep, discard, save, and the
answers to a save: written, gone rows, a failed delete) move to

    enum Edited<'a> { Table(&'a mut ObjectTab), Result(&'a mut SqlTab) }

one at a time, each keeping its table tests green and gaining a result
test. The value-editing transitions stay on `ObjectTab` until the next
slice. The views follow `2026-10-31-narrow-app-access.md`: the pending bar
and Review SQL take the `Edits` and the `edit::Table`, not `App` or an
`ObjectTab`.

### After a save

`Written`: the deleted rows are taken out of the result's rows, and the
cursor moves as on a table (to the next row, or the previous at the end).
Rows the save found gone are taken out too, and the line says so as on a
table. A failed delete (a foreign key that restricts, a trigger) keeps
every mark and shows the row's error as on a table, "Open rows" included.
Every table tab of the workspace showing that table loads again when next
shown. The save goes into the query history as a grid's save does.

The result's row count in the footer counts what is left; `truncated`
still says that more rows matched than the run kept.

### Leaving

A result with marked rows is asked about, with the table's "Leaving with
pending changes" question and answers, before: a run of the tab (Run, Run
all, Explain, a rerun from a card), closing the tab, switching it to
Read-only, a reconnect, and closing the
connection or the app.

## The interface

- **Grid.** `sql_results` draws a marked row as the table grid draws one
  (strike, tint, the gutter's mark), and the pending bar under the result
  as under a table: the count, Review SQL, Discard, Save, and the note
  line after a save that wrote nothing.
- **Header.** While the result's rows can be deleted, the Results header
  says where deletes go: "Deletes go to {table}" (qualified where the
  connection has schemas), in the secondary role. A refused result says
  nothing there: the reason is said when a delete is asked for.
- **Row panel.** A result row's panel gains the table's Delete in its
  footer (the other looks' button; Omarchy's `dd`). No Edit, no
  Duplicate.
- **Keys.** `DeleteRow`, `DeleteSelection` (Omarchy's `V` then `d`),
  `ReviewSql`, `CopyReviewSql`, `CloseReview`, `NextChange`,
  `SaveChanges`, `DiscardChanges`, `AskDiscard`, `DismissNote`,
  `NextError` and `PreviousError` hold in `Scope::Results` with the keys
  they have in `Scope::Grid`. Selecting rows (`SelectRows`,
  `SelectRowsOfCursor`, `SelectAllRows`) holds there already. The
  keymap's generated tests find a clash if there is one.
- **Refused.** A delete asked on a refused result puts the reason at the
  row, or in the Omarchy status line, until the selection moves, as a
  table that cannot be edited does.
- **Menu bar.** Save, Discard and Delete row act on a result as on a
  table (`src/menu.rs` shows the keymap's keys and changes none).

## Messages

New, each a whole phrase, through `assets/i18n/update.sh`:

- "Rows of this connection's results can't be deleted"
- "This editor runs read-only. Switch it to Read-write to delete rows from its result."
- "This result came from a run that was rolled back, so it may show rows the database doesn't hold."
- "Only rows of a SELECT from one table can be deleted."
- "Rows of a temporary or attached table can't be deleted from a result"
- "This result doesn't show {table}'s key ({columns}) as it is stored, so a row can't be targeted safely. Add it to the SELECT."
- "Deletes go to {table}"

## Tests

`tabletist-db`, unit: `sql::one_table` in every dialect on each shape it
takes and refuses (one table with and without alias and schema; `*`,
`t.*`, plain and aliased columns; join, self-join, `UNION`, `WITH`,
derived table, table function, `SELECT INTO`, a subquery in `WHERE` and
in the select list; text that does not parse).

`tabletist-db`, integration per driver (skipped without its server):
`tables` for `SELECT *`, an aliased column, an expression, a join and a
view; on SQLite that a view's column reports its base table and a `UNION`
its leftmost (why the text is checked); on PostgreSQL that `SET
search_path` then `SELECT` in one read-only run reports the OID of the
table it read. `DescribeResultTable` for a table, a view, a temporary
table, and a PostgreSQL OID dropped since.

Headless (`src/testing.rs`, the Bookshop fixtures, the backend's `sent`):

- `SELECT * FROM books WHERE ...`: mark two rows, save; the `ChangeSet`
  sent names `books` and the two keys and nothing else; the rows leave
  the result; a `books` tab loads again when shown.
- Every whole-result reason, in its order, each with its words: a
  read-only connection; a Read-only tab; a
  rolled-back read-write run; a join; a `UNION`; a `WITH`; a view; an
  origin in another table than the `FROM`; a temporary table; a MySQL
  run of `CREATE TEMPORARY TABLE users ...; SELECT * FROM users`; a table
  without a key; `SELECT author_id AS id`; `SELECT id::text`;
  `SELECT id, (SELECT id FROM authors LIMIT 1)`; a key column left out; a
  structure still loading; a save running.
- A row with a NULL key cannot be marked; the same key restores a marked
  row.
- A new run with marked rows asks; Cancel keeps the marks and the result.
  Closing the tab asks.
- A delete a foreign key restricts keeps the marks and shows the error.
- Production: the save is shown and confirmed as a table's, with the
  cascade lines.

## Website

`docs/src/content/docs/editing-data.md`, "Delete a row": a part on a SQL
result's rows (which results, the header's line, the reasons).
`sql-editor.md` links to it from the results; `keyboard-shortcuts.md`
says the delete, save and review keys hold on a result. A picture of a
result with marked rows in every look (`docs/scripts/pictures.sh`, a new
scene in `src/shots/mock/website.rs`), seen by Igor before a push.

## Slices

Each its own plan and pull request, each passing every check:

1. `tabletist-db`: `StatementOutcome::Rows::tables` for every driver,
   `sql::one_table`, `DescribeResultTable` in the backend, their tests.
   Nothing visible.
2. The app: `ResultTarget`, `Table` over slices, the new locks, `Edited`
   for the delete transitions, the interface, the keys, the website.

## Open questions

- MySQL spells a result column as the select list does, so
  `SELECT ID FROM books` refuses (its `ID` is not the structure's `id`).
  Folding names by the dialect's rule in the key test would take it; the
  refusal is safe, so this waits for someone to meet it.
- Should Review SQL say the rows came from a result ("3 rows of the
  result of Query 2")? The table's review names the table only.
