# Phase 4.6: runtime hardening

The ways programs reach a database (the desktop command line, the two
standalone programs, MCP) were built one phase at a time. This phase
checks them against each other, fixes what is wrong between them, and
gives maintainers one table of what is served where. It adds no command,
request, revision or setting.

The plan is `docs/superpowers/plans/2026-12-26-runtime-hardening.md`. The
designs this one holds the code to are, all in this folder:
`2026-12-20-cli-first-access-design.md`,
`2026-12-21-published-queries-design.md`,
`2026-12-22-proposed-changes-design.md`,
`2026-12-24-standalone-cli-design.md`,
`2026-12-25-agent-investigations-design.md` and
`2026-12-25-redis-program-access-design.md`.

## 1. Scope

- **Stage A** covers what `main` serves without #506 and #510: tracked SQL
  beside Redis, a proposal whose answer is lost, standalone's refusals and
  audit log, and what the skill and the website say of these.
- **Stage B** follows #506 (standalone on macOS and Windows) and then #510
  (the background service), and covers what they change.

Out of scope: wire changes, a key that makes a repeated proposal the same
one, new engines in any mode, Redis or proposals in standalone mode, taking
MCP out, CI, packaging and dependencies.

## 2. What Stage A found

| Finding | Outcome |
|---|---|
| A command that lost a proposal's answer said only that the connection closed. After Ctrl+C it said "Tabletist stopped the call" | Fixed. It says that the proposal may already be waiting, and not to send it again |
| A failed write of any request said "closed before the request was sent", which is not known | Fixed. "broke while the request was sent" |
| The same proposal sent twice is two proposals, and both can be approved | As designed. A test holds it and the skill teaches it |
| A standalone profile naming Redis was refused with "Redis is never served to programs", untrue since #507 | Fixed. "Redis is not supported in standalone profiles" |
| Nothing tested tracked calls against a session too old for Redis keys | No fault found. Tests added |
| Standalone's refusal of app-only commands was not tested with a profile that serves | No fault found. A test added |

## 3. Decisions

| # | Decision | Why |
|---|---|---|
| D1 | A lost answer is a warning in words. Its code (`transport`, `internal`, `cancelled`) and exit code stay | Scripts keep what they match on |
| D2 | It says "may", also where Ctrl+C came before the request was sent | The command cannot always know, and a needless look costs less than a second change |
| D3 | Only `propose` warns | `proposal` and reads change nothing |
| D4 | Whether to send again is the person's to say | No command lists proposals, and no id was told. The list and the log can both lack one that arrived |
| D5 | A lost answer is not `uncertain` | It writes nothing until a person approves it. `uncertain` was approved, passed the check before `COMMIT`, and may have been saved |
| D6 | No status check is repeated without the person asking | A loop tells nobody anything new, and approval takes as long as the person does |

## 4. Matrix

"Standalone" is `tabletist-cli` and `tabletist --standalone`, which run the
same code. #506 changes its systems and paths, and §4 is corrected then.

### What each way in serves

| Connection | Desktop command line | Standalone (Linux) | MCP (deprecated) |
|---|---|---|---|
| PostgreSQL, MySQL, MariaDB at **Read** | Schema, SQL, published queries | Schema, SQL, published queries | Schema, SQL |
| SQLite at **Read** | Schema, SQL, published queries | Schema, SQL, published queries, on a root-owned snapshot | Schema, SQL |
| Files at **Read** | Schema, SQL, published queries without `decimal` parameters | The profile is refused | Schema, SQL |
| BigQuery at **Read** | Schema, SQL without `EXPLAIN`, published queries. A query job, with no transaction | The profile is refused | Schema, SQL without `EXPLAIN` |
| PostgreSQL, MySQL, MariaDB, SQLite at **Published queries** | Published queries alone | Published queries alone | Not listed, unknown by name |
| Files, BigQuery at **Published queries** | Published queries alone | The profile is refused | Not listed, unknown by name |
| Redis at **Names**, or **Names and values** | `keys`, `inspect`, `ttl` | The profile is refused | Not listed, unknown by name |
| Any at **Off** | Not listed, unknown by name | A profile lists only what it serves | Not listed, unknown by name |

### Three limits, kept apart

**Whether a connection is found.** `connections` lists what is open to the
caller, at its level. One at Off, or that the caller's protocol cannot use,
is answered as one that does not exist. Hiding or masking never unlists a
connection.

**What policy hides or masks.** The person's settings and the
administrator's rules both apply, and the stricter holds.

| Engine | While anything is hidden or masked |
|---|---|
| PostgreSQL, MySQL, MariaDB, SQLite | Served. A hidden table is refused, a masked value reads as `•••` |
| Files | The schema is served without what is hidden. No SQL and no published query runs |
| BigQuery | The connection is listed. No schema, SQL or published query is served |

**What a grant allows.** Separate from the level, confirmed by the person,
and never widened by a program.

| Grant | Limits |
|---|---|
| Published query | One publication on one connection. Its values are typed, and a pin to another publication is refused |
| Proposals | PostgreSQL, MySQL, MariaDB or SQLite at Read, writable, on Local, Dev or Staging. The tables, operations, rows and time granted |
| Redis keys | One database and the prefixes chosen. Values only at **Names and values** |
| Standalone profile | The administrator's, for the users it names. No proposals and no Redis |

### Calls and their record

