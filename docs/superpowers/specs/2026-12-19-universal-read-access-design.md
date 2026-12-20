# Universal read access, phase 1: a command line beside MCP

The ask: a person configures a connection once in Tabletist, and then reads
it from the desktop, from a terminal, and from coding agents. Phase 1 adds
a command line (`tabletist connections`, `schemas`, `tables`, `describe`,
`capabilities`, `query`, `completions`) that goes through the same
restricted agent access the MCP server uses, through the running app, and
shows in the same Agents activity and log.

This document records what exists, what changes, and why. The plan that
carries it out is `docs/superpowers/plans/2026-12-19-universal-read-access.md`.

## What exists (read from the code, 2026-12-19)

- `tabletist mcp` (`crates/tabletist-core/src/relay.rs`) is a relay: it
  reaches the running app at its endpoint (`crate::endpoint`), a socket in
  `AppDirs::agents_dir` on Linux and macOS and a named pipe on Windows whose
  name is written there, proves it holds the key beside it (HMAC challenges
  both ways, the `Hello`, `Answer::Prove`, `Reply`, `Answer::Ok` lines), and
  then copies bytes. The MCP protocol lives in the app.
- The app's listener (`backend/agents/listen.rs`) greets each connection,
  counts sessions (32 at most), and hands the stream to
  `tabletist_mcp::Server::serve`, which runs the SDK (`protocol.rs`).
- `tabletist_mcp::Server` keeps the open sessions (`Live`), a `Stop` per
  session and per call (a cancellation token with the reason it ended),
  the log of calls (`Log`, a SQLite file with retention) and a broadcast of
  each call, which the backend relays to the app (`AgentsEvent::Called`).
