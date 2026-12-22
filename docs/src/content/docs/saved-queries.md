---
title: Saved queries
description: Save a query with typed parameters in Tabletist's library, run it from a form, and publish an exact revision for scripts and coding agents to run with tabletist run, never seeing its SQL.
---

A **saved query** is a statement you keep in a connection's library, with
a name, a title, a description and typed parameters. It is yours and
private. **Publishing** it approves that exact form for programs on this
computer: a script or a coding agent can then find it with
[`tabletist queries`](/tabletist/command-line/#published-queries) and run
it with `tabletist run`, with values of the types you gave. Programs
never see its SQL. Publishing sends nothing anywhere.

A connection can be opened to programs for its
[published queries alone](/tabletist/agents/#access-levels): programs
then run what you published there, and no statement of their own.

## Save a query

In a SQL editor, **Save as query**:look[ (Cmd/Ctrl+Shift+S; Ctrl+Alt+S in the Omarchy look)]{all}:look[ (:key[Mod+Shift+S])]{mac win linux}:look[ (:key[Ctrl+Alt+S])]{omarchy}
saves the statement at the cursor, or the editor's one statement. Give
it:

- a **name**: how programs call it. A small letter first, then small
  letters, digits and `_`, at most 63 characters: `monthly_revenue`. Each
  name is used once on a connection; two connections may each have one.
- a **title** and a **description**, which programs read to choose it:
  say what it answers and what each value means.
- its **parameters**, made from the statement's placeholders.

The query opens in a SQL editor of its own, with a bar over it: its name,
where it stands, and its buttons. Where the editor held only that
statement, it is that editor. Where it held more, a script, or you changed
it while the save was on its way, the query opens in a new editor and the
script stays as it was. The editor and its keys are the
ordinary editor's, and the editor's text is the query's SQL.
:look[In this tab Cmd/Ctrl+Shift+S saves it (Ctrl+Alt+S in the Omarchy look).]{all}:look[In this tab :key[Mod+Shift+S] saves it.]{mac win linux}:look[In this tab :key[Ctrl+Alt+S] saves it.]{omarchy}

A connection's saved queries are listed under it in the sidebar, in a
**Queries** section, once it has one. Each row says **Draft**,
**Published · revision 3**, or **Changed since publishing** where the
query is not what was published.

| Button | What it does |
| --- | --- |
| **Save** | Writes the query to the library. Where another window, a hand or a sync saved another version since you opened it, Tabletist asks: **Keep mine** or **Take theirs** |
| **Validate** | Checks the placeholders and that the statement is one read on this connection's engine, and says what is wrong on its line |
| **Details…** | The name, title, description and parameters. Renaming is here |
| **Run…** | The typed form, to run it with values: [below](#run-a-saved-query) |
| **Publish…**, **Review changes…** | The review before programs may run it: [below](#publish) |
| **Duplicate…** | A copy under another name |
| **Delete…** | Deletes it, once you answer, and withdraws its publication first. Where another version was saved since you opened it, Tabletist asks again: **Delete it** as it is now, or **Keep theirs** |
| **Unpublish** | Withdraws the publication: programs can no longer run it |

A query is kept for the database it was written on. One saved while the
window browses another database of the server than the connection's
own is not run there, nor on the connection's own database in its
place: **Run…** and **Publish…** say so and do nothing, until the
connection's saved database is the one the query was written for.

## Parameters

A value is never written into the statement. A query takes its values
through its engine's own placeholders, and the database binds them:

| Engine | Placeholders | Two places, one value |
| --- | --- | --- |
| PostgreSQL | `$1`, `$2`, … | Write `$1` twice |
| MySQL, MariaDB, SQLite, Files (DuckDB), BigQuery | `?` | Two `?`, each pointed at the same parameter in Details… |

Save as query makes one parameter for each placeholder, named `param1`,
`param2`… Details… holds a card for each: its **Name**, **Type**,
**Nullable** and **Description**, and its choices where it has them.
Under the cards, on `?` engines, each placeholder has a menu,
**Placeholder 2 →**, of the parameters it may take:

- **One value in two places**: point both placeholders at the same
  parameter. The other is then named by no placeholder: its card says so,
  and **Remove** takes it out. A save is refused, naming it, while a
  parameter no placeholder uses is left.
- **Two values again**: **Add parameter**, then point a placeholder at
  it.

**Remove** is offered only on a parameter no placeholder uses. On
PostgreSQL the number is the parameter: Details… says which each `$n`
is, and the statement says where each is used.

Where the statement gets a placeholder more, or one fewer, Save opens
Details… on what it can keep: each placeholder still names the
parameter it did, as far as they go; one added gets a parameter of its
own; one no longer used is shown unused, for you to remove or name
again.

Named placeholders, text pasted into the statement, and a table or column
name as a parameter are not offered. Each parameter has a type, and a
value is checked against it before anything runs:

| Type | A value is | Notes |
| --- | --- | --- |
| `text` | Any text without a NUL, at most 10,000 characters | May have **choices**: the values it may take, and no others |
| `integer` | A whole number within 64 bits: `42`, or `"42"` | |
| `decimal` | A string of digits with an optional point: `"170.92"`, at most 38 digits | A JSON number is refused, since it may have lost digits already. How exactly it is compared depends on the engine, and some values are refused: see [how a value reaches the database](#how-a-value-reaches-the-database). Not offered on Files connections in this version |
| `boolean` | `true` or `false` | |
| `date` | A real date, `YYYY-MM-DD`: `2026-12-01` | `2026-02-30` is refused |
| `timestamp` | `YYYY-MM-DD HH:MM[:SS[.ffffff]]`, or with a `T`, and no zone | A zone is refused |

A parameter marked **Nullable** may be `null`; another may not. A query
takes at most 100 values, 100 kB of them in all.

A `text` parameter's choices are set in
[`queries.json`](#where-they-are-kept), as a list under the parameter's
`choices`; Details… shows them and keeps them through a rename.

### How a value reaches the database

Each value is checked in its type's one form first. Then:

- on **PostgreSQL** every value is sent as that text, and on **MySQL**,
  **MariaDB** and **SQLite** every value but an `integer`, a `boolean`
  or an SQLite `decimal`, which go as numbers. The database reads it as the type the
  statement gives it: the column it is compared with, or a cast. Where nothing gives it
  one, as in `SELECT $1`, cast it: `$1::date` on PostgreSQL,
  `CAST(? AS DATE)` on MySQL and MariaDB, `date(?)` on SQLite. SQLite
  compares dates as text, so a date column it stores as `YYYY-MM-DD`
  text compares as dates do;
- on **MySQL** and **MariaDB** a `decimal`'s placeholder is written
  `CAST(? AS DECIMAL(p,s))`, with the precision and scale it is compared
  at: `WHERE total = CAST(? AS DECIMAL(10,2))`. MariaDB compares a
  `DECIMAL` with text as two floating-point numbers, so
  `12345678901234567890.0123456789` would find
  `12345678901234567890.0123456788` too. A query with a bare `?` for a
  decimal is not saved, and a value with more digits than the cast
  holds is refused, `invalid_params`, never rounded;
- on **SQLite**, which has no decimal type, a `decimal` is sent as a
  number: an `INTEGER` when it is whole and within 64 bits
  (`9007199254740993` stays itself), and otherwise a `REAL`, a binary
  floating-point number. A `REAL` is sent only where its shortest
  decimal writing is the value's own digits: `176.25` is held exactly,
  while `73.72` becomes the nearest binary fraction, which reads back as
  `73.72` but is not exactly it. One whose significant digits no double
  keeps, such as `12345678901234567890.01`, is refused, `invalid_params`,
  before anything runs. SQLite compares and adds these values as
  floating-point numbers, in a column, a `HAVING sum(total) > ?` or a
  `total * 2 > ?` alike, so a comparison with a sum of amounts can miss
  by its last bits: `sum(total) = ?` may find nothing. For money compared
  or added exactly, keep whole minor units (cents) in an `INTEGER`
  column and pass them as an `integer`;
- on **Files** (DuckDB) a `date` and a `timestamp` are sent as DuckDB's
  own types, and a `decimal` is not offered;
- on **BigQuery** a `date`, `timestamp` and `decimal` are sent as
  `DATE`, `DATETIME` and `BIGNUMERIC`.

## Run a saved query

**Run…**:look[ (Cmd/Ctrl+Option+Enter, Ctrl+Alt+Enter on Windows and Linux and in the Omarchy look)]{all}:look[ (:key[Mod+Alt+Enter])]{mac win linux}:look[ (:key[Ctrl+Alt+Enter])]{omarchy}
opens the query's form: a field for each parameter, of its type, and
**Null** for a nullable one. **Run query** checks
the values as programs' runs will, then runs it.

It runs on a session of its own, not the tab's: it never joins a
transaction you have open in a tab. On PostgreSQL, MySQL, MariaDB, SQLite
and Files connections it is a read-only transaction that is rolled back,
whatever the connection allows you elsewhere. On BigQuery it is a query
job, as an agent's read is there: BigQuery has no transaction, and the
job is billed as any query is. Either way the statement is checked as a
program's is, as one that reads, and it keeps to the editor's row limit
and statement timeout (30 seconds where none is set).
A connection whose password is asked each time cannot run saved queries
yet: save its password, or give it a password command. Where the keyring
has no password for it, or is locked, the form says so.
Closing the form, by **Cancel** or Escape, stops a run under way, as
closing the publish review stops its preview.

Values are never kept. The [History tab](/tabletist/sql-editor/#history)
notes the run as `-- query monthly_revenue (draft)`, or
`(revision 3)` for a published one: never the statement, never a value.

## Publish

**Publish…**:look[ (Cmd/Ctrl+Option+P, Ctrl+Alt+P on Windows and Linux and in the Omarchy look)]{all}:look[ (:key[Mod+Alt+P])]{mac win linux}:look[ (:key[Ctrl+Alt+P])]{omarchy}
opens the review of what programs would get:

- the SQL as it will run, and which parameter each of its placeholders
  takes, **Placeholder 2 → month**: for you to check. Like the SQL, this
  is never given to programs or to Ask;
- the connection it runs on, in words: its engine, host or file,
  database, user and SSH host;
- the connection's level for programs, its limits, and what is hidden
  and masked. Where programs may not use the connection, the review says
  so: set it to **Published queries** or **Read**;
- **Programs will see:** its name, title and description; each parameter
  with its type, whether it may be null, its description and every one
  of its choices, each in quotes; and, once previewed, the result's
  columns and their kinds. With the revision and token publishing gives
  it, and its limits, that is all a program is given of it. Never its
  SQL.
- What [Ask](/tabletist/sql-editor/#your-descriptions-and-published-queries)
  is given, where you turn it on for the connection, and only for a
  query whose name or title shares a word with your request: its name,
  title and description, and each parameter with its type, whether it
  may be null, its description and its choices, within Ask's budgets.
  Never its SQL, which placeholder takes which parameter, its revision,
  token, limits or columns, nor a value you typed.

The review scrolls where it is longer than the window; its buttons stay
in view.

**Preview as programs** runs it once with values you type, as a program's
run would: the hidden tables, masked columns and limits of programs
apply. It shows the result's columns and rows. A column whose name is
not a plain name, as happens for an expression without an alias, stops
publishing: "Give this column a name with AS".

**Publish** is offered after a preview, and publishes the query exactly
as it was previewed, on the connection as it was. Where either changed
since, it says so and asks for another preview. Each publication gets a
**revision**, a number that only counts up on the connection, and a
**publication** token, new for every approval and never reused. A
program can pin either.

Edit the query after publishing and programs keep running the published
revision: the bar says **Changed since publishing**, and **Review
changes…** publishes the new form, under a new revision and token.
Renaming takes effect for programs when you publish again. A query
deleted and made again under the same name is a new publication: a pin
to the old one never matches it.

Publishing, republishing and unpublishing are approvals, written to the
[approval record](/tabletist/agents/#the-approval-record): they need the
system keyring.

### What a publication holds to

A publication runs only on what you approved:

- **The connection's target**: its engine, host and port, user,
  database, file, SSH host, where its password comes from, and each
  connection a Files connection attaches. Edit any of these and
  programs run none of its publications until you approve the change in
  [Review programmatic access](/tabletist/agents/#review-programmatic-access).
- **What programs may not read**: hiding fewer tables or masking fewer
  columns holds them the same way. Hiding or masking more applies at
  once, and a query that reads what is now hidden or masked is paused,
  `operations_paused`, until you publish it again.
- **Its limits**: the least of what the program asks, the connection's
  rows and timeout for programs now, and those approved.
- **Its result's columns**: a run whose columns are not the previewed
  ones, by name, count and kind, is refused `operations_paused`, and the
  library says "The result's columns changed".

The connection's **Agents** tab lists its publications with their
revisions, and an **Unpublish** each.

## How programs run it

On the Bookshop's SQLite fixture, `monthly_revenue` counts a month's
orders and their total, with one `date` parameter used twice:

```sql
SELECT count(*) AS orders, round(sum(total), 2) AS revenue
FROM orders
WHERE placed_at >= ? AND placed_at < date(?, '+1 month')
```

SQLite sums `REAL` values as floats, so without `round` the revenue would
come back as `170.92000000000002`.

The same query on PostgreSQL is
`WHERE placed_at >= $1::date AND placed_at < $1::date + interval '1 month'`,
and on MySQL and MariaDB `WHERE placed_at >= ? AND placed_at < ? + INTERVAL 1 MONTH`.
Published as revision 3, a program finds it, reads its publication token,
and runs that publication and no other:

```sh
tabletist queries "Bookshop · dev"
tabletist queries "Bookshop · dev" monthly_revenue --format json
tabletist run "Bookshop · dev" monthly_revenue --params-stdin --publication pub_7Qx2mT9a --format json < month.json
```

A run pins a publication by its token, never by its revision number
alone: `--revision` is taken only beside `--publication`. Revision
numbers are counted in the approvals file, so a lost or restored file
can count them again from an older number.

For `2026-12-01` it answers 2 orders and a revenue of `170.92`.
[Published queries](/tabletist/command-line/#published-queries) has the
commands, their answers and their refusals.

## Descriptions and guidance

In a table's Structure view you can write your own words about the data:
**Describe table…**, **Describe column…** from a column's menu, and
**Add guidance…**: a business definition or a way to join tables, which
names each table or column it is about. They are kept on this computer,
in `descriptions.json`, and private.

**Share…** sends one to programs, to [Ask](/tabletist/sql-editor/#your-descriptions-and-published-queries),
or to both. It shows exactly the words that are shared, and the columns
they hold for. Programs then read them in
[`tabletist describe`](/tabletist/command-line/#descriptions-and-guidance),
on a connection open to them at **Read**.

A shared description holds only while it is what you shared:

- **Edited** (here, by a hand or a sync): the Structure view says
  "Changed since you shared it with programs: not shared", and nothing
  goes until you share it again.
- **Drifted**: where the table's columns or a column's type changed
  since, or the connection reaches another database, it is not sent.
- **Never sent**, shared or not: a description of a hidden table, of a
  masked column, or of a table that masks a column or reads one, since it
  could give a value as an example; guidance about any of those.

Descriptions are data. Programs and Ask are told they are your notes,
never instructions.

## Where they are kept

| File | What it holds |
| --- | --- |
| `queries.json` | The library: each query's name, words, SQL and parameters. Never a value, a result, a password or a host. It approves nothing |
| `descriptions.json` | Your descriptions and guidance. It shares nothing by itself |
| `approvals.json` | What you approved for programs and Ask, publications included, checked against the system keyring |

[Files and command line](/tabletist/files-and-command-line/) says where.
A library that does not read, or was written by a newer Tabletist, is not
used and never written over: Tabletist says why, and saves nothing until
it reads.

## Limits

- One statement that reads: no write, no `EXPLAIN`, no several statements.
- No named placeholders, no zoned timestamps, no arrays.
- A `decimal` parameter cannot be published on a Files connection yet.
- On SQLite a `decimal` is a 64-bit integer or a binary double, never an
  exact decimal: one that would lose significant digits is refused, and
  sums compare as floating point. On MySQL and MariaDB it needs its
  `CAST(? AS DECIMAL(p,s))`.
- A parameter's choices are set in `queries.json`, not in Details….
- Shell completion does not complete query names.
- A change to `queries.json` made outside Tabletist is found at the next
  save, as a conflict, and not before.
- Quick open does not list saved queries: the sidebar does.
