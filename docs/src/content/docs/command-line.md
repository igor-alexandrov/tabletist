---
title: Command line
description: Read the connections you open to agents from a terminal or a script with tabletist connections, tables, describe and query, through the running app and with an agent's rights.
---

The `tabletist` program that opens the window also reads your databases
from a terminal: it lists the connections you opened to agents, their
schemas and tables, describes a table, and runs a query. A shell script
can pipe its answer to `jq` or a spreadsheet, and a coding agent that runs
shell commands can use it beside, or in place of, [MCP](/tabletist/agents/).

```sh
tabletist connections
tabletist tables "Bookshop · production" --schema public
tabletist describe "Bookshop · production" public.orders
tabletist query "Bookshop · production" 'SELECT count(*) FROM orders'
```

Each command asks the Tabletist that is running, as an agent does. It
reads no password, opens no database and reads no file of Tabletist's
itself: the app opens the connection with its saved login, runs the
statement with an agent's rights and limits, and writes the call to its
[log](/tabletist/agents/#the-log). So:

- Tabletist has to be running, with agents on.
- A command sees the connections agents may use, and nothing more:
  whatever the connection lets you do in the app, it reads only, and
  never what is [hidden](/tabletist/agents/#hide-tables) or
  [masked](/tabletist/agents/#mask-columns).

## Get started

1. Turn agents on: **Settings › Agents**, **Let agents use Tabletist**.
2. Allow a connection: its Agents tab, access **Read**. See
   [Allow a connection](/tabletist/agents/#allow-a-connection).
3. In a terminal:

   ```sh
   tabletist connections
   ```

   ```
   name                  │ engine     │ environment │ rows │ timeout │ guards
   ──────────────────────┼────────────┼─────────────┼──────┼─────────┼─────────────────
   Bookshop · dev        │ SQLite     │ dev         │  500 │ 10 s    │
   Bookshop · production │ PostgreSQL │ production  │  500 │ 10 s    │ hidden or masked
   ```

### Where the program is

Fedora's package, the Homebrew formula and the release archive installed
as [Download](/tabletist/download/) says put `tabletist` on your `PATH`.
Otherwise name the program by its whole path, or put its folder on your
`PATH`:

| Installed from | The program |
| --- | --- |
| The DMG, or Homebrew's cask (macOS) | `/Applications/Tabletist.app/Contents/MacOS/tabletist` |
| The installer (Windows) | `%LOCALAPPDATA%\Programs\Tabletist\tabletist` |
| The `.zip` (Windows) | `tabletist` in the folder you extracted |
| The AppImage (Linux) | The AppImage itself: `./tabletist-<version>-x86_64.AppImage connections` |

On Windows the folder holds two programs: `tabletist.exe`, the window,
and `tabletist.com`, for a console. Typed without its ending, as
`tabletist`, the Command Prompt, PowerShell and Windows Terminal run
`tabletist.com`, which writes the answer there, and which the console waits
for and takes the exit code of. With no command it opens the window. Name
`tabletist.com` where a program asks for a path with its ending; one that
runs `tabletist.exe` and reads it through a pipe, as an agent does with
`tabletist mcp`, gets its answer and its exit code too, and no console.

## Connections

A connection is called by the name `tabletist connections` lists, which
is the one agents use: its name and its environment, as in
`Bookshop · production`. Where two connections would be called the same,
each has the start of its id after it, as in
`Bookshop · dev (1f0c2a9e)`. Quote a name that has spaces in it. A
name is matched exactly. A connection that is not open to agents is not
listed, and naming it is answered as naming one that does not exist.

```sh
tabletist capabilities "Bookshop · production"
```

`capabilities` says what you may do on a connection now, and its limits:

```
name              Bookshop · production
engine            PostgreSQL
environment       production
access            read
execution         read_only_transaction
parameters        $1, $2
list_schemas      yes
list_tables       yes
describe_tables   yes
query             yes
parameters_bound  yes
explain           yes
write             no
rows              500
timeout_seconds   10
hidden            audit_log
masked            customers.email
```

What each engine can do:

| Engine | Parameters | `EXPLAIN` | Hidden and masked | How a query runs |
| --- | --- | --- | --- | --- |
| PostgreSQL | `$1`, `$2` | Yes | Kept | Read-only transaction, rolled back |
| MySQL, MariaDB | `?` | Yes | Kept | Read-only transaction, rolled back |
| SQLite | `?` | Yes | Kept | Read-only transaction, rolled back |
| Files (DuckDB) | `?` | Yes | No query while anything is | Read-only transaction, rolled back |
| BigQuery | `?` | No | Nothing while anything is | A query job, with no transaction |

A BigQuery query is a job like any other, billed for the bytes it scans.
Redis connections are never open to agents, and are not listed.

## Schemas and tables

```sh
tabletist schemas "Bookshop · production"
tabletist tables "Bookshop · production"
tabletist tables "Bookshop · production" --schema sales
tabletist describe "Bookshop · production" orders
tabletist describe "Bookshop · production" sales.customers
```

`tables` lists the connection's own schema without `--schema`: on
PostgreSQL usually `public`, on SQLite `main`. A hidden table is not
listed, and describing one is refused. A masked column is described
without its default, the values it may hold and its comment.

## Queries

```sh
tabletist query "Bookshop · production" 'SELECT id, title FROM books ORDER BY id'
tabletist query "Bookshop · production" --file report.sql
echo 'SELECT 1' | tabletist query "Bookshop · production" --stdin
```

The statement comes from the argument, from `--file`, or from
standard input with `--stdin`: one of the three. It is one `SELECT`,
`WITH … SELECT`, `VALUES` or `EXPLAIN` of one, as for an agent: a
statement that would write, several statements, and what reads a hidden
table are refused before anything runs. A masked column may be selected
as it is, and its every value answers `•••`; a statement that filters,
joins, sorts or computes on one is refused.

### Parameters

Values go apart from the statement, in `--params`, a JSON array of
strings, numbers, `true`, `false` and `null`, in the order of the
statement's placeholders. The database binds them: nothing is written
into the statement.

```sh
tabletist query "Bookshop · production" \
  'SELECT * FROM orders WHERE customer_id = $1 AND placed_at > $2' \
  --params '[42, "2026-01-01"]' --format json
```

PostgreSQL's placeholders are `$1`, `$2`; the others' are `?`. A whole
number past 64 bits goes as a string.

### Limits

`--limit` asks for fewer rows than the connection allows, and `--timeout`
stops the statement sooner, in seconds. Neither can ask for more than the
connection's own limits, which you set on its Agents tab, and which an
[administrator's policy](/tabletist/administrator-policy/) may lower.

```sh
tabletist query "Bookshop · production" 'SELECT * FROM orders' --limit 20 --timeout 2.5
```

An answer is also kept under 256 kB, and a text longer than 2,000
characters is cut, as an agent's is. The answer says so.

### Stop a query

Ctrl+C stops the command, and Tabletist has the database stop the
statement. So does a command that ends any other way, closed or killed:
nothing it started goes on running.

## Formats

`--format` takes `table`, `json`, `jsonl` or `csv`. A command writes a
table to a terminal and JSON to anything else, a pipe or a file, so a
script always reads JSON unless it asks for another. The answer alone goes
to standard output; what went wrong goes to standard error.

### JSON

```sh
tabletist query "Bookshop · dev" 'SELECT id, title, price FROM books LIMIT 2' --format json
```

```json
{"columns":[{"kind":"numeric","name":"id","type":"INTEGER"},{"kind":"text","name":"title","type":"TEXT"},{"kind":"numeric","name":"price","type":"NUMERIC(10, 2)"}],"row_count":2,"rows":[[1,"The Salt Road",18.5],[2,"A Field Guide to Fog",24.0]],"took_ms":1,"truncated":false}
```

| Field | What it is |
| --- | --- |
| `columns` | Each column's `name`, its `type` as the database names it (left out where it names none), its `kind` (`numeric`, `text`, `json`, `temporal`, `binary`, `bool` or `other`), and `masked: true` for a masked column |
| `rows` | Each row as an array, in the columns' order: two columns of one name both keep their values |
| `row_count` | How many rows there are |
| `truncated` | Whether rows were left out |
| `truncated_by` | Why, when they were: `row_limit` (the limit) or `size` (the 256 kB) |
| `took_ms` | How long the statement took, in milliseconds |

A value is written as:

| Value | In JSON |
| --- | --- |
| NULL | `null` |
| A whole number | A number, every digit of it |
| A decimal, or a whole number past 64 bits | A string with every digit, in a `numeric` column |
| A floating-point number | A number; `"NaN"`, `"Infinity"` or `"-Infinity"` where JSON has none |
| A date or a time | A string, as the database writes it |
| A text over 2,000 characters | `{"cut": "its start", "characters": its length}` |
| Bytes | `{"binary_bytes": how many}`: select `encode(col, 'hex')` or `hex(col)` for the bytes |
| A masked column's value | `"•••"` |

JavaScript reads a number past 2⁵³ less exactly than it is written; the
digits are all there for a reader that keeps them.

The other commands write the entries MCP's `list_connections` gives, with
their `limits`, and the schemas, tables and descriptions under their own
names.

### JSON Lines

For a query: a first line with `columns`, then one array per row, then a
last line with `row_count`, `truncated` and `took_ms`, and `truncated_by`
where rows were left out. A
row is an array and the first and last lines are objects, so
`jq -c 'select(type == "array")'` reads the rows alone. The other commands
write one object per connection, schema, table or column.

### CSV

A line of the column names, then a line per row, as RFC 4180 has it, with
line feeds between them. A field with a comma, a quote or a line end is
quoted, its quotes doubled. NULL is an empty field and an empty text is
`""`. Bytes are `[binary N bytes]`, and a cut text is its start. CSV has
no room for the rest: that rows were left out, or texts cut, is said on
standard error. `describe` writes a column's possible values as a JSON
list.

Each value is written as the database has it, so a text that begins with
`=`, `+`, `-` or `@` is that text. A spreadsheet may read such a value as
a formula when it opens the file: import it as text, or read the JSON
where the data is not yours.

### Table

For a person: aligned columns, NULL as `NULL`, and the row count and time
under them. A value longer than 60 characters ends in `…` here only. A
line end, a tab or any other control character is shown as its escape
(`\n`), so a value cannot move the cursor or change the colours. The
header is bold and NULL dim on a terminal, unless `NO_COLOR` is set.

## In scripts

```sh
# How many orders, as a number.
tabletist query "Bookshop · production" 'SELECT count(*) FROM orders' \
  --format json | jq '.rows[0][0]'

# Every table's name, one a line.
tabletist tables "Bookshop · production" --format jsonl | jq -r .name

# A report to a spreadsheet.
tabletist query "Bookshop · production" --file monthly.sql --format csv > monthly.csv

# Stop at the first failure, and say with which code.
tabletist query "Bookshop · production" --file check.sql --format json > out.json
status=$?
if [ "$status" -ne 0 ]; then
  echo "check failed with $status" >&2
  exit "$status"
fi
```

A reader that stops early, as `head` does, ends the command quietly, with
status 0.

## For coding agents

An agent that runs shell commands, such as Claude Code, can use the
command line without an MCP server. Tell it, in your project's
instructions, for example:

```md
To read the database, use the `tabletist` command:
- `tabletist connections --format json` lists the connections.
- `tabletist describe <connection> <table> --format json` describes a table.
- `tabletist query <connection> '<sql>' --params '<json array>' --format json`
  runs one read. Put values in --params, never in the SQL.
```

It has the same rights an agent has over MCP, and its calls are in the
same log, marked as the command line's.

## Exit codes

| Code | Meaning | Error codes |
| --- | --- | --- |
| 0 | Success | |
| 1 | Tabletist's answer could not be read, or the connection to it broke | `transport`, `internal` |
| 2 | Invalid arguments | `invalid_arguments`, `invalid_params`, `too_large` |
| 3 | Tabletist is not running, agents are off, or it could not be reached | `not_running`, `not_proven`, `endpoint_busy`, `no_answer`, `app_too_old` |
| 4 | No connection, schema or table of that name that you may use | `unknown_connection`, `unknown_schema`, `unknown_table` |
| 5 | Refused: not a statement an agent may run, or it reads what is hidden or masked | `not_read_only`, `too_many_statements`, `not_allowed`, `table_hidden`, `masked_column_used`, … |
| 6 | The database refused the statement | `query_failed` |
| 7 | The statement ran past its time | `timeout` |
| 8 | Cancelled, or stopped in Tabletist | `cancelled`, `server_stopped` |
| 9 | The connection could not be opened, or another call was using it | `connection_unavailable`, `busy` |
| 130 | Ctrl+C | |

The error goes to standard error. With `--format json` or `jsonl` it is
JSON:

```json
{"error":{"code":"unknown_connection","message":"No connection named Bookshop. `tabletist connections` lists the names."}}
```

and otherwise a line:

```
tabletist: No connection named Bookshop. `tabletist connections` lists the names. (unknown_connection)
```

The codes never change; the sentences may. A database's own error says
what the database said, as it does to an agent; Tabletist's log keeps only
its code.

## Completions

```sh
tabletist completions bash > ~/.local/share/bash-completion/completions/tabletist
tabletist completions zsh > "${fpath[1]}/_tabletist"
tabletist completions fish > ~/.config/fish/completions/tabletist.fish
tabletist completions powershell >> $PROFILE
```

They complete the commands and their options. Connection names are not
completed: that would ask the running app on each press of Tab.

## Security

- A command has an agent's rights and no more. A connection you may write
  to in the app is read only here, and there is no option, variable or
  name that changes that. A command line with more rights would need its
  own way of saying who you are, which this version does not have.
- Everything an agent may not do, a command may not do either: your
  [hidden tables](/tabletist/agents/#hide-tables),
  [masked columns](/tabletist/agents/#mask-columns), limits, and the
  [administrator's policy](/tabletist/administrator-policy/).
- It reaches the app the way `tabletist mcp` does: a socket, or on
  Windows a named pipe, private to your account, and a key each side
  proves it holds. Nothing listens on the network.
- Turning a connection's access **Off**, or agents off, applies at once:
  a query already running on that connection is stopped, and the next
  command does not see it.

## Activity

Each command is a call in the connection's Agents tab and in its
[log](/tabletist/agents/#the-log), as an agent's is, under the agent
**tabletist CLI**, with its project (the folder it ran in). A call's
details say **Via: command line**, and an agent's over MCP **Via: MCP**.
The log's `transport` field is `cli` for the command line, `stdio` for
MCP and `app` for the assistant. Its tools are `list_connections`,
`connection_capabilities`, `list_schemas`, `list_tables`,
`describe_table` and `run_query`. A command's session lasts one command,
and Tabletist does not notify you of it as it does of an agent.

## Troubleshooting

| It says | Do this |
| --- | --- |
| `not_running` | Open Tabletist, and turn agents on in **Settings › Agents** |
| `app_too_old` | The Tabletist running is older than this `tabletist`: quit it and open it again, after an update |
| `unknown_connection` | Run `tabletist connections` for the names, and quote one with spaces. A connection whose access is **Off** is not listed |
| `connection_unavailable` | Tabletist could not open the connection without you: a password asked for each time, a locked keyring, or an SSH host not trusted yet. Open it in Tabletist to see why |
| `busy` | Another call was using the connection for as long as this one could wait: try again |
| `table_hidden`, `masked_column_used` | The connection's Agents tab, or the administrator's policy, keeps it from agents |

The commands work on Linux, macOS and Windows: on Windows, from
`tabletist.com` ([Where the program is](#where-the-program-is)).
