# Phase 4.6: runtime hardening

The ways programs reach a database (the desktop command line, the
background service, the two standalone programs, MCP) were built one phase
at a time. This phase checks them against each other, fixes what is wrong
between them, and gives maintainers one table of what is served where. It
adds no command, request, revision or setting.

The plan is `docs/superpowers/plans/2026-12-26-runtime-hardening.md`. The
designs this one holds the code to are, all in this folder:
`2026-12-20-cli-first-access-design.md`,
`2026-12-21-published-queries-design.md`,
`2026-12-22-proposed-changes-design.md`,
`2026-12-24-standalone-cli-design.md`,
`2026-12-25-standalone-cross-platform-design.md`,
`2026-12-25-background-service-design.md`,
`2026-12-25-agent-investigations-design.md` and
`2026-12-25-redis-program-access-design.md`.

## 1. Scope

- **Stage A** covers what was served before #506 and #510: tracked SQL
  beside Redis, a proposal whose answer is lost, standalone's refusals and
  audit log, and what the skill and the website say of these.
  Rebasing onto #506 and running its Linux checks again is still Stage A.
- **Stage B** covers what #506 (standalone on macOS and Windows) and #510
  (the background service) change. It works from a `main` that has both.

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

### What Stage B found

| Finding | Outcome |
|---|---|
| With the service holding a proposal and no window open, a failed write of `propose`'s answer ended with the service's note for the person, after the JSON error | Fixed. The note is said only after an answer that was written, or whose reader went away |
| No test had an app of revision 4 that says `tracked_calls` | No fault found. A test added: tracked SQL is sent whole, a key is `app_too_old` with nothing sent |
| A look at the approvals that outlives a stop can still record a lowering | No fault found. It keeps the folder owned until it is done (§4, One owner) |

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
same code on Linux, macOS and Windows, x86_64 and ARM64. What it serves and
refuses is the same on each. Which files it believes, and whom it serves,
is each system's own (Places).

### What each way in serves

| Connection | Desktop command line | Standalone | MCP (deprecated) |
|---|---|---|---|
| PostgreSQL, MySQL, MariaDB at **Read** | Schema, SQL, published queries | Schema, SQL, published queries | Schema, SQL |
| SQLite at **Read** | Schema, SQL, published queries | Schema, SQL, published queries, on a snapshot only an administrator can change | Schema, SQL |
| Files at **Read** | Schema, SQL, published queries without `decimal` parameters | The profile is refused | Schema, SQL |
| BigQuery at **Read** | Schema, SQL without `EXPLAIN`, published queries. A query job, with no transaction | The profile is refused | Schema, SQL without `EXPLAIN` |
| PostgreSQL, MySQL, MariaDB, SQLite at **Published queries** | Published queries alone | Published queries alone | Not listed, unknown by name |
| Files, BigQuery at **Published queries** | Published queries alone | The profile is refused | Not listed, unknown by name |
| Redis at **Names**, or **Names and values** | `keys`, `inspect`, `ttl` | The profile is refused | Not listed, unknown by name |
| Any at **Off** | Not listed, unknown by name | A profile lists only what it serves | Not listed, unknown by name |

The desktop command line and MCP are answered by whichever Tabletist owns the
agents folder, an open window or the background service. What is served is
the same.

### An open window and the background service

| | Open window that serves | Background service |
|---|---|---|
| Started by | The person, by opening the app | The person, by `tabletist service start`, `tabletist serve` or **Settings › Agents**. Never by another command |
| Needs | The keyring, or the person's review at each start | The keyring, unlocked, and access approved before. It asks for nothing |
| When an approval cannot be checked | The person reviews access in it | Paused: it runs and serves nothing |
| Proposals are reviewed | In its window | In a window attached to it, on Linux and macOS. On Windows, or with no display, it opens none, and no proposal it holds can be approved |
| May change what is approved | The person, in the window | It only lowers |
| Replay | In its window | From an attached window |

### One owner

`mcp.lock` in the agents folder has one owner, and only its owner serves the
desktop's programs. The service holds it for its whole life, paused too.

