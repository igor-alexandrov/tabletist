# Phase 1.5: deprecate MCP, and the command line first: plan

Design: `docs/superpowers/specs/2026-12-20-cli-first-access-design.md`.

Each batch passes `cargo fmt`, clippy with `-D warnings` and the tests
before the next begins, and is one commit or a few, one topic each. The
batches are in the order they build on each other; each is testable
alone.

## 1.5A. Audit and design

- The design document: the inventory, the classes, the crate boundaries,
  the names kept for compatibility, the service, the deprecation and the
  removal checklist.
- This plan.

## 1.5B. Extract `tabletist-access`

- `crates/tabletist-access`: `gateway.rs`, `operations.rs` (was
  `access.rs`), `answer.rs`, `refusal.rs`, `stop.rs`, `log.rs`, `wire.rs`,
  `requests.rs` (was `cli.rs`), `service.rs` (the session machinery of
  `server.rs`: `Service`, `Live`, `SessionGuard`, `Call`, `SessionInfo`,
  `Origin`, `Transport`, `Note`, `Done`, `serve_cli`, the generic `call`).
- `Stop` and `Why` public: an adapter ends a session when its client goes.
- `Transport::Stdio` → `Transport::Mcp` (its word stays `stdio`).
- `tests/interface.rs`: the crate's `Cargo.toml` has no `rmcp`,
  `tabletist-mcp`, `tabletist-core`, egui or eframe; its sources name no
  `rmcp`, `ConnectSpec`, `Secrets`, `HostKeys`.
- `tests/secrets.rs`, as the MCP crate's.
- `tests/support/shop.rs`: the Bookshop gateway, moved from the MCP
  crate's support, which includes it by path.
- Core and the app take `tabletist_access::…` for everything shared.

## 1.5C. Isolate the MCP adapter

- `tabletist-mcp`: `adapter.rs` (`serve`, the tool call through
  `Service::call`), `json.rs` (the MCP JSON of `ConnectionInfo`,
  `TableDescription`, `Text`, `Rows`), `protocol.rs`, `tools`.
- `tabletist-core`: `relay.rs` keeps the relay; reaching the app moves to
  `endpoint/reach.rs`. `listen.rs` is core's one use of `tabletist_mcp`
  (`tests/interface.rs` in core checks it).
- All of `crates/tabletist-mcp/tests` and `tests/cli.rs` pass unchanged
  but for paths.

## 1.5D. Deprecate MCP in public

- `Sub::Mcp`: `[deprecated]` in its about, a long help with the migration
  guide, the stderr notice (`relay::DEPRECATED`), tested: stdout of a
  relay that cannot reach the app is the protocol's alone, and stderr has
  the notice once.
- Settings › Agents in every look: the switch's label, the subtitle, the
  status, Command line with Copy agent instructions and Test command line,
  Legacy integrations with Migration guide; the agent switch removed.
- The Agents tab's "nobody here" state: the command line.
- Via: "MCP (legacy)".
- `endpoint::cli_program`: PATH, macOS bundle, Windows `tabletist.com`,
  AppImage, quoting. `agent_instructions_ready`.
- i18n: `assets/i18n/update.sh`.

## 1.5E. Discovery and diagnostics

- `wire`: `REVISION = 2`, `Request::Status`, `Response::Status`;
  `Answer::Cli { protocol, revision }`, read without `revision` as 1.
- `tabletist help [command] [--json]`, from the clap `Command` and one
  table of facts per command (`src/help.rs`).
- `tabletist doctor [--format table|json]` (`tabletist-core/src/cli/doctor.rs`):
  the checks, the verdict, its exit code.
- Settings' Test command line: `AgentsCommand::TestCli` on the backend,
  `AgentsEvent::CliTested`.
- Tests: help without anything running, every command in the facts table,
  doctor with the app closed, with access off in the settings file, with
  a fake app of revision 1, with none open, ready; Test command line's
  states in the headless UI.

## 1.5F. Schema search

- `tabletist_db::Connection::list_columns` and the adapters (PostgreSQL,
  MySQL, SQLite, DuckDB; BigQuery and Redis unsupported),
  `Support::column_search`.
- `Session::columns` in the gateway; `AppGateway`'s and the test
  gateway's.
- `operations::search`, `wire::Request::Search`, `Response::Found`,
  `tabletist search`, its formats.
- Tests: names of tables, views, columns; case; `--schema`; the same name
  in two schemas; hidden tables; masked columns; a view over a masked
  column; the administrator's rules; an engine without column search;
  nothing found; the limit; cancel; a large schema, timed.

## 1.5G. Skill and documentation

- `skills/tabletist/SKILL.md`, its install notes for Claude Code and
  Codex, `tests/skill.rs` (every `tabletist` line parses).
- Pages: `agents.md`, `command-line.md`, `database-mcp-server.md`,
  `mcp-migration.md` (new, in the sidebar), `settings-window.md`,
  `administrator-policy.md`, `files-and-command-line.md`, `connections.md`,
  `getting-started.md`, the comparison guides, `index.mdx`, README.