- The tools (`tools/connections.rs`, `schema.rs`, `query.rs`) do two
  things at once: the operation (find the connection by its listed name,
  open a session through the `Gateway`, read the hidden and masked
  catalog, check the statement with `tabletist_db::agent::check_read`, run
  it with `Session::read`, bound it by the connection's time) and the MCP
  answer (JSON, kept under 256 kB, texts cut at 2,000 characters).
- `AppGateway` (`backend/agents.rs`) is the only thing that opens a
  database for an agent. It is given the policy by the app
  (`App::send_agents_policy`): the saved connections with access Read,
  their names (`agent_names`: name, environment, and an id where two would
  share one), limits, the person's hidden and masked lists, the
  administrator's rules (`managed`), Files attachments with the least
  limits of what they attach, and changes made outside the app held back
  until the person answers (`agents_shown`). Redis is left out. Every
  session opens read-only at the database; secrets come from the keyring
  quietly, or a password command, never a prompt.
- The global switch (`settings.mcp_enabled`, and the administrator's
  `server_allowed`) starts and stops the server: with it off, nothing
  listens, and the relay says Tabletist is not running or agents are off.
- The built-in assistant writes its requests to the same log with
  transport `app` and tool `ask`. MCP sessions are `stdio`.
- Engines: PostgreSQL, MySQL (MariaDB through the same driver) and SQLite
  run an agent's read in a read-only transaction that is rolled back, with
  the database's own statement timeout; Files (DuckDB) does too, over its
  own views of the files, and refuses every read while anything is hidden
  or masked (`Refusal::NotKeptOnFiles`); BigQuery runs a query job, which
  has no transaction, and its `run_read` ignores the sources. Its
  `agents_catalog` is unsupported, so `describe_schema` fails closed, but
  **`run_query` on a BigQuery connection that a rule hides tables on runs
  anyway**: fail open. This phase closes it.
- `run_query`'s description says every read runs "in a read-only
  transaction that is rolled back". Not so on BigQuery.

## Decisions

### 1. The shared access layer stays in `tabletist-mcp`

The crate is already the agent access service: the gateway, the session
accounting, the stops, the log and the refusals have nothing of MCP in
them; only `protocol.rs` names the SDK. A new crate would move all of that
and change nothing in what it does. So:

- `tabletist_mcp::access` (new, `pub(crate)` operations, public types):
  the protocol-free operations, each taking the gateway, the call's `Stop`
  and typed arguments, and answering typed results or a `Refused`:
  `list_connections`, `connection` (one entry, effective capabilities),
  `schemas`, `objects` (a schema's tables, hidden ones left out, views that
  read a masked column marked), `describe` (each asked table, its masked
  columns' defaults, values and comments and its keys to hidden tables
  left out), `read` (check, open, run within the limits, answer bounded).
  Cancelling is the `Stop`'s, as before.
- `tools/*` keep their names, arguments and answers, and call `access`.
  The MCP JSON is written from the typed results, byte for byte what it
  was (the existing tests hold it).
- `tabletist_mcp::wire` (new, public, serde): the command line's requests
  and answers, the typed results in a form that goes over a socket.
- `tabletist_mcp::Server::serve_cli` (new) serves one command-line request
  through the same session accounting, stops and log as an MCP call.

What is not duplicated: the name lookup, the statement check
(`check_read`), the hidden and masked enforcement (the gateway's session
and `Hidden`), the limits and the timer (`within`), the answer's bounds
(`answer::bound`), the refusals and their codes, the log entry.

### 2. Capabilities: driver, connection, effective

`tabletist_db::capabilities` (new) says what each engine can do for a
restricted read, by an exhaustive match on `Dialect`, and `Driver`'s on top
of it (Redis: none):

| Dialect | Schemas, tables, describe | Query | Parameters | EXPLAIN | Hides and masks | Execution |
|---|---|---|---|---|---|---|
| Postgres | yes | yes | `$1, $2` | yes | yes | read-only transaction, rolled back |
| MySql (MySQL, MariaDB) | yes | yes | `?` | yes | yes | read-only transaction, rolled back |
| Sqlite | yes | yes | `?` | yes | yes | read-only transaction, rolled back |
| DuckDb (Files) | yes | yes | `?` | yes | no: refuses reads while anything is | read-only transaction, rolled back |
| BigQuery | yes | yes | `?` | no | no: refuses reads and discovery while anything is | query job, no transaction |

- `Connection::run_agent_read` refuses a read on an engine that does not
  enforce hiding and masking while the sources hide or mask anything
  (`Refusal::NotKeptOnBigQuery`, beside `NotKeptOnFiles`), whatever the
  adapter does. This closes the BigQuery hole above.
- `check_read` refuses an `EXPLAIN` where the engine has none (BigQuery),
  with a sentence, before anything is sent.
- The connection's configuration is the `Listed` the gateway gives:
  limits, sources, environment.
- Effective capabilities (`access::Capabilities`) are what this caller may
  do now: discovery wherever the policy was read; `query`, `parameters`
  and `explain` where the engine has them and does not refuse for the
  sources; `write` always false in this phase. Nothing else is told: no
  host, user, file, id or attachment.

`list_connections` gains `environment`, `execution` and `capabilities` on
each entry; every field it had stays. The command line's `connections` and
`capabilities` answer the same entries.

### 3. The transport: the existing endpoint, a small typed protocol

Two ways were weighed:

- **The CLI as an MCP client.** No new server code, but the command line
  would carry the SDK's client, an `initialize` round trip per command,
  answers that are text made for a model's context, and no way to tell the
  log it is the command line but the client's own name, which anything can
  claim.
- **A typed line protocol over the same endpoint.** The same socket or
  pipe, the same key, the same greeting, the same session limits. One
  field more in the greeting says which protocol follows. The request and
  the answer are one JSON line each, of `wire` types. The server runs it
  through the same operations and the same log.

The second is chosen: it keeps the results typed, it is small (two lines
and a greeting), and an old relay or app is not affected:

- `Reply` gains `client: Option<Client>` (`mcp` or `cli`), left out by
  `tabletist mcp`, as old relays leave it out, and read as MCP.
- To a CLI client the app answers `Answer::Cli { protocol: 1 }` in place
  of `Answer::Ok`. A CLI that gets `Ok` is talking to an app older than
  itself, and says so (restart Tabletist).
- Then the CLI sends one `wire::Request` line and reads one
  `wire::Response` line. While a request runs, the app reads the CLI's
  side: its end (the process ended, Ctrl+C) stops the call as an MCP
  client's end does (`Why::Client`), and the gateway tells the database
  to stop it.
- Nothing new listens: no TCP, no HTTP. Socket and pipe ownership,
  permissions and the key are as they were. Windows, Linux and macOS take
  the same path as `tabletist mcp`.

### 4. Security

- The command line has no other way in: it never reads a credential, opens
  a database, or reads the connections file. It is a client of the agent
  service, with an agent's permissions: the same names, the same refusals,
  the same limits. No flag, variable or name raises them.
- The caller can only lower limits: `--limit` and `--timeout` are taken
  as `min(asked, connection's)`. Zero is refused as an invalid argument.
- An unknown name and a connection agents may not use answer the same
  `unknown_connection`. Names are matched exactly, as MCP matches them.
- The CLI's origin is a label (`transport: cli` in the log), set by which
  protocol the connection speaks, never an identity: anything that holds
  the key may speak it, as anything may speak MCP. A future human CLI with
  more rights needs its own authorization; this phase leaves the
  `Client` enum and the `Request` open for it and builds none.
- A database's error text reaches the caller (the same as MCP: the caller
  may read the rows the error could quote) and never a log: the log keeps
  the code. Connection failures are one sentence, never the reason.