A stop does not wait for a look at the approvals that takes too long, as when
the keyring or the approvals' lock does not answer. That look may still
record a lowering, so it holds the folder itself, as does each job it queued
on the keyring. The folder is let go when the last of them is done, or when
the process ends. The next owner therefore finds what the look wrote, and
nothing is written behind it. A start that is given up or refused before its
first look is done keeps the folder in the same way.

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
| Standalone profile | The administrator's, for the users it names, by uid on Linux and macOS and by SID on Windows. No proposals and no Redis |

### Calls and their record

| | Desktop command line | Standalone | MCP |
|---|---|---|---|
| Proposals | Where granted | `not_in_standalone` | None |
| `--reference`, `--investigation` | `schemas`, `tables`, `describe`, `search`, `query`, `queries`, `run` | `not_in_standalone` | None |
| Replay | The person's, in the app. A run's values only where they let them be kept | None | None |
| Record of a call | The app's log. An entry that cannot be written does not hold the answer back | An audit log for each profile and user (uid or SID). Required by default, and then no entry means no answer | The app's log |

A standalone refusal that comes before a database is chosen is not in the
audit log. The app's log never has a published query's SQL, a proposal's
SQL, values or keys, or a Redis key. A missing entry in the app's log is no
proof that a call was not made.

### Places

"Provision a profile" in
`docs/src/content/docs/standalone-command-line.md` is what an administrator
goes by. `crates/tabletist-runtime/src/standalone/place.rs` compiles them in,
and no variable, flag or file moves them. The reasons are in
`2026-12-25-standalone-cross-platform-design.md`. What a maintainer has to
keep in mind is where the systems differ:

| | Linux | macOS | Windows |
|---|---|---|---|
| Root | `/etc/tabletist/standalone` | `/Library/Application Support/Tabletist/Standalone` | `ProgramData\Tabletist\Standalone` on the drive Windows says it is on, never read from a variable |
| Policy | The app's file, `/etc/tabletist/managed.toml`. Optional | The app's file, `managed.toml` in the folder above the root. Optional | `managed.toml` in the root, for standalone alone. **Required**: without it every connection is forbidden |
| Audit log | `/var/lib/tabletist/standalone/audit/<profile>/<uid>` | `audit/<profile>/<uid>` in the root | `audit\<profile>\<SID>` in the root |
| Who is served | `allowed_uids`, never root | `allowed_uids`, never root or a member of `admin` | `allowed_sids`, never an administrator, elevated or not |

A profile names one system's users. `allowed_sids` is refused on Linux and
macOS, and `allowed_uids` on Windows. The app's own files are in
`docs/src/content/docs/files-and-command-line.md`.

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
of the other: an app of revision 4 may say `tracked_calls`, and is then sent
tracked SQL and still no key. Standalone negotiates nothing, since its
service is in the same process.

### What standard error ends with

