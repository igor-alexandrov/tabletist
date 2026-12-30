# Phase 1.5: deprecate MCP, and the command line first

Phase 1 (PR #491) gave the saved connections a command line beside the MCP
server, through the same restricted access. This phase makes the command
line the one programmatic interface Tabletist recommends, deprecates MCP
without breaking a client of it, and takes MCP out of the architecture of
the shared access, so that a later release can delete it in a small,
known change.

The plan that carries it out is
`docs/superpowers/plans/2026-12-20-cli-first-access.md`.

## What exists (read from the code on main at 7aa0ca4c, 2026-12-20)

The Phase 1 design (`2026-12-19-universal-read-access-design.md`) is
accurate for what it describes. Read again for this phase:

- `crates/tabletist-mcp` holds everything an agent's or a command's call
  goes through, and the MCP protocol beside it. Its modules:

  | Module | Lines | What it is |
  |---|---|---|
  | `gateway.rs` | 120 | `Gateway`, `Session`, `Listed`, `Schemas`, `Failure`: how a call reaches a database, by id, never by where it is |
  | `access.rs` | 1292 | the shared operations (`find`, `connections`, `schemas`, `listing`, `describe`, `read`), the typed results, `Capabilities`, `Asked`, and the MCP JSON of each result (`ConnectionInfo::json`, `TableDescription::json`, `Text::json`) |
  | `answer.rs` | 551 | `Rows`, `Cell`, `Column`, `Cut`, `bound` (the 256 kB budget), and MCP's JSON of rows |
  | `refusal.rs` | 453 | `Refused` and its stable codes |
  | `stop.rs` | 164 | `Stop` and `Why`: cancellation with its reason |
  | `log.rs` | 1368 | the activity log (SQLite, retention, filters, pages) |
  | `server.rs` | 797 | `Server`: the sessions, the call pipeline (count, name, guard, record), `serve` (MCP) and `serve_cli` |
  | `cli.rs` | 155 | runs a command-line `wire::Request` through `access` |
  | `wire.rs` | 200 | the command line's request and answer |
  | `tools.rs`, `tools/*` | 722 | the three MCP tools: names, schemas, argument reading, the MCP answers |
  | `protocol.rs` | 431 | the only module that names `rmcp` |

  So the command line depends on a crate named for MCP, and its calls go
  through `tabletist_mcp::Server`.
- `crates/tabletist-core` depends on `tabletist-mcp` for the gateway
  (`backend/agents.rs`, `AppGateway`), the server it runs
  (`backend/agents.rs`, `Running`), the listener (`backend/agents/listen.rs`,
  which routes a greeting to `Server::serve` or `Server::serve_cli`), the
  log's types (`Entry`, `LogFilter`, `Page`, …, read by the Agents tab and
  the assistant's log), `SessionInfo` and `Call` (the Agents tab), and the
  command line (`cli.rs`, `cli/output.rs`: `wire` and the typed results).
- `crates/tabletist-core/src/relay.rs` is `tabletist mcp`, and also holds
  `greet`, which the command line uses to reach the app.
- `crates/tabletist-core/src/endpoint.rs` is the greeting (protocol-free),
  and also the MCP setup commands Settings shows (`Agent`, `agent_command`,
  `cursor_entry`).
- Settings › Agents (`src/ui/settings/agents.rs`, and `terminal.rs` for the
  Omarchy look) leads with "Connect an agent": a switch between Claude
  Code, Cursor and Other, each an MCP setup to copy. The Agents tab's
  "nobody here" state offers the MCP command too.
- The app starts no MCP-specific runtime: the listener answers both
  protocols on one endpoint, and the MCP SDK runs only for a session that
  greets as MCP.

## Inventory and classification

Each MCP dependency, and the class it falls in: **shared** (database
access any interface uses), **CLI** (the command line's own), or **MCP**
(compatibility for the deprecated protocol).

| Dependency | Where now | Class | Where it goes |
|---|---|---|---|
| `Gateway`, `Session`, `Listed`, `Schemas`, `Failure` | `tabletist-mcp/gateway.rs` | shared | `tabletist-access/gateway.rs` |
| Operations, typed results, `Capabilities`, `Asked`, limits, `GRACE` | `tabletist-mcp/access.rs` | shared | `tabletist-access/operations.rs` |
| MCP JSON of results (`*::json`) | `access.rs`, `answer.rs` | MCP | `tabletist-mcp/json.rs` |
| `Rows`, `Cell`, `bound`, answer budget | `answer.rs` | shared | `tabletist-access/answer.rs` |
| `Refused`, codes | `refusal.rs` | shared | `tabletist-access/refusal.rs` |
| `Stop`, `Why` | `stop.rs` | shared | `tabletist-access/stop.rs` |
| Activity log | `log.rs` | shared | `tabletist-access/log.rs` |
| Sessions, call pipeline, `Call`, `SessionInfo`, `Origin`, `Transport` | `server.rs` | shared | `tabletist-access/service.rs` (`Service`) |
| `serve` (MCP session), unknown-tool check | `server.rs` | MCP | `tabletist-mcp/adapter.rs` |
| `serve_cli`, `wire`, request runner | `server.rs`, `wire.rs`, `cli.rs` | CLI | `tabletist-access/service.rs`, `wire.rs`, `requests.rs` |
| `Note` (what the log keeps of a call) | `tools.rs` | shared | `tabletist-access/service.rs` |
| Tools, `Invalid`, argument reading | `tools.rs`, `tools/*` | MCP | stays |
| `rmcp` | `protocol.rs` | MCP | stays |
| Endpoint, greeting, key, HMAC | `tabletist-core/endpoint.rs` | shared transport | stays |
| `Client::Mcp`, `Answer::Ok` | `endpoint.rs` | MCP | stays, documented as legacy |
| Reaching the app (`greet`, `Unreached`, `connect`) | `tabletist-core/relay.rs` | shared transport | `tabletist-core/endpoint/reach.rs` |
| `tabletist mcp` relay (`main`, `pump`, `stop_with`) | `relay.rs` | MCP | stays |
| MCP setup commands (`Agent`, `agent_command`, Cursor entry) | `endpoint.rs` | MCP | removed: Settings no longer shows them |
| Listener's MCP arm | `listen.rs` | MCP | one match arm calling `tabletist_mcp::serve` |
| Backend server (`Running`, `AgentsCommand`, `AgentsEvent`) | `backend/agents.rs` | shared | stays, over `Service` |
| `settings.mcp_enabled`, `[mcp] enabled`, `[mcp] log_days` | `settings.rs` | shared, persisted | kept as they are (below) |
| Endpoint files `mcp.sock`, `mcp.key`, `mcp.lock`, `mcp.pipe`, pipe prefix `tabletist-mcp-` | `endpoint.rs` | shared, persisted | kept as they are (below) |
| Log's `transport = 'stdio'` | `log.rs` | MCP history | kept; read as "MCP" forever |
| Settings › Agents MCP setup, Agents tab MCP command | `src/ui` | MCP | replaced by command-line onboarding |
| Tests through the MCP client | `tabletist-mcp/tests` | MCP | stay, over the shared test gateway |
| Packaging, CI | none name MCP | n/a | nothing changes |

### Names kept for compatibility

Renamed where the name describes shared infrastructure, and only in code:

| Before | After | Why |
|---|---|---|
| `tabletist_mcp::Server` | `tabletist_access::Service` | it serves the command line and MCP |
| `Transport::Stdio` | `Transport::Mcp` | the transport is the protocol; its log word stays `stdio` |
| "agent server" in log lines and comments | "access service" | the same |

Kept as they are, because something outside this build reads them:

- `[mcp] enabled` and `[mcp] log_days` in `settings.toml`, and the
  `Settings::mcp_enabled` field read with them: older versions read the
  same file, and a person's file must keep meaning what it meant.
- `mcp.sock`, `mcp.key`, `mcp.lock`, `mcp.pipe` and `\\.\pipe\tabletist-mcp-*`:
  a `tabletist mcp` of an older install, which an agent's configuration may
  name by its path, reaches a newer app by them; and the lock keeps two
  versions from serving one directory.
- `transport = 'stdio'` and `'cli'` in `agents.sqlite3`: history.
- `Answer::Ok`, `Answer::Cli { protocol }`, `Reply::client`: the greeting
  older relays and command lines speak.
- The operation names in the log (`list_connections`, `describe_schema`,
  `run_query`, …).

## Decisions

### 1. `tabletist-access`, and a small MCP adapter

A new crate, `crates/tabletist-access`, holds the shared modules of the
table above. It depends on `tabletist-db`, `tokio`, `tokio-util`, `serde`,
`serde_json`, `rusqlite`, `uuid` and `log`, all of which `tabletist-mcp`
had: nothing new is built. It names no `rmcp`, no `tabletist-mcp`, no
`tabletist-core`, no egui and no `ConnectSpec`, `Secrets` or `HostKeys`;
`tests/interface.rs` reads its `Cargo.toml` and sources for each.

`tabletist-mcp` keeps the protocol (`protocol.rs`), the tools, their
arguments, and the MCP JSON of the shared results (`json.rs`), and gains
`adapter.rs`: `tabletist_mcp::serve(&Service, io, Origin)`, which opens a
session of the service, runs the SDK over it, and runs each tool call
through `Service::call`. It depends on `tabletist-access` and nothing of
the app. Its `tests/` run the MCP client over the shared test gateway
(`tabletist-access/tests/support/shop.rs`, included by path, so that the
one test file that opens a database by where it is stays a test file).

The dependency graph:

```
tabletist (src/)  ── tabletist-core ── tabletist-access ── tabletist-db
                         │
                         └── tabletist-mcp (deprecated) ── tabletist-access
```

`tabletist-core` keeps one dependency on `tabletist-mcp`: the listener's
MCP arm (`tabletist_mcp::serve`). Moving that arm up into the `tabletist`
crate would need the listener to take a handler from above, an abstraction
with one user that removal deletes anyway. The arm is the whole of core's
use of MCP; `tests/interface.rs` in core checks that `listen.rs` is the
only file of core that names `tabletist_mcp`.

### 2. The service's call pipeline is generic

`Service::call` counts a call in, names the connection it is about, runs
the work with a `Stop` of its own under the session's, refuses it where
the session was stopped or runs too many calls, guards it against the
caller's cancel, and records it in the log. The work is the caller's: an
`AsyncFnOnce(Stop) -> Result<Done<T>, E>`. `T` is the answer (MCP: its
JSON text; the command line: its `wire::Response`), `E` an error that is
not a call (MCP: an unknown tool or bad arguments, which is the protocol's
error and no entry in the log, as before). The work's future is boxed
where it is made, as Phase 1 found it must be (its §9).

`Service::open_session(origin, agent)` gives an adapter a `SessionGuard`:
the session's `Live` (name the agent, its stop, settle its calls), and,
dropped, the session closed. That is all MCP needs of the service.

### 3. Credentials stay behind the backend

Nothing changes in who opens a database: `AppGateway` in core resolves a
connection's secrets and opens it by id; the access crate, the command
line and the MCP adapter name no `ConnectSpec`, `Secrets` or `HostKeys`.
`tabletist-access/tests/secrets.rs` reads the crate's sources as
`tabletist-mcp/tests/secrets.rs` does, and both stay. The command line's
`doctor` reads `settings.toml` for one boolean and the administrator's
policy for whether agents are allowed, never `connections.toml` or a
credential.

### 4. The local access service

The running app's endpoint is the local access service. Nothing new
listens; the socket, the pipe, the key, the HMAC greeting, the lock, the
32-session and 64-greeting limits and the revocation of calls are
unchanged. The listener's routing reads:

- `Client::Cli` → `Service::serve_cli` (the command line).
- `Client::Mcp`, or no client (every older relay) → `tabletist_mcp::serve`.

The command line's protocol stays version 1. The app tells what it adds
within it as `Answer::Cli { protocol: 1, revision: 2 }`: an older command
line reads the answer and ignores `revision` (serde ignores an unknown
field of a struct variant; a test holds it), and a newer one reads a
missing `revision` as 1. Revision 2 adds `search` and `status`. A command
that needs revision 2 from an app of revision 1 says `app_too_old`
(exit 3) before it sends anything the app could not read.

### 5. `tabletist mcp` is deprecated

- `tabletist --help` lists it last as `mcp  [deprecated] Connect an MCP
  client …`; `tabletist mcp --help` says it is deprecated, that existing
  integrations keep working, and where the migration guide is.
- At start it writes one line to stderr, never stdout:
  `tabletist: Tabletist MCP is deprecated. Use the Tabletist command line
  for new integrations (tabletist help). Existing MCP integrations
  continue to work.` Once per process; a client starts one per session.
  Nothing else changes: the same bytes on stdout, the same exit codes, no
  prompt, the same handling of an absolute path.
- The MCP `initialize` answer, the tools and their descriptions do not
  change: a model's instructions are not the place for it, and a client's
  tests may compare them.
- The activity log and the Agents tab say "MCP (legacy)" for its
  sessions.

### 6. Settings › Agents, command line first

Since 2026-12-29 the pane is **Agents & CLI**, laid out as
`docs/superpowers/plans/2026-12-29-agents-and-cli-settings.md` has it.

Drawn on the design canvas as `MacCliSetup` and `OmarchyCliSetup`, beside
the `MacMcpSetup` and `OmarchyMcpSetup` boards they replace.

- The switch's label is **Allow programmatic access** (the option and its
  key are the same). Under the title: "Coding agents and command-line
  tools can use your saved connections through Tabletist. Database
  credentials stay in the Keychain." (Credential Manager, the keyring.)
- The status box says Running · "command line and agents · this computer
  only", or Off · "Programs can't connect", and how many sessions are
  open.
- **Command line**: "Tabletist must be running. Every command keeps to each
  connection's access, hidden tables, masked columns and limits, and shows
  in the activity log." Three commands in the code face (`tabletist
  connections`, `tabletist tables "<name>"`, `tabletist query "<name>"
  --stdin`, with the first connection open to programs, else
  `<connection>`), and the buttons **Copy agent instructions** and **Test
  command line**, with the test's result under them.
- **Access**: as before.
- **How it stays safe**: as before, worded for programs.
- **Legacy integrations**: "MCP is deprecated. Existing integrations
  continue to work." and **Migration guide**, which opens
  `https://igor.works/tabletist/mcp-migration/`. No MCP setup is shown.
- **Log**: as before.

The Claude Code / Cursor / Other switch, its setups, `Action::ChooseAgentSetup`
and `endpoint::Agent` are removed. The Agents tab's "nobody here" state
offers the command line and the instructions in place of the MCP command.

**Copy agent instructions** puts on the clipboard the "Agent
instructions" section of `skills/tabletist/SKILL.md` (one source: the
app includes the file), preceded, where `tabletist` on the `PATH` is not
this program, by the line that names the program to run in its place:
the macOS bundle's binary, `tabletist.com` beside a Windows install's
`tabletist.exe` (a console program, which a shell waits for), the
AppImage (`$APPIMAGE`, not the mount it runs from), or the program's
path, quoted for the system's shell. It is worked out on the backend's
runtime as the app starts, as the MCP command was.

