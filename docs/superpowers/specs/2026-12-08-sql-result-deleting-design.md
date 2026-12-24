# Deleting rows from a SQL editor's result

Date: 2026-12-08. Status: slice 1 (`tabletist-db` and the backend) built
on 2026-12-09; slice 2 (the app) not built. The tab's switch was decided
on 2026-12-08: Read-write only. The value check was decided on
2026-12-09.

## Intent

A SQL editor's result is read-only. A user who finds rows with
`SELECT * FROM books WHERE price > 200` has to open `books`, filter it
again and delete there. This lets them mark the result's rows and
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

A delete finds its row by the key and locks it. A result's delete also
compares the row with what the result showed (see "The value check"),
but a row that no longer holds it refuses the whole save: there is
nothing to answer value by value. So against editing values, deleting
has:

- no cell editors, and no locks for computed, generated, binary or
  repeated columns;
- no conflict prompt about changed values;
- nothing to map back into the result after a save: the rows leave it.

What editing will reuse is here: the result's table and key, and that a
value reads the same in the run and in the save, which the value check
already needs for every column a result shows.

## Why "it has a primary key" is not enough

The result must hold *that table's* key, read from the key's own
columns, in rows the table holds. Each of these has a table with a key
and would delete other rows than the ones shown. The last column names
the check that refuses it ("When a result's rows can be deleted").

| Query | What a naive rule would delete | Refused by |
|---|---|---|
| `SELECT author_id AS id, title FROM books` | books whose id equals an author's id | `KeyNotShown`: the text shows no plain `id`, and the origin is `author_id` |
| `SELECT a.id, b.title FROM books a JOIN books b ON b.id = a.sequel_id` | the row of `a` while the user reads `b` | `NotOneTable` (the text) |
| `SELECT * FROM cheap_books` (a view) | rows found by the view's columns, which SQLite and MySQL report as the base table's | `NotThisTable`: the origin names another table than the text |
| `SELECT id FROM books UNION SELECT id FROM archived_books` | `books` rows for the archived ids (SQLite reports the leftmost table for every row) | `NotOneTable` (the text) |
| `SET search_path = tenant_42; SELECT * FROM orders` in a read-only run | `public.orders` rows: the `SET` is rolled back with the run, so the name now finds another table | the table is the origin's OID, never the text's name |
| `SELECT * FROM (SELECT author_id AS id FROM books) b`, or the same through `WITH`, on MySQL or MariaDB | books by authors' ids: both report a derived table's or a CTE's column by its alias, under the base table | `NotOneTable` (the text) |
| `SELECT *, author_id AS id FROM inv` on MySQL, where `inv.id` is `INVISIBLE` | rows whose id is the shown `author_id`: `*` leaves `id` out, so the text shows one `id` | `KeyNotShown`: that `id`'s origin is `author_id` |
| `SELECT * FROM books` on SQLite after an earlier run made `CREATE TEMP VIEW books AS SELECT author_id AS id, title FROM main.books` | as the first row: SQLite reports the view's columns as `main.books`'s, and a `temp` object outlives the run that made it | `NotOneTable`: no origin while a `temp` object shadows the name (`result_table` sets such a table `Apart` too) |
| `SELECT * FROM Users` on MySQL with `lower_case_table_names=0`, `Users` a view over `users` | as the first row, through the view's renamed columns | `NotThisTable`: MySQL's table names are compared exactly |
| `SELECT * FROM users` in database `other`, where `other.users` is a `TEMPTABLE` view over `base.users` | `base.users` rows by the view's columns, which MySQL reports under `base.users` | `NotThisTable`: a table named without a database must be in the session's (MariaDB gives no schema, so no origin) |
| `SELECT id, count(*) FROM books` on SQLite or MariaDB | one row standing for the whole table, its `id` any row's | `NotOneTable`: an aggregate without `GROUP BY` |
| `SELECT mk(); SELECT id FROM users WHERE title = 'spam'` in a MySQL write run, `mk()` making a `TEMPORARY` table `users` | base rows by keys read from the copy, which the `WHERE` never chose | `WriteRun` |
| `SELECT * FROM t; UPDATE t SET id = id + 1` in a write run | the rows that now hold the shown keys | `NotLast` |