- `npm run check`.

## 1.5H. Release readiness

- The repository's checks, the database suites where the servers are
  up, `update.sh --check`, `npm run check`.
- The measurement again; the outcome below.

## Outcome

Done in nine commits on `claude/tabletist-mcp-deprecation-6edd41`,
rebased on main at `114c746f`. The departures from the spec are listed
in its "As built" section.

### Architecture

- `crates/tabletist-access` holds programmatic access: requests,
  answers, checks, limits, sessions, stops, the log of calls, refusals,
  search and the command line's wire protocol (revision 2 adds Search
  and Status; an answer without a revision is 1).
- `crates/tabletist-mcp` is an adapter over access: `adapter.rs`,
  `protocol.rs` and `tools.rs`. Only `protocol.rs` names rmcp's types.
- `tabletist-core` names `tabletist_mcp` in one line of the listener's
  MCP arm (`backend/agents/listen.rs`), and in its own unit tests.
- `tabletist-access/tests/interface.rs` checks that access names no
  `rmcp`, `tabletist_mcp`, `tabletist_core` or egui;
  `tabletist-core/tests/legacy_mcp.rs` that only the listener names
  `tabletist_mcp`, that the command line and the endpoint name neither
  it nor the relay, and that core does not depend on rmcp.
  The secret-isolation tests (`tests/secrets.rs` in both crates) are
  kept.

### Remaining MCP dependencies

- The `tabletist-mcp` crate, with `rmcp`.
- The listener's MCP arm and the handshake's `Answer::Ok`.
- `src/relay.rs` and `Sub::Mcp` (`tabletist mcp`).
- Settings › Agents › Legacy integrations.
- The docs pages `database-mcp-server` and `mcp-migration`, and the MCP
  sections of `agents`.
- Kept names (persisted, so not renamed): `[mcp]` in `settings.toml`,
  `mcp.sock`, `mcp.key`, `mcp.lock`, `mcp.pipe`, the pipe prefix
  `tabletist-mcp-`, and the log's `transport` value `stdio`.

The spec's "Removing MCP later" is the checklist.

### Verification (Linux x86_64, 2026-12-21)

- `cargo fmt --all --check`: clean.
- `cargo clippy --locked --workspace --all-targets -- -D warnings`:
  clean.
- `RUSTDOCFLAGS='-D warnings' cargo doc --locked --workspace --no-deps`:
  clean.
- `cargo test --locked --workspace --all-targets --no-fail-fast`:
  7,054 passed, 22 ignored, 1 failed: `tabletist-db`'s
  `redis.rs` probe, because the local Redis is Valkey, which names
  itself so (it fails on main here too; CI's Redis passes it).
- Database suites: MariaDB 11 (port 53307) ran the CI job's set,
  1,199 passed in `tabletist-db` and 43 in core's `backend::agents`. PostgreSQL and MySQL 8 were not running here: their
  tests skipped, CI runs them.
- `assets/i18n/update.sh --check`: clean, 3,013 messages, Russian and
  Brazilian Portuguese complete (pt-BR wants a native reader).
- `cd docs && npm run check`: 35 pages, links valid, moved anchors
  valid.
- Headless UI tests run the Agents pane in all four looks (macOS,
  Windows, Linux Classic, Omarchy). Throwaway shots of the pane were
  looked at by eye in the macOS light and Omarchy dark looks, and are
  not committed.
- Not built here: Windows and macOS. The Windows `.com` lookup and the
  quoting of paths with spaces are unit-tested on every platform.

### Performance

`measure_the_command_line`, release builds, 30 runs after a warm-up,
medians (p90), Phase 1 at `7aa0ca4c` beside this branch:

| Command | Phase 1 | Phase 1.5 |
| --- | --- | --- |
| `tabletist --version` | 1.6 ms (1.9) | 1.5 ms (1.9) |
| `connections --format json` | 2.2 ms (2.3) | 2.2 ms (2.6) |
| `describe books --format json` | 2.4 ms (2.6) | 2.4 ms (2.6) |
| `query count(*) --format json` | 2.4 ms (2.7) | 2.2 ms (2.7) |
| `query` 500 rows `--format csv` | 3.0 ms (3.2) | 3.1 ms (3.5) |
| `mcp`: initialize + `run_query` | 2.4 ms (3.7) | 2.3 ms (2.5) |

No change beyond noise. New: `help --json` 1.9 ms, `help query --json`
1.7 ms (`--help` 1.6 ms), with no app. `doctor` with the app closed
takes 509 ms: it waits the 500 ms every command waits for an app that
is starting (`REACH_TIME`, unchanged from Phase 1). A search over 2,000
SQLite tables lists columns once (`tabletist-access/tests/search.rs`).

### Limitations

- `--type column` is refused on Files (DuckDB) and BigQuery connections,
  which list no columns together.
- Test command line runs the program the app found (`PATH`, else its own
  path); a shell with another `PATH` may find another.
- The skill is installed by hand; nothing downloads or updates it.