- Revoking: a connection turned Off, or changed, while a call holds its
  session ends that call (the gateway cancels it) and closes the session;
  every later call is `unknown_connection`. Turning agents off stops the
  server, which ends every session.

### 5. Results

The typed answer (`access::Rows`) is the read's columns (name, type, kind,
masked) and rows of `Cell`s: null, bool, int (i64), float, text, cut text
(its start and its length in characters), binary (its length), within the
connection's rows and the 256 kB budget MCP has, cut the same way and
saying why (`row_limit` or `size`). MCP and the CLI are given the same
rows for the same statement.

Exact decimals and integers past 64 bits come from the drivers as text with
a numeric kind: JSON keeps them as strings with every digit, and says the
column's kind is `numeric`. Timestamps are text as the database writes
them.

### 6. The command line

```
tabletist connections
tabletist capabilities <connection>
tabletist schemas <connection>
tabletist tables <connection> [--schema <schema>]
tabletist describe <connection> <table | schema.table>
tabletist query <connection> (<sql> | --file <path> | --stdin)
               [--params <json array>] [--limit <rows>] [--timeout <seconds>]
tabletist completions <bash | zsh | fish | powershell>
```

Every command but `completions` takes `--format table|json|jsonl|csv`. The
default is `table` when stdout is a terminal, `json` otherwise.

- stdout has the result only. Diagnostics, notes on cut values and errors
  go to stderr. A closed stdout (`| head`) ends the command quietly with
  status 0.
- `table`: aligned columns, NULL as `NULL`, cut values ending in `…`, the
  row count and time after the rows. Colour (bold headers, dim NULL) only
  on a terminal, and never with `NO_COLOR`.
- `json`: one document. For `query`, `{"columns":[{"name","type","kind",
  "masked"?}],"rows":[[...]],"row_count","truncated","truncated_by"?,
  "took_ms"}`, the cells as MCP writes them (`{"cut","characters"}`,
  `{"binary_bytes"}`), duplicate column names kept since rows are arrays.
- `jsonl`: for `query` a first line `{"columns":[...]}`, one array per row,
  and a last line with `row_count`, `truncated`, `truncated_by` and
  `took_ms`; for listings one object per line.
- `csv`: RFC 4180, a header of the column names, NULL as an empty field
  and the empty string as `""`, binary as `[binary N bytes]`, a cut text
  as its start; what was cut is said on stderr.
- Errors: `tabletist: <message> (<code>)` on stderr, or with `json` and
  `jsonl` `{"error":{"code","message"}}` on stderr.

Exit codes, stable:

