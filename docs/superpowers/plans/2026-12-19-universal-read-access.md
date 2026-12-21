# Universal read access, phase 1: plan

Design: `docs/superpowers/specs/2026-12-19-universal-read-access-design.md`.

Each batch passes `cargo fmt`, clippy with `-D warnings` and the tests
before the next begins, and is one commit or a few, one topic each.

## 1A. Architecture and contracts

- The design document above: the audit, the transport chosen, the
  contracts, the exit codes.
- This plan.

## 1B. Driver and connection capabilities

- `crates/tabletist-db/src/capabilities.rs`: `Support`, `Execution`,
  `Dialect::agent_support`, `Driver::agent_support` (exhaustive, Redis
  `None`). Tests: each driver's answer, written out.
- `Connection::run_agent_read`: refuse a guarded read on an engine that
  does not enforce guards (`Refusal::NotKeptOnBigQuery`). Test with a
  BigQuery connection is not possible without the service: test the
  decision function (`agent::unenforced`) for every dialect.
- `check_read`: refuse `EXPLAIN` on BigQuery. Test.
- `backend/agents.rs`: `agentable` asks `Driver::agent_support` instead of
  its own match on Redis.
- `Listed` gains `environment`. `tools/connections.rs` adds
  `environment`, `execution` and `capabilities` to each entry, from
  `access::Capabilities::of(&Listed)`. Tests: a guarded Files connection
  cannot query, a guarded BigQuery one neither, an unread policy can do
  nothing, `write` is always false; the MCP entry keeps its old fields.
- `run_query`'s description says how each engine runs a read.

## 1C. Shared read operations

- `crates/tabletist-mcp/src/access.rs`: `find`, `list_connections`,
  `schemas`, `objects`, `describe`, `read`, the typed results (`Entry`,
  `Listing`, `Object`, `Table`, `Rows`, `Cell`), `Asked` limits.
- `answer.rs`: `bound` makes the typed `Rows` within the budget; `write`
  writes MCP's JSON from it, as before.
- `tools/schema.rs`, `tools/query.rs` call `access`. All of
  `crates/tabletist-mcp/tests` pass unchanged.
- The gateway ends a call whose connection is turned Off or changed while
  it runs (`AppGateway::set_policy`). Test in `backend/agents.rs`.

## 1D. CLI discovery

- `tabletist_mcp::wire`: `Request`, `Response`, `Failure`.
- `endpoint.rs`: `Client`, `Reply::client`, `Answer::Cli`.
- `listen.rs`: route a CLI greeting to `Server::serve_cli`.
- `Server::serve_cli`: one request, one answer, the client's end stops the
  call, the call is logged with transport `cli`.
- `relay.rs`: `reach` shared with the CLI (`endpoint::reach`, typed
  failures).
- `crates/tabletist-core/src/cli.rs` (+ `cli/output.rs`): the client,
  formats, exit codes.
- `src/entrypoint.rs`: the clap commands, run before the logger and the
  window.
- Tests: clap parsing and help, a fake app over a socket in a temp dir
  (the server over the test gateway, the real greeting), every discovery
  command and format, the unavailable app, an app too old.

## 1E. CLI query execution

- `query` with a positional statement, `--file`, `--stdin` (exclusive),
  `--params`, `--limit`, `--timeout`, all formats.
- Ctrl+C: the client drops the connection and exits 130; the app stops
  the call.
- Tests: input sources, conflicts, parameters, every value kind, unicode,
  duplicate columns, empty results, truncation, CSV escaping, a closed
  pipe, exit codes, the call ended when the client goes.

## 1F. Activity and integration

- `Transport::Cli`, the log's `cli`, the call pane's "Via", no notice for a
  CLI session. i18n strings through `assets/i18n/update.sh`.
- Parity tests: the same gateway answers MCP and the CLI with the same
  rows and the same refusals.
- `completions` with `clap_complete`.

## 1G. Documentation and release readiness

- `docs/src/content/docs/command-line.md` (new, in the sidebar),
  `agents.md`, `files-and-command-line.md`, README.
- Measure startup and overhead against a running app; record it in the
  design document.
- The repository's checks, the docs' checks, the database suites where
  the servers are there.

## Outcome (2026-12-20)

Done as planned, with these differences:

- The command line's sentences for a refused statement name the commands
  (`tabletist query only runs reads`) where the check names the tools;
  `cli::in_its_words` rewords them, and the codes are the same.
- `tabletist describe` refuses a hidden table (`table_hidden`) and an
  unknown one (`unknown_table`), where `describe_schema` lists them under
  `hidden` and `not_found`.
- A tool's work is boxed in `Server::call`: inline, the shared operations
  made a debug build's MCP session overflow a 2 MiB stack.
- The measurement is a test run by hand (`measure_the_command_line`), on
  macOS only.

- On Windows a release `tabletist.exe` is a GUI-subsystem program
  (`src/main.rs`): typed at a console, a command showed nothing, and the
  console neither waited for it nor took its exit code. The `console`
  feature builds `tabletist-console` (`src/console.rs`), a console
  program, which the Windows zip and installer ship as `tabletist.com`
  beside `tabletist.exe`: `PATHEXT` has `.COM` before `.EXE`, so a console
  runs it for `tabletist`. With no command it starts `tabletist.exe`.
  Only Windows builds it: elsewhere the one program is a console program,
  and the packages would link a second copy for nothing.

Not done: Linux and Windows were compiled by nobody here (no cross
toolchain for the bundled SQLite and DuckDB); CI's clippy and tests on
Windows, and its Linux suites, are the first to build them.