| | Desktop command line | Standalone | MCP |
|---|---|---|---|
| Proposals | Where granted | `not_in_standalone` | None |
| `--reference`, `--investigation` | `schemas`, `tables`, `describe`, `search`, `query`, `queries`, `run` | `not_in_standalone` | None |
| Replay | The person's, in the app. A run's values only where they let them be kept | None | None |
| Record of a call | The app's log. An entry that cannot be written does not hold the answer back | An audit log for each profile and user. Required by default, and then no entry means no answer | The app's log |

A standalone refusal that comes before a database is chosen is not in the
audit log. The app's log never has a published query's SQL, a proposal's
SQL, values or keys, or a Redis key. A missing entry in the app's log is no
proof that a call was not made.

### Places

| | Place |
|---|---|
| Standalone profiles (Linux) | `/etc/tabletist/standalone/profiles/<name>.toml` |
| Standalone secrets and CA files | `/etc/tabletist/standalone/secrets/`, `/etc/tabletist/standalone/ca/` |
| Administrator's policy (Linux) | `/etc/tabletist/managed.toml` |
| Standalone audit log | `/var/lib/tabletist/standalone/audit/<profile>/<uid>/audit.sqlite3` |
| The app's files | `docs/src/content/docs/files-and-command-line.md` |

### Negotiation

The app says its revision and features in its greeting. The command line
sends nothing the app could not read, and says `app_too_old`.

| Revision | Adds |
|---|---|
| 1 | The first six requests |
| 2 | Status and search |
| 3 | Published queries, and connections that offer only those |
| 4 | Proposals |
| 5 | Redis keys |

`tracked_calls` is a feature apart from the revision. Neither says anything
of the other. Standalone negotiates nothing, since its service is in the
same process.

### Tracked is not replayable

A tracked call on a connection its caller may use has a reference once the
log took it, a refused one too, but not a `run` refused before its query is
run. Replay needs more. The call is a `query` or a `run` that ended ok, its
record carries Tabletist's seal, and its connection is still open to
programs and leads to the same place. Redis calls and proposals have
neither a reference nor a replay.

### Where each rule is held

| Rule | Code | Tests |
|---|---|---|
| What each engine offers | `crates/tabletist-db/src/capabilities.rs` | its own; `tests/engines.rs` |
| Hidden and masked | `crates/tabletist-db/src/agent.rs` | its own; `crates/tabletist-db/tests/agent.rs` |
| Which connections are served, and which take proposals | `crates/tabletist-core/src/backend/agents.rs` | its own; `crates/tabletist-core/tests/agent_access.rs` |
| Published queries | `crates/tabletist-access/src/published.rs` | `crates/tabletist-access/tests/published.rs`; `tests/cli.rs` |
| Revisions and features | `crates/tabletist-access/src/wire.rs`; `crates/tabletist-core/src/cli.rs` | `crates/tabletist-access/tests/`: `keys.rs`, `tracked.rs`, `proposed.rs` |
| Redis | `crates/tabletist-access/src/keys.rs` | `crates/tabletist-access/tests/keys.rs`; `tests/redis_access.rs` |
| Proposals | `crates/tabletist-core/src/backend/proposals.rs`; `crates/tabletist-db/src/proposal.rs` | `crates/tabletist-core/src/backend/proposals/tests.rs`; `crates/tabletist-db/tests/proposals.rs`; `src/ui/proposals_live_tests.rs` |
| A lost answer | `unanswered` in `crates/tabletist-cli/src/front.rs` | `crates/tabletist-core/src/cli.rs`; `tests/cli.rs`; `tests/skill.rs` |
| Replay | `crates/tabletist-core/src/backend/agents/replay.rs`, `seal.rs` | `crates/tabletist-core/src/backend/agents/replay/tests.rs`; `crates/tabletist-access/tests/replay.rs` |
| Standalone profiles, policy and audit | `crates/tabletist-runtime/src/` | its own; `crates/tabletist-runtime/tests/profiles.rs`; `crates/tabletist-cli/tests/standalone/`, run by both packages |
| MCP | `crates/tabletist-mcp/` | `crates/tabletist-mcp/tests/`; `crates/tabletist-core/tests/legacy_mcp.rs` |

Options are in `tabletist --help` and
`docs/src/content/docs/command-line.md`, and are not repeated here.

## 5. Invariants

1. Standalone never asks the app, and the app's command line never falls
   back to standalone. Each is chosen by name.
2. Nothing a program can send approves a proposal.
3. A proposal is written at most once, and never tried again.
4. A command never says that a proposal was not taken unless it knows.
5. A warning or refusal never repeats SQL, a value, a reason or a key it was
   given.
6. An app is sent nothing it did not say it can read.
7. Standalone gives no answer without its audit entry where the audit is
   required.
8. MCP never sees Redis, a proposal or a published query.

## 6. Risks and limits

- The warning can be needless. Ctrl+C while `propose` still connects gives
  it too (D2).
- A killed command says nothing. Only the skill and the copied instructions
  cover that.
- No test covers a write that fails half way, an answer that cannot be
  read, or Ctrl+C while `propose` writes its answer. They share
  `unanswered` with the branches that are tested.
- BigQuery has no live test here, and no replay test runs on Files or
  BigQuery.
- Server, Redis and standalone tests skip, and pass, where the host lacks
  what they need. A report names what ran and what skipped.

## 7. Acceptance

Stage A is accepted when the plan's checks have run on its commits, each
skip is named, and its diff is reviewed. The phase is accepted when Stage B
has been too, on `main` with #506 and #510 in it.