| Code | Meaning | Error codes |
|---|---|---|
| 0 | success | |
| 1 | internal or transport failure | `transport`, `internal` |
| 2 | invalid arguments | clap's usage errors, `invalid_arguments`, `invalid_params`, `too_large` |
| 3 | Tabletist unavailable | `not_running`, `not_proven`, `endpoint_busy`, `no_answer`, `app_too_old`, `app_too_new` |
| 4 | unknown or inaccessible connection | `unknown_connection`, `unknown_schema`, `unknown_table` |
| 5 | refused by permissions or the statement check | the check's codes, `table_hidden`, `masked_column_used`, `system_catalog`, … |
| 6 | the query failed | `query_failed` |
| 7 | timeout | `timeout` |
| 8 | cancelled or stopped in Tabletist | `cancelled`, `server_stopped` |
| 9 | the connection cannot be used now | `connection_unavailable`, `busy` |
| 130 | interrupted (Ctrl+C) | |

### 7. Activity

- The log's `transport` is `cli` for the command line (`stdio` for MCP,
  `app` for the assistant). Its `agent` is `tabletist CLI`, a label.
  `project` is the working directory's last part, as for MCP.
- Operations are logged by the shared operation's name: `list_connections`
  (MCP and CLI), `run_query` (both), `describe_schema` (MCP),
  `connection_capabilities`, `list_schemas`, `list_tables`,
  `describe_table` (CLI).
- The call pane says "Via: command line" or "Via: MCP". A CLI session is
  never announced (no notification, no Dock bounce): it lasts one command.

### 8. Describing one table

`tabletist describe` asks for one name. Where `describe_schema` lists a
name it cannot describe under `not_found` or `hidden`, the command line
refuses it: `unknown_table` (exit 4) or `table_hidden` (exit 5), and the
log says so.

### 9. The size of a call's future

An agent's call through the shared operations is one deep future: the
protocol's (rmcp's, for MCP), `access`'s, and the gateway's connect, which
holds every engine's. Inline in `Server::call`, it took the MCP session's
future from 75 kB to 139 kB in a debug build, and one call overflowed a
2 MiB stack (a test thread's, and the backend runtime's workers'). The
tool's work and the command line's are boxed where they are made
(`Server::call`, `Server::cli_call`, `serve_cli`): the session's future is
9 kB, and every test runs on the default stack.

### 10. Performance

The command runs before the logger, the settings, fonts, themes or a
window, as `tabletist mcp` does: a current-thread runtime, one greeting,
one request. The app keeps one session per connection for agents (reused
by MCP and the CLI), so a command after the first opens nothing.

Measured 2026-12-20 with `tests/cli.rs`'s `measure_the_command_line`
(`cargo test --release --test cli -- --ignored --nocapture measure`): the
release binary, run 30 times for each line after one warm-up run, against
the app's agent server in the test's process (the real backend, gateway
and log) over the Bookshop in SQLite. Apple M5 Pro, macOS 26.6.2.

| What | Median | p90 | Least |
|---|---|---|---|
| `tabletist --version` (the process alone) | 10.6 ms | 13.3 ms | 8.9 ms |
| `tabletist connections --format json` | 11.5 ms | 12.8 ms | 10.2 ms |
| `tabletist describe … books --format json` | 11.0 ms | 14.2 ms | 10.3 ms |
| `tabletist query … 'SELECT count(*) FROM books' --format json` | 11.2 ms | 16.7 ms | 10.3 ms |
| `tabletist query …` 500 rows of 100 characters, `--format csv` | 12.4 ms | 14.2 ms | 11.2 ms |
| `tabletist mcp`: initialize and one `run_query` | 11.9 ms | 14.3 ms | 10.5 ms |

A command costs about a millisecond over starting the program, most of
which is starting an 87 MB binary. Linux and Windows were not measured.

## Compatibility

- `tabletist` with no command opens the window as before; every flag
  stays; `--update-*` and `--apply-update` are intercepted first, as
  before; `tabletist mcp` is unchanged on the wire.
- MCP: three tools, same names, same arguments, same answers, plus three
  fields on each `list_connections` entry. `run_query`'s description now
  says how each engine runs a read.
- The log's schema does not change: `transport` is text already.

## Out of scope

As the brief lists: no headless service, no remote transport, no writes,
no Redis, no unrestricted human access, no new drivers.