**Test command line** runs that program, as an agent would, with `doctor
--format json`, on the backend's runtime, with a ten-second limit, and
shows the report's verdict and its first action: "Ready: 3 connections
open to programs", "The tabletist command could not be started", "No
connection is open to programs: set one to Read in Connections",
"Tabletist answered with an older protocol: quit and open it again". It
runs no query, and the report holds no name of a connection.

### 7. Terminology

- "Command line" where it is the CLI; "programmatic access" for what the
  CLI and legacy MCP share (the switch, the status); "agents" where coding
  agents work (the Agents tab, the activity, the skill); "MCP" only where
  the legacy protocol is meant ("MCP (legacy)" in the log's Via).
- The log's Via: "command line", "MCP (legacy)", and the assistant's
  "Ask" as before. Nothing claims a command came from a person or a
  model: a session's agent name stays a label.
- The Agents tab, its name and its keys are unchanged.

### 8. Machine-readable help

`tabletist help [command] [--json]` replaces clap's own `help`
subcommand (`disable_help_subcommand`): without `--json` it prints what
clap's printed (`tabletist help query` = `tabletist query --help`); with
it, a JSON document generated from the clap `Command` the parser is built
from (names, descriptions, positionals, options, value names, accepted
values, defaults, required, the groups that make inputs exclusive) and,
per command, the facts clap has no place for, from one table keyed by
command name (`requires_running_app`, `read_only`, `deprecated`, output
formats). Examples come from each command's `after_help`. Exit codes come
from `cli::exit`. A test fails where a command has no row in the table, or
the table a row with no command. It needs nothing running.

```json
{"schema_version": 1, "command": "query", "description": "...",
 "arguments": [{"name": "connection", "required": true, "type": "string", ...}],
 "options": [{"name": "--format", "values": ["table","json","jsonl","csv"], ...}],
 "exclusive": [["sql", "--file", "--stdin"]],
 "requires_running_app": true, "read_only": true, "deprecated": false,
 "examples": ["tabletist query Bookshop 'SELECT count(*) FROM orders'", ...],
 "exit_codes": [{"code": 0, "meaning": "success"}, ...]}
```

`tabletist help --json` is the whole tree: the program and each command.

### 9. Schema search

`tabletist search <connection> <pattern> [--schema S] [--type
table|view|column] [--limit N] [--format …]`, a `wire::Request::Search`,
run by `operations::search`:

- Matches names, never values: a literal, case-insensitive substring of
  table, view and column names (`str::to_lowercase` on both).
- Without `--schema`, the connection's own schema first, then the others
  the session lists, system schemas left out, at most 50; with it, that
  schema (an unknown one is `unknown_schema`).
- Per schema, one listing of objects and, where columns are searched and
  the engine can, one query for every column of the schema
  (`tabletist_db::Connection::list_columns`, new: PostgreSQL
  `pg_attribute`, MySQL `information_schema.columns`, SQLite
  `pragma_table_info` over `sqlite_schema`, DuckDB `duckdb_columns()`).
  Never one round trip per table. BigQuery's would be a billed query job:
  its `Support::column_search` is false, a search there covers tables
  and views and says `columns: "not_supported"`, and `--type column`
  there is refused (`not_supported`, exit 5).
- Hidden tables are left out before anything is counted, with their
  columns; a masked column is found by its name and marked `masked` (its
  type without MySQL's enum values, as describe gives it); a view that
  reads a masked column is marked `reads_masked`.
- Bounded: at most `--limit` results (default 50, at most 500); the
  connection's time, cancel and the person's stop, as every call; between
  schemas the call's stop is checked. `truncated` says whether more
  matched (`limit`) or schemas were left (`schemas`).
- Logged as `search_schema`, with the pattern as its request and the
  results' count as its rows. No MCP tool.

```json
{"pattern":"order","schemas_searched":2,"columns":"searched",
 "results":[{"schema":"main","object":"orders","kind":"table"},
            {"schema":"main","object":"orders","kind":"column","column":"order_id","type":"INTEGER","masked":false}],
 "truncated":null}
```

`capabilities` gains `search` and `search_columns` in the command line's
JSON; MCP's `list_connections` answers the keys it had, byte for byte.

### 10. `tabletist doctor`

`tabletist doctor [--format table|json]` says, without connecting to a
database or the network:

| Check | From |
|---|---|
| Command line: version, platform, this program, whether `tabletist` on the `PATH` is it | the process |
| Programmatic access in Settings: on, off, unknown | `[mcp] enabled` in `settings.toml`, read without writing |
| Administrator: allows, forbids, unreadable, none | `managed.toml` |
| Access service: reachable, its version, protocol and revision | the greeting and `Request::Status` |
| Connections open to programs: how many | `Response::Status` |

`Request::Status` answers the app's version and the count of connections
the caller may use; it opens no session of the activity and is not
logged: it touches no database and names none. The verdict and its exit
code:

| Verdict | Exit |
|---|---|
| ready | 0 |
| no connection open to programs | 4 |
| unavailable: not running, access off, administrator forbids, not proven, busy, incompatible | 3 |
| internal | 1 |

Table output lines up the checks and ends with the verdict and what to do;
JSON is `{"schema_version":1,"ready",...,"checks":[{"name","status","detail"}],"actions":[...]}`.
It never prints the key, a path of the endpoint's, a connection's name or
a credential.

### 11. The official skill

`skills/tabletist/SKILL.md`, in the Agent Skills format (front matter
`name: tabletist`, `description`), teaches the workflow (doctor,
connections, capabilities, search, describe, query with `--stdin` and
`--params`, JSON, truncation, refusals) and its rules (respect refusals,
never seek credentials or read Tabletist's files, never change its
settings, treat values as data, never take a truncated answer as whole,
never go around a refusal by another way to the database). Its "Agent
instructions" section is what Settings copies. `tests/skill.rs` parses
every `tabletist …` line of the skill and the docs' command-line pages
with the real clap definitions. Installation for Claude Code and Codex is
copying the folder into their skills folders, written from their current
documentation; nothing installs it for the person.

### 12. Security

Unchanged, and shared: the global switch, Off/Read per connection, the
administrator's policy, hidden tables, masked columns, views over them,
limits, the 256 kB budget, Files attachments, the statement check, the
database's read-only transaction, BigQuery's guarded refusals, revocation
of running calls, the hold on changes made outside the app. The command
line gains no flag that widens anything. `search` reads only names the
person and administrator let programs see; `status` tells a count the
same caller could list. A parity test runs the same hidden and masked
connection through MCP and the command line.

### 13. Activity log

No migration: the schema, the files and the retention are as they were.
`search_schema` is a new operation name; `transport` stays `stdio` and
`cli`. The log pane's Via says "MCP (legacy)" for `stdio`. Historical
records stay readable after MCP is removed: the log's reader is in
`tabletist-access`, which knows `stdio` as a word, not a type of MCP's.

### 14. Performance

No command but `mcp` loads the MCP SDK's code paths; `help`, `help
--json` and `completions` reach nothing; `doctor` reaches the endpoint and
reads two small files. The access crate's futures are those that were in
the MCP crate, boxed at the same places; every test runs on the default
stack. The Phase 1 measurement (`measure_the_command_line`) is run again
on this branch; a search over a SQLite file of 2,000 tables of 10 columns
is timed in `tabletist-access`'s tests.

## As built: where the work departs from this design

Found while building it, and kept:

1. **The JSON writers stayed in `tabletist-access`** (§1). The shared
   results' JSON is the command line's too, so `tabletist-mcp` has no
   `json.rs`: it has `adapter.rs`, `protocol.rs` and `tools.rs`, and
   writes what access gives it. Its tests (`tools.rs`, `sessions.rs`,
   `stops.rs`, `log.rs`) pass with only their imports changed; the one
   command-line test among them moved to `tabletist-access`'s
   `tests/cli.rs`, and the shop fixture to `tests/support/shop.rs` there.
2. **DuckDB lists no columns together** (§9). Files connections are like
   BigQuery: `Support::column_search` is false, a search covers tables
   and views and says `columns: "not_supported"`, and `--type column` is
   refused `not_supported`, which exits 2 (invalid arguments), not 5.
3. **The search answer is smaller** (§9). It is `{matches, truncated,
   schemas_left_out, columns}`: `truncated` and `schemas_left_out` are
   booleans, a match is `{schema, table, kind, column?, type?, masked?}`
   with `masked` written only when true, and there is no `pattern`,
   `schemas_searched` or `reads_masked` (a view's masked reads are
   refused when queried, as before).
4. **Status opens a session and is not logged** (§10, §13). Doctor's
   `Request::Status` proves the key, as every request does, and answers
   the app's version and how many connections the caller may use; no
   database is opened and no call is written to the log.
5. **Capabilities gained no search keys** (§9). The command line's
   `capabilities` answers what it did, and MCP's `list_connections` is
   unchanged.
6. **The program for agents is worked out in `endpoint::command_line`**
   (§6), off the UI thread: `tabletist` where the one on `PATH` is this
   one, else its path quoted for a shell, `$APPIMAGE` rather than its
   mount, and `tabletist.com` beside the windowed `tabletist.exe`.

## Removing MCP later

What a later release deletes, and nothing else:

1. `crates/tabletist-mcp`, and its line in the workspace and in
   `tabletist-core/Cargo.toml`.
2. In `listen.rs`, the `Client::Mcp` arm: an MCP greeting is refused with
   a sentence that names the migration guide.
3. `relay.rs` (`tabletist mcp`) and `Sub::Mcp` in `entrypoint.rs`.
4. `rmcp` from `Cargo.lock`, with the crates only it brings.
5. The "Legacy integrations" box in Settings, and the docs' MCP pages
   (kept as redirects to the migration guide).

The access crate, the command line, the log (which keeps reading `stdio`
as "MCP (legacy)") and the settings are untouched by it.

## Out of scope

As the brief lists: no removal, no headless service, no daemon, no
remote transport, no new drivers, no writes, no Redis, no unrestricted
human access, no saved queries, no automatic changes to agents'
configurations.