The text tells joins, set operations, derived tables and aggregates. It
cannot tell which table a name found (`search_path`, a `temp` object) or
what a column was read from (an invisible column, a view's renamed one).
So the table and each key column are taken from what the database said
about the result (its origins), the text decides the shape and how the
key reaches the result, and the two must agree. The last two rows passed
every check of their time on real servers before their own checks were
added; a run can still do what no check sees, so the save compares each
row with what the result showed (see "The value check").

## Decisions

| Question | Decision |
|---|---|
| Engines | PostgreSQL, MySQL, MariaDB, SQLite. Every other `Driver` refuses in an arm of its own. |
| Who may delete | A writable connection, and only while the tab's switch is Read-write (decided 2026-12-08), see below. |
| Which results | The one the Results pane shows (the last statement of the run that returned rows), when it is one `SELECT` from one table with no aggregate, every column with an origin names one and the same table, that table is the one the `FROM` names, and the result shows the table's whole key as plain columns, each read from the key column itself. |
| Which runs | A read-only run. On PostgreSQL and SQLite also a read-write run that committed whole and whose shown statement is its last. On MySQL and MariaDB no read-write run (see "Write runs on MySQL and MariaDB"). Never a run with a statement that makes a temporary table or view. |
| The table | From the driver: each result column's origin, its table and its column, which each engine reports with the result at no extra round trip. `Connection::result_table` names it (PostgreSQL's OID by one catalog read), on the run's own session. The text is not trusted to name it. |
| The key columns | From the text and from the driver, both: the text shows each as a plain reference to the column, or through `*` / `t.*`, under its own name, once (`key_shown`); and the driver says that result column was read from that very column of that very table (`key_read`). |
| Asked on | The session the run went to, while the tab is still on it and on the same connection and database (see "The run's own session"). |
| Saving | One `ChangeSet` with `deletes` only, through the save a table's grid uses. Each delete carries `expected`, the values the result showed in every column the database said was read from the table; the save compares them with the row it locks, and a row that no longer holds them refuses the save (decided 2026-12-09, see "The value check"). |
| After a save | Deleted rows leave the result. Rows the save found gone leave it too. Table tabs of that table load again when next shown. |
| Leaving with marked rows | A new run, closing the tab, switching it to Read-only, a reconnect: asked about as leaving a page with pending changes is. |
| Inserting, duplicating, editing values | Out of scope. |

