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

Written when the work is done.