With `--format json` or `jsonl` a command that fails writes its error as one
line of JSON on standard error. Where the answer to `propose` or `proposal`
could not be written, a note about the proposal may stand before the error,
and the service's note for the person never comes after it.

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
| Revisions and features | `crates/tabletist-access/src/wire.rs`; `crates/tabletist-core/src/cli.rs` | What the app answers: `crates/tabletist-access/tests/`: `keys.rs`, `tracked.rs`, `proposed.rs`. What the command line sends: `crates/tabletist-core/src/cli.rs` |
| Redis | `crates/tabletist-access/src/keys.rs` | `crates/tabletist-access/tests/keys.rs`; `tests/redis_access.rs` |
| Proposals | `crates/tabletist-core/src/backend/proposals.rs`; `crates/tabletist-db/src/proposal.rs` | `crates/tabletist-core/src/backend/proposals/tests.rs`; `crates/tabletist-db/tests/proposals.rs`; `src/ui/proposals_live_tests.rs` |
| A lost answer | `unanswered` in `crates/tabletist-cli/src/front.rs` | `crates/tabletist-core/src/cli.rs`; `tests/cli.rs`; `tests/skill.rs`; with the service, `crates/tabletist-core/tests/service/proposals.rs` |
| Replay | `crates/tabletist-core/src/backend/agents/replay.rs`, `seal.rs` | `crates/tabletist-core/src/backend/agents/replay/tests.rs`; `crates/tabletist-access/tests/replay.rs` |
| Standalone places | `crates/tabletist-runtime/src/standalone/place.rs` | the native suites below |
| Standalone trust and identity | `crates/tabletist-runtime/src/standalone/`: `trust.rs`, `trust/`, `acl.rs`, `sid.rs`, `user.rs` | Rules on every system: `acl/tests.rs`. Reading the system: `tests.rs`, `tests/macos.rs`, `tests/windows.rs` there |
| Standalone profiles, policy and audit | `crates/tabletist-runtime/src/standalone/`: `profile.rs`, `effective.rs`, `audit.rs`, `audit/` | `tests.rs` there; `crates/tabletist-runtime/tests/profiles.rs` (Linux) |
| Standalone as installed | both programs | Linux: `crates/tabletist-cli/tests/standalone/scenarios.rs`, `servers.rs`. macOS: `native.rs` there. Windows: `native_windows.rs` there |
| Who owns the folder, starting and stopping | `crates/tabletist-core/src/ownership.rs`; `crates/tabletist-core/src/service/`: `run.rs`, `launch.rs`, `commands.rs` | `run/tests.rs`, `launch/tests.rs` there; `crates/tabletist-core/tests/service/lifecycle.rs` |
| What the service serves, and when it pauses | `crates/tabletist-core/src/service/policy.rs`; `crates/tabletist-core/src/backend/agents/gate.rs` | `policy/tests.rs` there; `crates/tabletist-core/tests/service/`: `refusals.rs`, `freshness.rs`, `reads.rs`, `redis.rs` |
| App windows attached to the service, approvals through them, and a whole workflow | `crates/tabletist-core/src/service/desktops.rs`; `crates/tabletist-core/src/link.rs`; `src/app/beside.rs` | `desktops/tests.rs` there; `crates/tabletist-core/tests/service/`: `authority.rs`, `desktops.rs`, `proposals.rs`, `servers.rs`, `replays.rs`; `src/ui/proposals_tests.rs` |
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
9. The agents folder has one owner. Nothing a background service started
   writes the approvals after the next owner has the folder.
10. The background service only lowers access. It approves nothing.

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
- The Linux scenarios do not run on macOS or Windows. The native suites
  hold a set of their own. App-only commands are among it, but not a tracked
  `run` or `service stop`. The native suites run on CI's disposable machines
  alone, so a change to them is checked nowhere else.
- The service's process tests run on Linux, macOS and Windows, but not all
  of them. `desktops.rs`, `proposals.rs` and `replays.rs` are for Linux and
  macOS, where the service opens windows. `servers.rs` is for Linux. CI runs
  the suite on x86_64 Linux and Windows and on Apple silicon, and on no
  other processor.
- The service's Redis tests skip, and pass, without `redis-server`, which CI
  installs on Linux alone. The test of a proposal's unwritten answer needs
  `/dev/full`, and is for Linux.
- No process test has an MCP session with the service, a stop while `propose`
  waits or while a write commits, or standalone beside a service that runs.
  The plan lists these. The whole workflow is tested on SQLite alone.
- On macOS and Windows standalone is tested on SQLite. Its PostgreSQL, MySQL
  and MariaDB tests run on Linux alone.
- Ctrl+C in standalone mode on Windows has no native test.
- On Linux ARM64 the release archive is installed and run. The scenarios run
  on x86_64.
- The Windows app reads no administrator's policy. The policy file for
  standalone mode has no effect on the app.
- Server, Redis and standalone tests skip, and pass, where the host lacks
  what they need. A report names what ran and what skipped.

## 7. Acceptance

Stage A is accepted when the plan's checks have run on its commits, each
skip is named, and its diff is reviewed. The phase is accepted when Stage B
has been too, on `main` with #506 and #510 in it.