Rejected: taking the table from the text alone (the `SET search_path`
case above, and a table of the same name in `temp` on SQLite); taking the
key columns from the driver's origins alone (SQLite reports a view's and
a `UNION`'s columns as a base table's, MySQL and MariaDB a derived
table's by its alias, and no engine but MySQL tells two uses of one table
apart); taking them from the text alone (a MySQL `INVISIBLE` key, a
SQLite `temp` view's renamed columns).

### The tab's switch

Decided on 2026-12-08: a result's rows are deleted only while the tab's
effective mode is Read-write. The toolbar's switch reads "Read-only
transaction" on a tab in Read-only; a delete from under it contradicts
what the tab shows. A production connection's tabs start Read-only
(`2026-10-05-sql-editor-writes-design.md`, "The tab's mode"), so there
the user switches first, then marks, then confirms the save as on a
table.

Rejected: following the connection alone, as a table's grid does. A
Read-only tab would then write.

### Write runs on MySQL and MariaDB

A function the run calls can make a `TEMPORARY` table named like a base
table (`SELECT mk(); SELECT id FROM users WHERE title = 'spam'`), which
the text never shows. MySQL and MariaDB name a temporary table's columns
as they would the base table's, and the run's end drops it (the session
is reset), so the name then finds the base table, and a key the result
showed names a base row that no condition of the statement chose.

Both servers refuse `CREATE TEMPORARY TABLE` in a read-only transaction,
so only a write run can make one, and a `SELECT` runs read-only even in a
Read-write tab. So no result of a MySQL or MariaDB write run is offered
(`WriteRun`): the cost is running the `SELECT` on its own.

The value check alone would not do. It compares the columns the result
shows, so it catches the copy only where one of them differs from the
base row with that key. A result that shows `id` alone, of a copy filled
by `title = 'spam'`, shows nothing that differs.

### The run's own session

What a result's origins mean depends on the session that read them:
MySQL's `DATABASE()` decides where a name without a database is
(`ResultTable::session_schema`; the script guard refuses `USE`, so on the
run's session it is the run's), SQLite's `temp` objects are the
session's, and the tab's connection and database decide where a save
goes.

`SqlRun::on` (`RanOn`) records the `ConnectSpec` a run went to, and
`SqlRun::ran_on` compares it with the tab's. Slice 2 records the run's
`SessionId` beside it, and sends `DescribeResultTable` on that session
only while the tab's session is still that one and `ran_on` holds. After
a `SwitchDatabase`, a reconnect, or anything else that changed either,
the result is refused (`Lock::RunElsewhere`). The same holds when the
answer comes: an answer for a session the tab has left is dropped.

## The value check

Decided on 2026-12-09, after reviews built, on real servers, results that
passed every check of the time and still showed keys naming other rows:
a MySQL stored function that makes a `TEMPORARY` table the run then reads
(the text names no temporary table, and the run's end drops it); and a
read-write run whose later statement changes the keys (`SELECT * FROM t;
UPDATE t SET id = ...`), or swaps the table (`RENAME TABLE`). Each now
has a check of its own (`WriteRun`, `NotLast`), but each check closes
what it was built for, and a run can still do something none of them
sees.

So the checks only decide whether a result is offered for deleting, and
the save decides each row. As built in slice 1:

- `RowDelete::expected` is an `Option<Vec<(String, Value)>>`. A table's
  grid sends `None`, compares nothing, and deletes as it does today. A
  result sends `Some`: the values it showed in every column the database
  said was read from the table (by its origin, not the result's name),
  each named as the table names the column. `ChangeSet::check` refuses a
  `Some` that is empty (a result's values lost on the way), that names a
  column twice, or that leaves out a column of the key.
- Each driver (PostgreSQL, MySQL and MariaDB, SQLite) compares them with
  the row it reads and locks by its key, as decoded `Value`s (floats by
  their bits), the way it compares an edited row's changed columns:
  after every row is read and locked, and before anything is written. A
  column the row lacks, or has twice, is an error.
- A row that differs refuses the whole save with
  `WriteOutcome::Changed { deletes }`, the indexes into
  `ChangeSet::deletes` of the rows that differ; nothing is written. A row
  already gone is not among them: it is reported gone, as today.
- SQLite reads text that is not UTF-8 with U+FFFD, alike whatever its
  bytes. A row whose stored text in an expected column is not UTF-8, or
  whose expected text holds U+FFFD, fails as a `FailedDelete` that says
  the save cannot tell whether the row changed.
- A MySQL `TIMESTAMP` reads in the session's zone, so in a zone with
  daylight saving time two instants of the repeated hour read alike, and
  compare alike, as a key of that type does. The row itself is still
  found by its key, on the server.
- Files (DuckDB) refuses a `Some` before anything is sent: its results
  offer no deleting.

The tests read each table through `run_script`, as a result is read, and
show that the run and the save read a row alike in every column of the
fixture's `users` and of further kinds (MySQL's `FLOAT` and fixed
`DOUBLE`, `TIMESTAMP`, `BIT`, `YEAR`, `SET`; PostgreSQL's `real`,
`interval`, `inet`, arrays, `json`, `xml`), on PostgreSQL, MySQL,
MariaDB and SQLite.

The cost: a row someone changed since the run cannot be deleted from the
result until it is run again.

### What slice 2 sends and says

- **`expected`** holds every result column whose origin is the result's
  table (`the_table`), not only the key's: PostgreSQL's found by
  its number through `ResultTable::columns`, the others' by the origin's
  column name, each named as the structure names it. A column the result
  shows twice (`SELECT *, title`) is sent once. A column without an
  origin (an expression) is not sent. A test shows that `SELECT *` sends
  every column, and `SELECT id, title, price * 2 AS doubled` sends `id`
  and `title` and not `doubled`.
- **Which rows.** `Note::Changed` holds a count today. Slice 2 holds the
  result's rows instead (`Note::Changed(Vec<usize>)`, mapped from the
  deletes' indexes), so those rows are pointed out as a failed delete's
  row is, and `NextError` reaches them. They stay marked.
- **The words.** See the next part.

### A run that changes how values read

A run can change how the session reads values: PostgreSQL's
`SET TIME ZONE`, `DateStyle`, `IntervalStyle`, `bytea_output`,
`extra_float_digits`, MySQL's `SET time_zone`. Its result shows rows as
that setting reads them. Where the setting does not outlast the run (a
read-only run's `SET` is rolled back with it), the save reads under
another, and the value check refuses rows nobody changed. Running the
same text again shows the same.

Decided: the value check stays the one judge, and its refusal says what
it knows rather than that someone changed the rows: "{n} rows no longer
read as the result showed them. Nothing was written. Run the SELECT on
its own to see them as they are now." (one `ngettext`), in place of
today's "{n} rows changed since they were read. Nothing was written."
Running the `SELECT` alone shows the rows as they are and as the session
reads them, so it answers both causes.

Rejected: refusing such runs up front, with a `NotDeletable` reason. The
text cannot find every way a run changes a setting (`set_config()`, a
function declared with `SET`, a `DO` block), so the value check would
still have to word it; and a run's `SET search_path`, which changes how
no value reads, would be refused with them.

## Out of scope

- Editing values in a result (the next slice).
- Joins, `UNION` and other set operations, `WITH`, derived tables, table
  functions, views, `GROUP BY`, `DISTINCT`, aggregates.
- Inserting and duplicating rows from a result.
- Results of BigQuery, Files (DuckDB) and Redis connections, and an
  agent's run (its outcome carries no origins).
- A temporary table (PostgreSQL `relpersistence = 't'`, SQLite `temp`,
  a MySQL or MariaDB `TEMPORARY` table) and an attached SQLite database:
  only `main` is written today.
- A result of a MySQL or MariaDB write run.
- Results other than the one shown.

## When a result's rows can be deleted

One place decides, in one order, so every row says the same. The app's
own reasons come first; then the run and the statement
(`sql::shown_table`, before the table is described); then the run's
session; then the table and its key (`sql::shown_key`, once
`DescribeResultTable` answers); then the table's own reasons. Each
`sql::NotDeletable` has one `Lock` and one message.

1. **Engine.** PostgreSQL, MySQL, MariaDB and SQLite go on; every other
   `Driver` arm: "Rows of this connection's results can't be deleted"
   (`Lock::ResultEngine`).
2. **Read-only connection:** the table's own "This connection opens
   read-only" (`Lock::ReadOnly`).
3. **Read-only tab:** "This editor runs read-only. Switch it to
   Read-write to delete rows from its result." (`Lock::EditorReadOnly`).
4. **`RolledBack`:** a `ScriptMode::Write` run whose `ScriptEnd` is not
   `Committed` (rolled back, committed in part, or failed to commit):
   "This result came from a run that was rolled back, so it may show
   rows the database doesn't hold." (`Lock::RolledBack`).
5. **`WriteRun`:** any write run on MySQL or MariaDB: "This result came
   from a run that could write. Run the SELECT on its own to delete its
   rows." (`Lock::WriteRun`).
6. **`NotLast`:** a write run with a statement after the shown one: "A
   later statement of this run may have changed these rows. Run the
   SELECT on its own to delete its rows." (`Lock::NotLast`).
7. **`MakesTemporary`:** a statement of the run makes a temporary table
   or view (`makes_temporary_table`): "This run makes a temporary
   table, which can stand in for the table the SELECT names. Run the
   SELECT on its own to delete its rows." (`Lock::MakesTemporary`).
8. **`NotOneTable`:** the text is not one `SELECT` from one table
   (`one_table` answers `None`), the shown statement has no rows, or
   no column has an origin, or two name different tables
   (`the_table`): "Only rows of a SELECT from one table can be
   deleted." (`Lock::NotOneTable`). A column with no origin (an
   expression) does not count. A SQLite column of a table a `temp` object
   shadows, a MariaDB column without a schema and every column of an
   agent's run have none.
9. **The run's session changed** (see "The run's own session"): "This
   result was read before the editor's connection changed. Run it again
   to delete its rows." (`Lock::RunElsewhere`).
10. **Loading:** while `DescribeResultTable` is out, the table's own
    "The table's structure is still loading" (`Lock::StructureLoading`).
11. **The table cannot be named:** `result_table` answered an error (the
    table is gone, a PostgreSQL relation that is no table or view, a name
    MySQL's catalog lists twice): "The table this result was read from
    couldn't be found. Run it again to delete its rows."
    (`Lock::NoResultTable`).
12. **`NotATable`:** a view or a materialized view: the table's own
    "Views cannot be edited" (`Lock::NotATable`).
13. **`Apart`:** a table a save does not write (`ResultTable::apart`): a
    temporary table, a table of an attached SQLite database, and a SQLite
    `main` table a `temp` table or view of the same name shadows: "Rows of
    a temporary or attached table, or of a table a temporary one hides,
    can't be deleted from a result" (`Lock::Apart`).
14. **`NotThisTable`:** the table read is not the one the text names
    (`reads_table`): a view resolved to its base table, a MySQL name
    written in another case than it is stored in, a table named without a
    database outside the session's: "This result's rows come from
    {table}, which the SELECT doesn't name as it is stored. Select from
    {table} itself to delete its rows." (`Lock::NotThisTable`).
15. **`NoKey`:** the table's own `NoKey` words (`Lock::NoKey`).
16. **`KeyNotShown`:** the key is not shown as it is stored, by the text
    (`key_shown`) or by its origins (`key_read`): "This result
    doesn't show {table}'s key ({columns}) as it is stored, so a row
    can't be targeted safely. Add it to the SELECT." The columns are
    listed with the locale's list separator (`Lock::KeyNotShown`).
    (`shown_key` asks for the shown statement's rows again before this,
    and answers `NotOneTable` where there are none; `shown_table` has
    refused that already.)
17. **Key type** a save cannot match (MySQL `timestamp`, `bit`, `float`):
    the table's own `KeyType` words.
18. **A save is running:** the table's own `Saving` words.

Then each row, with the table's own reasons unchanged: a NULL in the key
(`KeyIsNull`), a SQLite key with U+FFFD (`KeyInexact`), and a row already
marked, which the same key restores.

### The statement's shape (`tabletist-db`)

`crates/tabletist-db/src/sql/shape.rs`, beside `sql::kind`. The app calls
only the two gates, `sql::shown_table` and `sql::shown_key` (below), with
a `Run`, so the order of the checks is never spread across callers. The
rest of this section, `Name`, `Item`, the fields of `OneTable` and the
functions that read the text and the origins, is internal to the crate
(`pub(crate)`), and is described here for what each check decides:

    pub(crate) struct Name { pub value: String, pub quoted: bool }
    pub(crate) enum Item {
        /// `*`, or `<table>.*` of the one table, with nothing after it.
        Wildcard,
        /// A plain reference to a column of the table, with its alias.
        Column { column: Name, alias: Option<Name> },
        /// Anything else: an expression, a subquery, a function, a cast.
        Other,
    }
    pub struct OneTable {   // opaque to the app: its fields are pub(crate)
        schema: Option<Name>,
        name: Name,
        alias: Option<Name>,
        items: Vec<Item>,
    }
    one_table(dialect, statement) -> Option<OneTable>

It reads the shown statement's text with `sqlparser` in the connection's
dialect, on the agents' deep stack, and answers `None` unless:

- the text is no longer than an agent's statement may be, and holds no
  MySQL executable comment (the server runs what sqlparser reads as a
  comment);
- it is one statement, a query whose body is a plain `SELECT`: no
  `WITH`, no set operation, no `VALUES`, no `SELECT ... INTO`, no
  `GROUP BY`, `DISTINCT`, `HAVING`, `TOP`, `QUALIFY` or optimizer hint
  (MySQL's `SET_VAR` sets the session for the query);
- its `FROM` is one item, a named table, with no join, no derived table,
  no table function, no `LATERAL`, no column list in its alias, and not
  PostgreSQL's `FROM ONLY`;
- a qualified reference in the select list (`b.id`, `b.*`) names that
  table or its alias, and a wildcard has nothing after it
  (`* REPLACE (...)`);
- it calls no aggregate that makes one row of many (below).

`ORDER BY`, `LIMIT`, `FETCH`, `FOR UPDATE` and MySQL's index hints are
let through: they order, limit or lock rows, and make none. Subqueries in
`WHERE` or the select list are allowed: they are `Other` items, or no
item at all.

**Aggregates.** PostgreSQL, and MySQL in its default `ONLY_FULL_GROUP_BY`
mode, refuse a bare column beside an aggregate; SQLite, MariaDB and a
MySQL server set up without that mode return one row for the whole
table. So a scan of the app's own tokens, which end a string and a
comment where the database does, refuses: outside a subquery, an
aggregate without `OVER (...)`; inside one, any aggregate but
`count(*)` (one whose argument names only the outer query's columns
counts in the outer query, `SELECT id, (SELECT count(b.id)) FROM books b`,
and the text cannot tell whose column it is); and any `FILTER` or
`WITHIN GROUP`. An aggregate is known by its name, from a list of the
engines' own. A user-defined aggregate, or one the list misses, is not
seen: a known gap, which the value check narrows (it compares every
column read from the table with the row the key finds).

The tokens are read as the session lexes the text: MySQL without
`NO_BACKSLASH_ESCAPES` and `ANSI_QUOTES`, PostgreSQL with
`standard_conforming_strings` on. The session sets these when it
connects and the script guard keeps a script from changing them, so a
string or a name ends here where it ends on the server.

**The key in the text** (`key_shown`), against the table's key and
the result's column names as the driver returned them:

- each key column's name is the name of exactly one result column;
- and the select list has a `Wildcard`, or exactly one `Column` item
  referring to that key column with no alias or an alias equal to its
  name.

An expression the engine names after a column (on PostgreSQL `id::text`
and `(SELECT id FROM t)` are both named `id`) is an `Other` item, so
either the key's own reference is also there and the name appears twice,
or it is not there and nothing makes the key. The result's names are
compared with the key's exactly, as the driver and the structure spell
them; a select item's name is compared as the dialect folds it.

**The key in the origins** (`key_read`), checked with `key_shown`,
never instead of it: the one result column named as each key column has
an origin, its table is the origin `ResultTable` was found for, and its
column is the key column itself. A MySQL or SQLite origin names the
column; a PostgreSQL origin gives its number (`attnum`), which is read
against that relation's live columns (`ResultTable::columns`), so a
system column (a negative number), a dropped column, or another
relation's number refuses. An outcome whose origins are not one a column
refuses.

**The table in the text** (`reads_table`): the table found has the
name the text gives, and the schema the text gives where it gives one.
PostgreSQL's and SQLite's names are compared as each folds them. MySQL's
and MariaDB's are compared exactly, as written: with
`lower_case_table_names=0` a view `Users` and a table `users` are two
objects, so on a server with 1 or 2, a name written in another case than
it is stored in is refused. Where the text gives no database on MySQL or
MariaDB, the table must be in the session's (`session_schema`); a session
without one refuses.

**`makes_temporary_table`**: the statement's words include `CREATE`,
and `TEMPORARY` or `TEMP` in any quoting or as a string (SQLite makes a
temporary view of `CREATE VIEW "temp".books`), or it holds a MySQL
executable comment. Either object shadows one of the same name for the
rest of the run, under the names of the table beneath it.

**`sql::shown_table`** and **`sql::shown_key`** take a `Run` (the run's
`sql::Statement`s, as the app keeps them, the shown one's index, its `ScriptMode` and its
`ScriptOutcome`) and answer the reasons 4 to 8 and 12 to 16 above, in
that order, as a `NotDeletable`.

### Where the table comes from (`tabletist-db`)

    pub enum TableOrigin {
        /// PostgreSQL: the relation's OID (`RowDescription`).
        Oid(u32),
        /// MySQL, MariaDB and SQLite: the database and the table's name.
        Named(ObjectRef),
    }
    pub enum ColumnOrigin {
        /// PostgreSQL: the column's `attnum`.
        Number(i16),
        /// MySQL, MariaDB and SQLite: the table column's own name.
        Named(String),
    }
    pub struct Origin { pub table: TableOrigin, pub column: ColumnOrigin }

    StatementOutcome::Rows {
        columns: Vec<ColumnMeta>,
        rows: Vec<Vec<Value>>,
        truncated: bool,
        /// Empty, or one a column. Ask `origin_of` / `table_of`.
        origins: Vec<Option<Origin>>,
    }

A field of the outcome and not of `ColumnMeta`: `ColumnMeta` is built by
hand in many places and goes into agents' answers
(`crates/tabletist-mcp/src/answer.rs`), which this changes nothing in.

- **PostgreSQL.** tokio-postgres's `Column::table_oid()` and
  `column_id()`, from the prepare every statement of a run already makes
  (`pg/script.rs`, `result_origins`). No round trip is added to a run.
- **MySQL and MariaDB.** The column definitions the result already
  carries: `schema`, `org_table` and `org_name`. `None` where any is
  empty (MariaDB gives no schema for a materialized derived table, a CTE
  with `LIMIT` or a `TEMPTABLE` view) or not UTF-8 (read with U+FFFD, it
  could name another table). They report a derived table's or a CTE's
  column by its alias under the table it reads, and a `TEMPTABLE` view's
  under the base table, so an origin proves the column only for a
  statement that reads one named table, which `one_table` holds them to.
  They cannot tell a `TEMPORARY` table from the base table it shadows:
  `MakesTemporary` and `WriteRun` refuse the runs that can make one.
- **SQLite.** No `Cargo.toml` change: `tabletist-sqlite-ffi`'s
  `result_columns` already reads each column's database, table and
  column. A name with U+FFFD gives `None`. A `temp` table or view
  outlives the run that made it, and SQLite reports a `temp` view's
  columns as the `main` table's, so `unshadowed` reads, on the connection
  that prepared the statement and while the run is on, whether a `temp`
  object shadows each `main` table named, and gives that table's columns
  no origin. An agent's statement gets no origins: its fence refuses the
  catalog read, and its run drops origins anyway.
- **Every other driver**, and every agent's run, leaves `origins` empty.

`Connection::result_table(&TableOrigin) -> Result<ResultTable>` names
the table an origin points at:

    pub struct ResultTable {
        pub origin: TableOrigin,     // as asked, what `key_read` compares
        pub object: ObjectRef,
        pub kind: ObjectKind,
        pub apart: bool,             // a table a save does not write
        pub columns: Vec<(i16, String)>, // PostgreSQL's live columns
        pub session_schema: Option<String>, // MySQL's DATABASE()
    }

- **PostgreSQL** reads `pg_class` and `pg_namespace` for the OID (kind,
  `relpersistence`), then the relation's columns by number (from 1, not
  dropped). `apart` is a temporary relation. A relation that is gone, or
  is no table, partitioned table, view or materialized view, is an
  error.
- **MySQL and MariaDB** read the catalog's table type. A name the
  catalog does not list is a `TEMPORARY` table (`apart`); one it lists
  more than once (a server comparing names without case) is an error.
  `session_schema` is the session's `DATABASE()`.
- **SQLite**: a table outside `main` is `apart`; a `main` name is read
  from `main.sqlite_schema` (gone is an error), and is `apart` when a
  `temp` object of the same name shadows it now. The run's own
  `unshadowed` decided it during the run; this decides it again, since
  the shadow may have come or gone since.

The backend asks it on the run's session:

    Command::DescribeResultTable { session, request, table: TableOrigin }
    Event::ResultTable {
        session, request,
        result: Result<Box<(ResultTable, Option<Structure>)>, Error>,
    }

A read, queued and cancelled as a `Describe` is. It describes the table
(as a table tab's structure is read) only where a save would write it: a
table that is not `apart`. The payload is boxed, so the variant does not
make every `Event` as large as a `Structure`. Nothing in the app sends it
yet.

## The core and the app

### The result's target

`SqlTab` gains:

    pub edits: Edits,
    pub target: Option<ResultTarget>,

    pub struct ResultTarget {
        /// What the text said (`one_table`), kept for `shown_key`.
        pub shape: OneTable,
        /// The table `sql::shown_table` gave, asked for.
        pub origin: TableOrigin,
        /// The session the run went to.
        pub session: SessionId,
        pub request: Option<RequestId>,
        pub table: Fetch<(ResultTable, Option<Structure>)>,
        /// Why no row of the result can be deleted, once known.
        pub refused: Option<Lock>,
    }

When a run finishes, the reducer decides reasons 1 to 9. With none, it
sends `DescribeResultTable` for the origin `shown_table` gave, on the
run's session. When the answer comes, reasons 11 to 17 are decided. A
new run drops `edits` and `target` (after asking, see "Leaving"); an
answer for a target no longer there, or for a session the tab has left,
is dropped.

### `edit::Table` over a result

`Table` holds `page: &RowPage`. A result's rows are inside its
`StatementOutcome`, so `Table` reads `columns: &[ColumnMeta]`,
`rows: &[Vec<Value>]` and `positions: Option<&Positions>` instead, which a
table's page and a result both lend without a copy.
`Table::of_result(workspace, sql_tab)` builds one with the target's
structure and kind, `added` empty and `refreshing` false. Its `key()`,
`row_lock`, `no_delete` and `sweep` then answer for a result unchanged,
after the result's own reasons. `KeyNotShown` passing is what makes
`Table::key` (which finds a key column by its name, once) find the right
columns.

New `Lock` variants, worded in `cell_editor::lock_text` with the rest:

    Lock::ResultEngine, Lock::EditorReadOnly, Lock::RolledBack,
    Lock::WriteRun, Lock::NotLast, Lock::MakesTemporary,
    Lock::NotOneTable, Lock::RunElsewhere, Lock::NoResultTable,
    Lock::Apart, Lock::NotThisTable, Lock::KeyNotShown

`NotDeletable::NotATable` and `NoKey` map to the table's own
`Lock::NotATable` and `Lock::NoKey`. A `match` maps each `NotDeletable`
and names every variant.

### The reducers

`src/app/editing.rs` reaches the page it acts on as an `ObjectTab`. The
delete transitions (`mark`, `restore`, the sweep, discard, save, and the
answers to a save: written, gone rows, a failed delete, changed rows)
move to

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
table. A failed delete (a foreign key that restricts, a trigger, a SQLite
text that is not UTF-8) keeps every mark and shows the row's error as on
a table, "Open rows" included. `Changed` keeps every mark and points out
the rows that differ (see "What slice 2 sends and says"). Every table tab
of the workspace showing that table loads again when next shown. The
save goes into the query history as a grid's save does.

The result's row count in the footer counts what is left; `truncated`
still says that more rows matched than the run kept.

### Leaving

A result with marked rows is asked about, with the table's "Leaving with
pending changes" question and answers, before: a run of the tab (Run, Run
all, Explain, a rerun from a card), closing the tab, switching it to
Read-only, switching its database, a reconnect, and closing the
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
- "This result came from a run that could write. Run the SELECT on its own to delete its rows."
- "A later statement of this run may have changed these rows. Run the SELECT on its own to delete its rows."
- "This run makes a temporary table, which can stand in for the table the SELECT names. Run the SELECT on its own to delete its rows."
- "Only rows of a SELECT from one table can be deleted."
- "This result was read before the editor's connection changed. Run it again to delete its rows."
- "The table this result was read from couldn't be found. Run it again to delete its rows."
- "Rows of a temporary or attached table, or of a table a temporary one hides, can't be deleted from a result"
- "This result's rows come from {table}, which the SELECT doesn't name as it is stored. Select from {table} itself to delete its rows."
- "This result doesn't show {table}'s key ({columns}) as it is stored, so a row can't be targeted safely. Add it to the SELECT."
- "{n} rows no longer read as the result showed them. Nothing was written. Run the SELECT on its own to see them as they are now." (`ngettext`, replacing "{n} rows changed since they were read. Nothing was written.")
- "Deletes go to {table}"

## Tests

Slice 1 (built), `tabletist-db`:

- Unit (`sql/shape.rs`): `one_table` on each shape it reads and refuses
  (what only orders, limits or locks rows; quoting; subqueries outside
  the `FROM`; a qualifier of another table; a word the database reads as
  a value; every other shape; a MySQL executable comment; aggregates
  outside a window and in a subquery; the lexing modes the guard keeps;
  text over the cap); `key_shown`, `key_read`, `reads_table`,
  `the_table`, `makes_temporary_table`, and `shown_table` and `shown_key`
  on each reason, in order. `write.rs`: `ChangeSet::check` and the
  comparison of `expected`.
- Integration per driver (skipped without its server): the columns'
  origins; `result_table` with its kind; then whether a result's rows are
  offered, end to end, as the app will ask. PostgreSQL: the table found
  through the run's own `search_path`, a dropped column, a temporary
  table, a relation that is no table or view. MySQL and MariaDB: an
  `INVISIBLE` key's column, a derived table's column, a `TEMPTABLE`
  view's column without a schema, a function that makes a temporary
  table, a view named like a table of another database. SQLite: a shadow
  dropped after the `SELECT`, a `temp` object named like a table, a
  shadow found without regard to case. The value check on PostgreSQL,
  MySQL, MariaDB and SQLite (`tests/delete_expected.rs`). The backend:
  `DescribeResultTable` names and describes a table, names a view without
  describing it, and answers an error for a table that is gone.

Slice 2, headless (`src/testing.rs`, the Bookshop fixtures, the backend's
`sent`):

- `SELECT * FROM books WHERE ...`: mark two rows, save; the `ChangeSet`
  sent names `books` and the two keys, and `expected` holds every column
  of each row; the rows leave the result; a `books` tab loads again when
  shown. `SELECT id, title, price * 2 AS doubled` sends `id` and `title`
  only; `SELECT *, title` sends `title` once.
- `DescribeResultTable` goes to the run's session. After a
  `SwitchDatabase` or a reconnect, the result is refused with
  `RunElsewhere` and nothing is sent.
- Every whole-result reason, in its order, each with its words: a
  read-only connection; a Read-only tab; a rolled-back read-write run; a
  MySQL write run; a write run with a later statement; a run that makes a
  temporary table; a join; a `UNION`; a `WITH`; an aggregate; a view; an
  origin in another table than the `FROM`; a temporary table; a table
  without a key; `SELECT author_id AS id`; `SELECT id::text`;
  `SELECT id, (SELECT id FROM authors LIMIT 1)`; a key column left out;
  a structure still loading; a table gone before it was named; a save
  running.
- A row with a NULL key cannot be marked; the same key restores a marked
  row.
- A save answered `Changed` keeps the marks, points out the rows that
  differ, and says the new words; one after a run that set the time zone
  says the same.
- A new run with marked rows asks; Cancel keeps the marks and the result.
  Closing the tab asks.
- A delete a foreign key restricts keeps the marks and shows the error.
- Production: the save is shown and confirmed as a table's, with the
  cascade lines.

## Website

`docs/src/content/docs/editing-data.md`, "Delete a row": a part on a SQL
result's rows (which results, the header's line, the reasons, and that a
row changed since the run is not deleted).
`sql-editor.md` links to it from the results; `keyboard-shortcuts.md`
says the delete, save and review keys hold on a result. A picture of a
result with marked rows in every look (`docs/scripts/pictures.sh`, a new
scene in `src/shots/mock/website.rs`), seen by Igor before a push.

## Slices

Each its own plan and pull request, each passing every check:

1. **Built.** `tabletist-db` and the backend: origins for every driver,
   `one_table` and the checks of `sql/shape.rs`,
   `Connection::result_table`, the value check, and
   `DescribeResultTable`. Nothing visible. The plan
   (`docs/superpowers/plans/2026-12-08-sql-result-deleting-1-origins.md`)
   was extended while it was carried out (Tasks 4b, 7c and 7d), as the
   reviews found what the table above lists. The commits, in order
   (`git log 4b7db4eb..` on the branch; the log is the list, and this
   copy ends at the commit before the one that wrote it):
   - Spec and slice 1 plan for deleting a SQL result's rows
   - Say which table each result column was read from, where known
   - Link result_table from the docs only once it exists, in the plan
   - Say which PostgreSQL relation each result column was read from
   - Say which MySQL table each result column was read from
   - Refuse a MySQL result read in a run that makes a temporary table, in the spec
   - Say which SQLite table each result column was read from
   - Read whether a statement is one SELECT from one table, and how its key is shown
   - Say which column each result column was read from
   - Refuse an aggregate a subquery counts in the outer query
   - Say what a MySQL result column's origin proves, and refuse one without a schema
   - Name the table a result was read from, with its kind, columns and database
   - Delete a result's row only while it holds what the result showed, in the spec
   - Decide whether a result's rows may be deleted, from the run to the key
   - Delete a result's row only while it holds what the result showed
   - Describe the table a SQL result was read from, in the backend
   - Say in the spec and the plan what slice 1 built and what slice 2 must do
   - Build the shots with a result's origins
   - Keep the deleting checks' parts inside tabletist-db
   - Give no origins where SQLite's temp lookup fails
2. **Not built.** The app: `ResultTarget` on the run's own session,
   `Table` over slices, `expected` from every column read from the table,
   the new locks and messages, `Note::Changed` with its rows, `Edited`
   for the delete transitions, the interface, the keys, the website.

## Open questions

- MySQL spells a result column as the select list does, so
  `SELECT ID FROM books` refuses (its `ID` is not the structure's `id`).
  Folding names by the dialect's rule in `key_shown`'s count of result
  names would take it; the refusal is safe, so this waits for someone to
  meet it.
- Should Review SQL say the rows came from a result ("3 rows of the
  result of Query 2")? The table's review names the table only.
