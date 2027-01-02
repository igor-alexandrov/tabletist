---
title: Agents
description: Let scripts and coding agents such as Claude Code, Codex and Cursor read the databases you choose, run only the queries you published, or propose changes you approve, through the tabletist command line, and see and stop what they do.
---

Tabletist can let scripts and coding agents, such as Claude Code, Codex
and Cursor, read the databases you choose, or run only the
[queries you published](/saved-queries/) on them. They ask
Tabletist with the
[`tabletist` command line](/command-line/), and Tabletist runs
the query on your saved connection, with that connection's own login and
its limits. Passwords stay in the system keyring, or come from the
connection's
[password command](/connections/#a-password-from-a-command),
and never reach the agent.

Programmatic access works on Linux, macOS and Windows. Agents that were
set up with Tabletist's MCP server, `tabletist mcp`, keep working: see
[MCP, the legacy integration](#mcp-the-legacy-integration).

Tabletist cannot tell whether a person or an agent ran a command: it
gives both the same rights, which are an agent's.

## What an agent can do

An agent reads with these commands:

| Command | What it does |
| --- | --- |
| `tabletist connections` | Lists the connections open to programmatic access, with what each is and its limits |
| `tabletist capabilities` | Says what may be done on one connection now |
| `tabletist schemas`, `tabletist tables` | Name a connection's schemas, and its tables and views |
| `tabletist describe` | Describes a table's columns, keys and comments |
| `tabletist search` | Finds tables, views and columns by a piece of their name |
| `tabletist query` | Runs one `SELECT`, `WITH … SELECT`, `VALUES` or `EXPLAIN` of one, and returns its rows |
| `tabletist queries` | Lists the queries you published on a connection, or shows one: its parameters, columns and revision |
| `tabletist run` | Runs a published query with typed values: never a statement of its own |
| `tabletist keys`, `tabletist inspect`, `tabletist ttl` | List the [Redis keys](/command-line/#redis-keys) you chose, and read one: its type, length, expiry and, where you let them, a part of its value |

[Command line](/command-line/) has each command's options and
answers.

On PostgreSQL, MySQL, MariaDB, SQLite and Files connections every read
runs in a read-only transaction that is rolled back; on BigQuery it runs as
a query job, which has no transaction, is billed as any query is, and has
no `EXPLAIN`. `tabletist capabilities` says which for each connection
(`execution`), and what the agent may do on it now. Every
read keeps to the connection's limits:
rows per answer and a statement timeout. Tabletist checks each statement
before it runs. A statement that would write, lock or change the schema is
refused, and so are several statements at once and `COPY`. An agent sees
what the connection's database user can see, and never more. You can
also [hide tables](#hide-tables) from them.

A view runs what its definition calls. A query that reads a view calling
a function an agent may not call, directly or through other views, is
refused, on every connection: `pg_sleep`, `pg_advisory_lock`,
`set_config`, `query_to_xml` and the like on PostgreSQL, and `sleep`,
`get_lock`, `load_file` and the like on MySQL and MariaDB. Tabletist
finds such a view by its name, so a query that only uses that name, for
a column or a table elsewhere, is refused too.

On PostgreSQL every view of the database is checked, those in
`information_schema` too. PostgreSQL's own views in `pg_catalog` are not
affected. A function your users wrote whose name has capital letters is
not looked for in a view, as an agent may call such a function itself.

On MySQL and MariaDB, a query that reads a view whose definition the
connection's user may not see is refused too: grant that user `SHOW
VIEW` on it, and agents can read it. The views MySQL and MariaDB make for
themselves (`sys` and the rest) are not affected.

On MySQL and MariaDB, a view the database runs with its creator's rights
(`SQL SECURITY DEFINER`, made by another user) can read tables and views
the connection's user may not see, and what those call cannot be seen.
Such a view is refused when it reads anything the user may not see. That
includes a view made to give a user rows from tables it may not read
itself: agents cannot read it. Grant the user `SELECT` on what the view
reads, or make the view `SQL SECURITY INVOKER`, and agents can read it.

Agents never write. Where you let them, they can propose a change to the
rows of a table you chose, with `tabletist propose`, and `tabletist
proposal` says where it stands: nothing is written until you approve it
in Tabletist, and nothing but you approves it. Proposals are off on
every connection until you turn them on for it. See
[Proposed changes](/proposed-changes/).

## Access levels

Each connection has one of three levels for programs:

| Level | Programs may |
| --- | --- |
| **Off** | Nothing: the connection does not exist to them |
| **Published queries** | See the connection in `tabletist connections`, and list, inspect and run the [queries you published](/saved-queries/) on it. Nothing else: no schema, no description, no statement of their own |
| **Read** | Everything above, and read with statements of their own: list, describe, search and `query` |

Give a connection the least an agent needs. Where it needs a few known
reports, publish them and set **Published queries**: the agent runs what
you approved, with typed values, and never writes its own SQL there. A
command on such a connection that is not about its published queries is
refused `operations_only`, and the agent is told to ask you rather than
look for another way.

Only the command line of this version sees a connection at **Published
queries**. MCP and an older command line see the **Read** connections
alone, as before, and a **Published queries** one is unknown to them.

A Files connection attaches a saved connection for programs only where
that one is at **Read** and hides and masks nothing.

A Files or BigQuery connection cannot keep tables hidden or columns
masked: while its settings or a rule hide or mask anything, agents may not
query it, and on BigQuery not list or describe it either. A Files
connection still lists its other tables, but no view and nothing of an
attached PostgreSQL or MySQL connection.

### Redis

A Redis connection has levels of its own: **Off**, **Names**, and **Names
and values**, for the keys that begin with the prefixes you choose, in one
database. Each needs your confirmation, and **Keep all** never gives it.
See [Let programs read keys](/connections/#let-programs-read-keys). MCP,
the standalone command line and an older command line see no Redis
connection.

### ClickHouse

A [ClickHouse connection](/connections/#clickhouse) has two levels, **Off**
and **Read**, and starts at **Off**. At **Read** the command line, through
the app or its background service, lists its tables and runs one statement
at a time that reads. MCP and the standalone command line see
no ClickHouse connection. There are no published queries or
proposed changes on one.

A program reads less than you do in the SQL editor:

- **Only tables that hold their own rows:** the `MergeTree` family, `Log`,
  `TinyLog`, `StripeLog` and `Memory`. Views, materialized views,
  dictionaries, and tables that read from elsewhere (`Distributed`, `Merge`,
  `Buffer`, `URL`, `S3` and the like) are listed and described, and a query
  that reads one is refused.
- **No system tables** except `system.one`, and no table function but those
  that make rows, such as `numbers`.
- **One `SELECT`**, with `WITH`, joins and subqueries, or an `EXPLAIN` of
  one, calling [functions on a list](/sql-editor/#sql-on-clickhouse). No
  `SETTINGS` and no `FORMAT`.

Hidden tables and masked columns cannot be kept there. While a rule of your
administrator's hides or masks anything on the connection, programs are
refused everything on it, and are not told which table or column it was.

Programs need ClickHouse 24.10 or later, and a user that the server shows
the whole of each table they read. `SELECT` on a table gives that; a user
with `SELECT` on some columns alone needs `SHOW COLUMNS` on the table too.
Without it the query is refused, because Tabletist could not tell what the
other columns compute.

Row policies and grants on the server hold for programs as they do for you.
To leave a table out, give the connection a ClickHouse user without the
right to read it.

## Turn it on

Programmatic access is off until you turn it on, in either place:

- **Settings › Agents & CLI**: the **Allow programmatic access** switch.
- A connection's Agents tab, while access is off: **Turn on**.

It runs only while Tabletist is open, or while the
[background service](/command-line/#the-background-service) runs, which you
start or have [start at login](/command-line/#start-at-login), and only on
this computer: a command reaches the running app through
a socket, or on Windows a named pipe, private to your account. Nothing
listens on the network. Turning the switch off ends every session until you
turn it on again.

Once it is on, commands see the connections set to **Read**.
[Check access](#allow-a-connection) first, especially for Files
connections, which usually start with **Read**. Access is configured
separately for each connection.

## Connect an agent

**Settings › Agents & CLI** has what an agent needs, under **Command line**
and **Coding agents**:

- The commands an agent runs, with the program named as your shell finds
  it: `tabletist`, or its whole path where `tabletist` on your `PATH` is
  not this app.
- **Copy agent instructions** copies a few lines to paste into your
  project's agent instructions (`AGENTS.md`, `CLAUDE.md` or the like).
  They tell the agent which commands to run, and to respect a refusal.
- **Test command line** runs `tabletist doctor`, as a terminal would, and
  says whether the program reached Tabletist and how many connections it
  can see, or what to do. It runs no query.

An agent that runs shell commands needs nothing else. To teach it more,
install the [Tabletist skill](/mcp-migration/#the-skill).

On macOS the program is inside the app:
`/Applications/Tabletist.app/Contents/MacOS/tabletist`. On Windows it is
`tabletist.com`, beside `tabletist.exe`, where the installer put it, in
quotes where the path has a space. Copy gives the one your Tabletist
needs. [Where the program is](/command-line/#where-the-program-is)
has the rest.

:look[In the Omarchy look, `y` on the Agents & CLI pane copies the agent instructions, and :key[Enter] on **test command line** tests it.]{omarchy all}

### MCP, the legacy integration

Tabletist's MCP server is deprecated. An agent set up with it keeps
working, with the same access: it runs `tabletist mcp`, which talks to
the running app as a command does. **Settings › Agents & CLI**, under
**Coding agents**, has the [migration guide](/mcp-migration/),
which says how to move an agent to the command line.

Over MCP an agent has three tools: `list_connections` (as `tabletist
connections`), `describe_schema` (as `tabletist tables` and `tabletist
describe`) and `run_query` (as `tabletist query`). MCP proposes no
changes: only the command line does. To set one up still:

- **Claude Code**: `claude mcp add tabletist -- tabletist mcp`
- **Cursor**: an entry under `mcpServers` in `~/.cursor/mcp.json`, or in
  `.cursor/mcp.json` in a project:

  ```json
  {
    "mcpServers": {
      "tabletist": { "command": "tabletist", "args": ["mcp"] }
    }
  }
  ```

- **Other**: any agent that starts an MCP server over stdio runs the
  command `tabletist mcp`.

## Allow a connection

Every connection starts with agents **Off**: they do not see it at all.
A new Files connection is the exception: it starts with **Read**, or
with **Off** on production. Through a Files connection agents also read
the saved connections it attaches, but only those whose own access is
**Read** with no hidden tables and no masked columns, and under the
least rows per answer and statement timeout of the Files connection's
and theirs. **Read** lets agents read a connection, and **Published
queries** lets them run only what you published on it. Set the level in
any of these places:

- In Connections: :look[a row's "…" menu, or `a` on a row in the Omarchy look.]{all}:look[a row's "…" menu.]{mac win linux}:look[a row's "…" menu, or `a` on a row.]{omarchy}
- In the connection's form: its **Agents** section, which also has the
  rows per answer and the statement timeout.
- In the connection's Agents tab, while it says agents can't use it:
  **Allow agents…**, which opens that section with **Read** chosen.

[Connections](/connections/#agents) describes the
section.

## Hide tables

A connection can keep some of its tables from agents. In its form's
**Agents** section, set **Tables**:

- **All**: agents may read every table. This is where every connection
  starts.
- **All except**: every table but the ones you list.
- **Only**: the ones you list and no others. A table made later is hidden
  too, until you list it.

**Add table…** takes a table's name, `customers`, or with its schema,
`sales.customers`; a name without a schema is that table in every
schema. While a window of the connection is open, it lists the tables
that window's sidebar has loaded as you type. A listed name that the
loaded schemas show is not a table is marked **not in this database**:
one whose schema is loaded and has no such table, one whose schema the
database does not have, or, for a name without a schema, one that no
schema has once every schema is loaded. What the sidebar has not loaded
is not known, and not marked.

What a hidden table hides with it:

- Its rows, and its columns: `tabletist tables`, `describe` and `search`
  leave it out (`describe_schema` over MCP), and the keys
  that point to it or from it.
- A view over it, a materialized view, and a partition or a child table of
  it. On MySQL, a view whose tables the server does not list; on MariaDB,
  one whose definition the server does not show you (without SHOW VIEW)
  or that Tabletist cannot read for its tables.
- The system catalogs (`information_schema`, `pg_catalog`, `mysql`,
  `sqlite_schema` and the rest), while anything is hidden: they describe
  every table. On MySQL and MariaDB, so is a view over one.
- A function your database's users wrote, while anything is hidden: what
  it reads cannot be seen, and a view that calls one is hidden. On
  PostgreSQL, so is a table whose row policy calls one; and while the
  database has an operator, a cast or a type whose function its users
  wrote, every query is refused, as such a function runs without the query
  naming it.

Agents are told the names in the list, so that they know why a table is
missing; they never see what is in it. If a table you hid is renamed or
dropped, agents may not use the connection at all until you take the name
out, or put in its new one: its new name would be hidden by nothing.

Tabletist checks every query before it runs, and asks the database what
the query would read. A function that comes with an extension can still
read a hidden table, and so can a foreign table that points at it. For
strict isolation, give the connection a database user without access to
those tables.

A change in `connections.toml` that hides less, made outside Tabletist,
waits for your answer: see [below](#changes-made-outside-tabletist).
[The connections file](/connections-file/)
has the keys.

## Mask columns

A connection can give agents some columns' names and types, and never
their values. In its form's **Agents** section, **Masked columns** lists
them, and **Add column…** takes a table and a column, `orders.email`, or
with the schema, `sales.orders.email`; one without a schema is that
column of the table of that name in every schema.

While a window of the connection is open, Add column… lists the tables
that window's sidebar has loaded as you type. Choose one and it goes into
the field, `orders.`, and the list shows that table's columns, which
Tabletist asks the window for. A masked column that the loaded schemas
and fetched columns show is not in the database is marked **not in this
database**. What the sidebar has not loaded is not known, and not marked.

What agents get of a masked column:

- `tabletist describe` (`describe_schema` over MCP) gives its name and
  type, marked masked, and leaves
  out its default, its comment and the values it may hold. It leaves
  out the comment of the column's table too, and of a view that reads
  it.
- `tabletist query` (`run_query` over MCP) answers `•••` for every
  value, an empty one too, where a
  query selects the column as it is.
- A query that filters, joins, sorts, groups or computes on it is
  refused, and so is one that does that to any column of the same name in
  any table. So is a view that reads it.

Its partitions and child tables have it masked too, and so does a
generated column of its table. If a masked column is renamed or dropped,
agents may not use the connection at all until you take it out, or put in
its new name: its new name would be masked by nothing.

A function that comes with an extension can still read a masked column.
For strict isolation, give the connection a database user without access
to it.

A change in `connections.toml` that masks less, made outside Tabletist,
waits for your answer: see [below](#changes-made-outside-tabletist).

## See what agents do

Each connection window has an Agents tab for its connection. It opens
from the **Agents** entry at the bottom of the sidebar, from :look[Cmd+Option+A on macOS, Ctrl+Alt+A on Windows, or `ga` and `:agents` in the Omarchy look, from quick open on macOS and Windows]{all}:look[:key[Mod+Alt+A], from quick open]{mac win linux}:look[`ga` and `:agents`]{omarchy}, from Connections, and from
**Show activity** in **Settings › Agents & CLI**. Nothing an agent does opens
it for you.

The tab shows:

- whether agents can reach the connection, and if not, the way to let
  them;
- the agents working on it, each with **Stop session**, and the ones
  working elsewhere;
- the calls they make, as they make them.

**Stop agents here** ends every session on the connection and sets its
access to **Off**, so that an agent that connects again does not see it.

The tab's **Log** view keeps every call: see [below](#the-log).

When an agent connects over MCP, Tabletist tells you: a notification on Linux,
whose **Review** shows the Agents tab, the Dock icon bouncing on macOS,
and the taskbar button flashing on Windows.
**Notify when an MCP agent connects** turns it off. Tabletist does not tell
you of the command line, whose session lasts one command: **Settings › Agents
& CLI** says when the last call came.

## The log

The Agents tab's **Log** view lists every call made from the
[command line](/command-line/) or over MCP, on this
connection or on all of them, the newest first: the time, the agent, the
tool, the statement or the tables asked for, how many rows it returned,
how long it took, and how it ended. Rows themselves are never logged. The
log is read from its file, so it shows past calls with the server off and
with agents' access off. **Settings › Agents & CLI › Keep the activity log**
says for how many days a call is kept. Open it with **Show log** or the
switch at the tab's top:look[, or `l` in the Omarchy look, and `:agents log` from anywhere in the window]{all}:look[, or `l`, and `:agents log` from anywhere in the window]{omarchy}.

A call that brought a statement is in its connection's
[History tab](/sql-editor/#history) too, among what you
ran yourself, marked as an agent's. History keeps none of what the agent
sent: its entry links to the call here, and **Show in Agents Log** opens
this view with the call selected.

### The assistant's requests

Each request to the AI assistant ([Ask](/sql-editor/) in the
SQL editor) is a row of the log too, under the agent **Assistant** and the
tool `ask`, however it ended: answered (**ok**), failed, refused by the
hidden rules, cancelled, or not sent because what it may send changed
while it waited. Its row shows your words; its details show
the statement the assistant suggested, the tables whose columns were sent,
how many other tables' names went beside them, the masked columns, how
many of your descriptions and published queries went, the tokens, the
model and how long it took. The editor's script, the schema's text and
the words of your descriptions are sent with a request but are not
logged.

### Published queries in the log

A published query's calls are logged as `list_queries`, `inspect_query`
and `run_query_operation`, with the query's name, revision and
publication, how it ended and its rows. Never its SQL and never the
values it ran with in a form you can read: the `sql` and `params` fields
are empty. A database's error on one reaches the program and the log as
its code alone.

#### Values of published queries

Without its values a published query's run cannot be
[replayed](#replay-a-call). **Settings › Agents & CLI › Keep published queries'
values** lets the log keep them, for a run whose caller asked for a
reference: encrypted, with a key in the system's keyring, for as long as
the log keeps the call. It is off until you turn it on. The values show in
a replay's tab, and never in the call's details, an export or a request to
the assistant. Turned off, no more are kept, not even those of a run on its
way to the log, the ones kept before cannot be opened, and an open replay
lets go of those it showed.

Turned on in `settings.toml` by hand or by another program, it is held
like any other [change that lets programs do more](#the-approval-record),
and keeps nothing until you keep it in Tabletist.

### Filter the calls

The bar narrows the list: **This connection** or **All connections**, one
agent of those that called or **All agents**, one way a call ended
(**ok**, **refused**, **failed**, **timed out**, **cancelled**,
**stopped**) or **All results**, and **Requests or a reference…**, which finds
the text anywhere in a statement, in the tables asked for, or in what
was searched for, English letters in either case, or the one call with
the reference pasted there. The count then says how many
calls match. :look[In the Omarchy look, `L` switches between this connection and all of them, and `/` opens the other filters over the list, with the keyboard in the search: :key[Tab] moves to the agents and the results, :key[Enter] or :key[Space] picks one, and :key[Esc] closes them and keeps them.]{omarchy all} A line under the
bar says what they are set to.

### Find a call by its reference

A command run with [`--reference`](/command-line/#hand-a-call-to-a-person)
says the reference of its call. Paste it whole in the log's search, and
the list shows that call. Pasting runs nothing. Where the call was made
on another connection, the list says so and offers **Show all
connections**. The other filters still apply, so a call an agent or a
result filters out is not shown. A call the log no longer keeps is not
found.

**Copy reference**:look[, or `Y` in the Omarchy look,]{all}:look[, or `Y`,]{omarchy} in a call's details copies it alone.

### Investigations

Each command is a session of its own. An agent that gave its commands
one label, `--investigation price-check`, has its calls listed together:
**Investigations**:look[, or `i` in the Omarchy look,]{all}:look[, or `i`,]{omarchy} beside **Calls** lists each label with its connection, how
many calls it has and when the last was. Select one to see its calls. The
same label on two connections is two investigations. A label is what the
caller wrote: it says nothing of who called, and gives no access.

### A call's details

A call you select shows its details beside the list: the statement as it
ran, its values, what it returned, the columns that were masked, how it
ran and how long it took, or why it was refused or failed, and how it
came: **Via: command line**, or **Via: MCP (legacy)**. **Open in SQL
editor** puts the statement in a new SQL editor of its connection, in
read-only mode and not run, in a window of that connection on its saved
database: this one for a call on this connection, another that is open,
or one that opens and connects for it. Its values come first, as the log
keeps them, in a comment line each (`-- $1 = 9100000000000000004` on
PostgreSQL, `?1` on SQLite, `? #1` on MySQL), for you to put in its
placeholders. A call on a connection deleted since cannot be opened.
:look[In the Omarchy look `j` and `k` move among the calls, :key[Enter] shows the details, `o` opens the statement, and :key[Esc] closes them.]{omarchy all}

### Replay a call

**Replay…**:look[, or `r` in the Omarchy look,]{all}:look[, or `r`,]{omarchy} in a call's details opens the call in a tab of its own:
the statement, each value with its type, the connection and the agent. It
runs nothing until you press **Run**.

Run asks again as a program would, not as you: through the
connection's access for programs, with the hidden tables, masked columns
and limits you set now, and without your window's session. The rows are
the ones the database has now, so they can differ from the agent's.
Tabletist never kept the agent's. A replay is a call too, and is in the
log as `replay`.

Two kinds of call can be replayed, where the call ended **ok**:

- a `query` whose caller asked for a reference (`--reference`) or gave a
  label (`--investigation`): either is enough;
- a [published query's](/saved-queries/) run whose caller asked for a
  reference, while you let [its values be
  kept](#values-of-published-queries). A label alone is not enough, and
  neither is a reference where you did not turn that on.

Nothing else can: not a proposal, not a request to the assistant, not a
read of [Redis keys](/command-line/#redis-keys), whose names the log never
has. Where a call cannot be replayed, Tabletist says why:

- programmatic access is off, or programs may not read the connection any
  more;
- the connection leads to another database now, or looks for tables in
  other schemas;
- the published query was published again, or withdrawn. Its SQL is not
  shown in any case;
- the log no longer keeps the call, or kept only part of its values;
- the record is not the one Tabletist wrote. Each call that can be
  replayed is sealed with a key from the system's keyring, so a row
  written or changed by another program is never run;
- the window is open beside a [background
  service](/command-line/#the-background-service) without being connected to
  it, or that service is paused. **Settings › Agents & CLI** says which.

With a background service running, the service runs the replay, from a window
it opened itself. On Linux it cannot make that key without asking you, so the
app makes it when it opens with programmatic access on. Calls from before are
in the log, and cannot be replayed.

**Check again**, or opening the call once more, looks again at whether it
can run, and clears the rows of the last run.

**Cancel**, or closing the tab, stops the run at the database.
:look[In the Omarchy look :key[Ctrl+Enter] runs it and :key[Ctrl+C] cancels.]{omarchy all}
Nothing of a replay is saved: it does not come back when Tabletist opens
again, is not in the History tab, and is not sent to the assistant.

**Edit a copy** puts a query's statement in an ordinary SQL editor,
read-only and not run. That editor is yours: it runs on your own session,
is not held to what programs may read, and is saved like any script. The
call's values and its reference are left out, so put your own values in
place of its parameters. **Open in SQL editor** is the other way to an
editor, and does write the values, as comments.

#### From an agent to you

1. The agent looks into a question, with a label and a reference:

   ```sh
   tabletist query "Bookshop · dev" --stdin --params '[20]' --investigation price-check --reference --format json <<'SQL'
   SELECT id, title, price FROM books WHERE price < ? ORDER BY price DESC
   SQL
   ```

2. It tells you what it found, and the `reference` of its answer:
   `call_5f0c2a9be41d4c7ab6d3e8f01927a4bc`.
3. You open the Agents tab's **Log** and paste the reference in the
   search. **Investigations** has the rest of what it asked under
   `price-check`.
4. You select the call, read the statement, and press **Replay…**.
5. You check the statement and its value, `20 · number`, and press
   **Run**.

### Export

**Export…**, at the bar's right,:look[ or `E` in the Omarchy look,]{all}:look[ or `E`,]{omarchy} saves every
call that passes the filters, not only those on the screen, the newest
first as the list shows them. Name the file `.jsonl` (or `.ndjson`) for
JSON Lines, one object a line; anything else is CSV, with a line of the
column names first. Each call has:

| Field | What it is |
|---|---|
| `at`, `at_ms` | When the call came, as RFC 3339 in UTC and in milliseconds since 1970 |
| `session`, `agent`, `project`, `transport` | Who called: the session, the agent as it names itself, its project, and how it connected: `cli` from the command line, `stdio` over MCP, `app` for the assistant |
| `connection_id`, `connection` | The connection, by its id and by its name then |
| `tool`, `sql`, `params`, `request` | What was asked: the statement and its values (as JSON), or the tables asked for. For the assistant's `ask`, `request` is your words, `sql` the suggested statement, and `params` the model, the tables sent, the names beside them and the tokens (as JSON) |
| `result`, `code`, `message` | How it ended, the refusal's code, and its sentence |
| `ran_as`, `rows`, `matched`, `columns`, `bytes`, `masked`, `took_ms` | How it ran, what it returned, the columns masked (as JSON), and how long it took |
| `reference`, `investigation` | The call's reference and its label, where it has them |

A field a call has not is empty in CSV and `null` in JSON Lines. The file
is readable by your account alone, as the log is: its statements and
values can hold data.

## The approval record

What programs may do is what you approved in Tabletist, and no more.
Tabletist's settings files say what you *ask* for; a record of what you
*approved*, `approvals.json`, says what may be done, and programs get the
least of the two. The record holds programmatic access's switch, each
connection's level with the target, hidden tables, masked columns and
limits you approved it with, the [Redis keys](/connections/#let-programs-read-keys)
you confirmed and the server and database you confirmed them for, each
publication, each description you shared, and Ask's switch for each
connection.

Only Tabletist's window writes the record, from what you saw on screen:
turning access on, a level, a hidden table, a masked column or a limit set
in the app, publishing, sharing a description, **Keep** in a held-changes
bar or the review. Each write is anchored in the system keyring (the
macOS Keychain, Windows' Credential Manager, or the Secret Service on
Linux): a digest of the record and a count of its writes. Before it
serves anything, Tabletist checks the record against that anchor. A
record that does not match, whether edited, restored from a backup,
copied from another computer or left half written, gives programs
nothing until you review it.

Taking access away is never held: a lower level, a withdrawn publication
or a description unshared applies at once, whether or not the record can
be written then, and is never given back by a later start.

### Review programmatic access

**Review programmatic access** lists what Tabletist's files give programs
that you have not approved: each connection with its level, its target in
words (engine, host or file, database, user, the SSH route with its user,
port and key file's path, and where each password comes from), its hidden tables,
masked columns and limits, and its publications; and the switch. Keep one,
**Keep all**, or **Turn off**. It opens by itself at a start that finds
something waiting for it, and from **Settings › Agents & CLI**:look[ (Cmd+Option+Shift+A on macOS, Ctrl+Alt+Shift+A on Windows and Linux, `:review` in the Omarchy look)]{all}:look[ (:key[Mod+Alt+Shift+A])]{mac win linux}:look[ (`:review`)]{omarchy}.

A connection's grants are held, and programs get none of them, where:

- its target changed: the host, port, database, file, user, the SSH
  host, port, user or key file, where a password comes from, or a
  connection it attaches;
- it hides fewer tables or masks fewer columns than you approved;
- a file turns access on for a connection you have not approved.

Where a file asks for a higher level or larger limits than you approved,
programs get the approved level and limits until you keep the change.

A Redis connection whose files ask for keys you have not confirmed is
listed with its prefixes, its limits and why it is not in force: you have
not confirmed it, the administrator's policy lets none of it through, or
the keyring did not answer. Its **Review…** opens the confirmation, which
alone gives it. Another server, database, user, TLS file or route takes
the keys back, and pointing the connection back does not return them.

A SQLite file named by a relative path, such as `shop.db`, is never
given to programs: which file it opens depends on the folder Tabletist
started in. Give its full path, then keep it.

### After upgrading

The first start of this version finds no approval record, so nothing is
approved yet: programs get nothing, and the review opens with every
connection your files open to agents. Keep what you want; a **Read**
connection you keep works as it did before. Until you keep it, commands
are told no connection is open to them.

Where you turned on **Keep published queries' values**, an older
Tabletist that reads the approval record does not know that entry. It
takes the record as unreadable, gives programs nothing, and asks you to
review access again. Turn the setting off before you go back to an older
version. The log of calls stays readable to it.

An older Tabletist opened after this one reads `agents_shown.json`, which
this version writes from the approved record, and holds what that holds.
A `connections.toml` with a **Published queries** level says `version =
13`, which an older Tabletist refuses to read rather than take for
another level, one that asks for Redis keys says `version = 15`, and a
record that holds some is one an older Tabletist gives programs nothing
from.

### Without a keyring

Where the system keyring does not answer, as on Linux without a Secret
Service, the record cannot be checked. The review then opens at every
start with nothing ticked, and what you keep lasts until Tabletist quits.
Nothing is written, and publishing waits for the keyring. Redis keys
cannot be confirmed without it, not even until Tabletist quits. The
[background service](/command-line/#the-background-service) does not serve
then: what was kept for one run of a window is not its to serve. Started by
hand it ends, and [started at login](/command-line/#start-at-login) it stays
paused, as with a keyring that is locked.

### What it protects against

The record and its anchor protect against programs and coding agents
that can write Tabletist's files but cannot reach your keyring (most
agents' sandboxes keep their writes to a project and reach no keyring),
against files synced, copied or restored from elsewhere, against files
left half written, and against mistakes.

They do not protect against a program that runs as you with all your
rights. On Linux an unlocked Secret Service gives any of your programs
every item in it; on macOS the item names Tabletist, and another program
has to ask you first; on Windows the Credential Manager gives your
programs every item. Such a program can also read the key the command
line proves itself with, and your saved passwords. That boundary is the
operating system's: for a program you do not trust, use another account,
or a database user that can read only what it may.

The [background service](/command-line/#the-background-service) serves what
the record holds, and cannot add to it. Only a window it opened itself can
approve a proposed change, over a connection that has no name and no key
other programs could use. That does not stop a program with all your rights:
it could press the buttons for you, or read another program's memory, as it
can with an open Tabletist.

Nothing is guessed from where a command comes from: a terminal, a
client's name, a project or an environment variable gives it nothing more.

What lets programs propose changes is kept in the record too, and only
its own confirmation, **Let programs propose changes to these tables**,
keeps it: **Keep all** and **Keep** do not. A file that asks for
proposals gets none until you confirm it, and without a keyring
proposals are off. The record does not stop a program with your rights,
nor a change to the table between your review and saving, which
Tabletist finds and writes nothing:
[What it protects against](/proposed-changes/#what-it-protects-against).

## Changes made outside Tabletist

Agents cannot change Tabletist's files through the command line or MCP.
A program that edits
`settings.toml` or `connections.toml` to let agents do more gets nothing
of it until you keep it in Tabletist: see
[The connections file](/connections-file/#agent-access-changed-outside-tabletist)
and [the approval record](#the-approval-record).

:look[The Omarchy look's keys for the Agents tab and the Settings screen are in [Keyboard shortcuts](/keyboard-shortcuts/#the-agents-tab).]{omarchy all}
