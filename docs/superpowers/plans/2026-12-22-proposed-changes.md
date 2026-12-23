# Phase 3: proposed changes, implementation plan

> **For agentic workers:** carried out batch by batch, each reviewed before
> the next starts. Steps use checkbox (`- [ ]`) syntax. No batch starts
> before the design
> (`docs/superpowers/specs/2026-12-22-proposed-changes-design.md`) is
> accepted.

**Goal:** a program with Read on a writable Local, Dev or Staging
PostgreSQL, MySQL, MariaDB or SQLite connection, and an anchored proposal
grant for a table and operation, proposes one table's change (structured,
or one `INSERT`/`UPDATE`/`DELETE` with placeholders); the person approves
it once in the desktop; it is written once, only while the reviewed rows
and table are exactly as shown.

**Architecture:** one immutable `ChangePlan` (`tabletist-db/src/proposal.rs`)
holding every statement that will run, built with bound values from
either input by a strict subset parser and one consistent read-only
preview; held in memory by one backend actor
(`tabletist-core/src/backend/proposals.rs`), the only status there is;
executed by the actor alone on a session opened for the approval: lock,
re-pin, locking re-read with full preimage, keyed statements, current
read back, policy-epoch admission at enqueue, start, pre-DML and commit.
`tabletist-access` gains requests and statuses, never a write.

**Baseline:** `750e4e59`; branch `phase3-proposals-8dCVu01x`; worktree
`/home/igor/Work/tabletist/.claude/worktrees/phase3-8dCVu01x`. Cargo is
`~/.cargo/bin/cargo`, `CARGO_TARGET_DIR` the worktree's `target/` (never
`/tmp`, never `target/reviewer`). Local commits per topic, no push.

**Dependencies:** none new but `same-file` (already in `Cargo.lock` through
`walkdir`), made a direct dependency of `tabletist-db` for SQLite file
identity, explained in its `Cargo.toml`.

## Checks (each batch, before its status)

```
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace --all-targets
RUSTDOCFLAGS='-D warnings' cargo doc --locked --workspace --no-deps
assets/i18n/update.sh && assets/i18n/update.sh --check     # batches with strings
(cd docs && npm ci && npm run check)                      # batch 5
```

Server suites where `ss -ltn` shows 55432, 53306, 53307, with the
privileged test URLs (each test makes and drops its own schema, database
or file, and creates restricted users where it needs them):

```
TABLETIST_TEST_PG_URL=postgres://tabletist:tabletist@localhost:55432/tabletist \
TABLETIST_TEST_MYSQL_URL=mysql://tabletist:tabletist@localhost:53306/tabletist \
  cargo test --locked -p tabletist-db --test proposals
TABLETIST_TEST_MYSQL_URL=mysql://tabletist:tabletist@localhost:53307/tabletist \
  cargo test --locked -p tabletist-db --test proposals      # MariaDB
```

`proposals.rs` is added to `ci.yml`'s PostgreSQL, MySQL and MariaDB jobs
in the batch that creates it. Where the fixture user cannot create users
or lacks `PROCESS`, the test says "skipped: <privilege>" and the status
report lists it. Each status lists engines run, skipped and compiled only.

## Batch 1: grant, policy, lifecycle model, audit events

Nothing reachable by programs.

- [x] **1.1 Files**: `Agents.propose` with tables, operations and limits
  (`connections.rs`, `connections/file.rs`); version 14 only when used.
  Tests: 13 reads as off; 14 written only with a grant; without one the
  file is 13 byte for byte; 15 refused.
- [x] **1.2 Administrator**: `proposals = false`, `proposal_rows_max`,
  `proposal_pending_max` (`managed.rs`); `proposals = true` refused (a
  policy only forbids). Tests: each key, bounds, least of rules.
- [x] **1.3 Record**: `ProposeGrant { environment, writable, tables,
  rows, bytes, pending, expiry_s }` on `Granted`; record version 2 only
  with a grant; `Edit::Propose` (off lowers at once, on only from its own
  confirmation); every other `Edit` copies the record's `propose`.
  `Held::Propose`. Tests: Phase 2 record bytes round trip; version 2
  refused by the Phase 2 reader (`Newer`); Keep all, Keep one and the
  held bar's Keep leave `Held::Propose` held; a level edit with the files
  asking for a grant keeps the record's (none); an environment or
  writable change drops the grant from what is in force.
- [x] **1.4 Effective decision** `approvals::proposable(...)`: every row
  of the spec's §2 table, exhaustive matches, anchored record required
  (session-only kept state never proposes). One table-driven test over
  the whole matrix; `tests/agent_access.rs` covers the new files.
- [x] **1.5 Lifecycle model** (`tabletist-core/src/proposals.rs`, no
  I/O): `State` (pending, executing, committing, committed, rejected,
  expired, revoked, stale, failed, uncertain), `step(state, event)`,
  every pair tested; ids `prop_` + 128 random bits; `Debug` counts only.
- [x] **1.6 Store and epochs**: in-memory store, bounds (pending per
  connection and 50 in all, 16 MB of plans, 1 executing and 4 queued per
  connection, 8 in all), finished ones for an hour (500), monotonic
  expiry on `tokio::time::Instant` (tests pause time); per-connection
  policy epoch raised on every change of the effective grant. Tests:
  bounds; A to B to A raises the epoch twice.
- [x] **1.7 Audit events** in the log of calls (no schema change):
  event rows with id, connection id, operation kind, counts, state, code;
  `sql`, `params` NULL. Tests: a row holds no SQL, binding, reason,
  table or column name, key or digest (built from a proposal full of
  marker strings and searched); nothing reads these rows for a status.
- [x] Checks; status. **Gate.**

## Batch 2: vertical slice, structured keyed updates

- [x] **2.1 `ChangePlan`**: types, the plan's `statements` built from
  `Dialect` builders with bound values, canonical JSON digest, `Debug`
  counts only. Tests: digest stable, changes with any value or
  statement; statements hold no value in their text.
- [x] **2.2 Consistent preview and pins** per engine
  (`proposal/{pg,mysql,sqlite}.rs`): one read-only snapshot transaction;
  schema-qualified catalog functions; resolution rules (no `pg_temp`, no
  temporary table, `main` only); the §6 pins (database and table OIDs;
  InnoDB table id and server id; SQLite file identity, `schema_version`,
  `rootpage`, DDL digest); column types (§4); refused effects (§7);
  privileges. Tests per engine on a made schema: each pin read; a
  temporary table of the same name does not resolve (PostgreSQL); every
  §7 refusal the engine can make; MySQL without `TRIGGER` and without
  `PROCESS` refused (`metadata_not_visible`).
- [x] **2.3 Structured reader** (strict JSON, the wire's duplicate-key
  reader; one table; key = primary key; integer and text values). Tests:
  every structured refusal, by code, no value in a sentence.
- [x] **2.4 Execution** `Connection::apply_plan(plan, admit, stop,
  hooks)` for updates: lock first (PostgreSQL `SHARE ROW EXCLUSIVE`;
  MySQL session RR verified inside the transaction, table hold, `FORCE
  INDEX (PRIMARY) … FOR UPDATE`; SQLite `BEGIN IMMEDIATE`, `OR ABORT`),
  re-pin, locking re-read with full preimage, admission callback before
  DML and before `COMMIT`, keyed updates, current read back. `hooks`
  (feature `testing`) pause between steps and drop the connection after
  `COMMIT`. Tests per engine: the §9 timelines (stale on a committed
  matching change, waits when after the lock, busy on an uncommitted row,
  stale on DDL and on drop and remake), equal-count key substitution,
  a change in an unset column, a later row's failure rolling back the
  earlier, `uncertain` after a dropped `COMMIT`.
- [x] **2.5 Actor** `backend/proposals.rs`: submit (bounded preview on
  the gateway's read-only session, released before answering), status
  (gated as §10), approve (digest compare and swap), per-connection
  queue, four admissions under a mutex never held across I/O, expiry
  timer, audit events, lowering hooks from `set_policy` and approvals
  writes. Tests: double approve; wrong digest; expiry; a lowering at
  each admission (rolled back before the commit admission, reported after
  it); a lowering while step 3 waits on a lock takes effect at once; A to
  B to A; two approvals of overlapping proposals at once (one commits,
  one stale).
- [x] **2.6 Wire and service**: `REVISION = 4`, `Request::Propose`,
  `Request::Proposal`, codes, `Gateway` default methods (MCP proposes
  nothing). The service's revision check made general (`request.revision()
  > session revision`). Tests: direct lines at revision 3 (the in-process
  client of `backend/agents.rs`, which serves 3) and from MCP refused
  unread; strictness; status gating (another connection, a changed target
  or environment, a table now hidden: `unknown_proposal`); nothing told
  holds §13's items.
- [x] **2.7 CLI**: `propose --json-stdin`, `proposal <id>`, help, help
  JSON, completion, `app_too_old`. Tests (`tests/cli.rs`, real binary,
  SQLite): submit writes nothing; status from a later invocation; exit
  codes.
- [x] Checks with every engine available; status. **Gate.**

## Batch 3: desktop inbox and review

- [x] **3.1 State and actions**: `App.proposals` from backend events;
  `Action::OpenProposals`, `OpenProposal(id)`, `ApproveProposal { id,
  digest }`, `RejectProposal { id }`; views push actions only.
- [x] **3.2 Indicator** without focus. Test: arrival while the SQL editor
  types leaves focus and caret.
- [x] **3.3 Inbox and review** (`src/ui/proposals.rs`, both looks): As
  sent, Rows (accessible read-only grid, before and after), What will run
  (the plan's own statements and values), target, reason quoted. Through
  `TextRole`s, `focus.rs`, gettext, keymap.
- [x] **3.4 Two deliberate acts**: the "I have checked the N rows above"
  box, then Approve, armed one second after the last change; any change
  unticks; nothing focused on open; no Enter activation; no approving
  key. Tests: Enter does nothing; Approve disabled until ticked and
  armed; a status change unticks; Tab, Space, Tab, Space approves; typing
  elsewhere approves nothing.
- [x] **3.5 Outcomes** in place; stale offers no overwrite; history line
  without table, SQL or value.
- [x] **3.6 Grant confirmation**: the connection's Agents row and the
  "Let programs propose changes to these tables" confirmation (tables,
  operations, limits, environment, writable state); `Held::Propose` shown
  in Review programmatic access and never kept by Keep all. Tests: Keep
  all leaves it held; the confirmation writes it; off revokes pending at
  once.
- [x] i18n; checks; status with headless shots looked at by eye, kept
  local. **Gate.**

## Batch 4: inserts, deletes, multi-row, custom SQL

- [x] **4.1 Structured insert and delete**: every column named, `absent`
  keys, cascades and `ON UPDATE` references refused, MySQL
  `AUTO_INCREMENT` refused for inserts, invisible references refused.
  Tests per engine, a reference from a table the restricted user cannot
  see included.
- [x] **4.2 Mixed structured** changes on one table, one transaction,
  rollback on any failure.
- [x] **4.3 SQL subset parser** (`proposal/sql.rs`): sqlparser, positive
  walk, tokenizer cross-check, comments, literals and casts refused,
  placeholders typed by column, bounds. Table-driven tests per dialect
  for every row of the spec's §4 table.
- [x] **4.4 SQL preview and execution** for all three families on every
  engine: the predicate built by `Dialect::predicate` with bound values;
  multi-row predicates (`IN`, `BETWEEN`, `OR`, `IS NULL`) over integer
  and text columns; the §9 timelines with SQL predicates; over-limit
  refused; As sent and What will run both in the plan.
- [x] **4.5 Review** each engine and operation separately; gaps fail
  closed and are listed in the status.
- [x] Checks with every engine; status. **Gate.**

## Batch 5: diagnostics, guidance, docs, translations, end to end

- [x] **5.1** `doctor` reports whether the app proposes; help examples.
- [x] **5.2** `skills/tabletist/SKILL.md` "Proposing a change" (spec
  §14); `tests/skill.rs`.
- [x] **5.3** Docs: `proposed-changes.md` (new, sidebar), `agents.md`
  (with the trust limits), `command-line.md`, `editing-data.md`,
  `administrator-policy.md`, `connections-file.md`,
  `keyboard-shortcuts.md`; quoted output as the binary printed it.
- [ ] **5.4** Translations: `update.sh`, `--check`.
- [x] **5.5** End to end: both forms through the real binary, approved in
  the headless desktop, `proposal` reads `committed`; data unchanged
  after reject, expiry, revocation and a connection edit; restart gives
  `unknown_proposal`. SQLite in process; servers where up.
- [ ] **5.6** `query`, `run`, `queries`, Ask and MCP tests unchanged.
- [x] **5.7** Review of batch 5 (departures 70 to 73): the server end to
  end test held to the user's grants (MySQL and MariaDB need `PROCESS`
  and a direct `TRIGGER`; without them each form is refused and the
  approval part skipped), typed row checks; the program built by the
  tests; the website's restrictions as built (every MySQL proposal's
  privileges, `AUTOINCREMENT`, inserts of integer and text tables,
  comparisons with placeholders only, each engine's lock, no writable
  session while a proposal waits, commit admission, limits, same-state
  rows, SQLite's file); `expired` and `failed` said as they happen;
  every example proposal tested as written.
- [x] **5.8** PR #501 follow-up (departures 74 and 75): the proposals
  schema made by the tests' first connection; a restart or stop revokes
  proposals before the old listener stops, and a failed restart serves
  none; MySQL's partial revokes count no global `TRIGGER`. Then CI's
  Windows path (the confirmation's file as the grant binds it, escaped),
  the rpm's end to end tests (`TABLETIST_TEST_PROGRAM`, and either of
  cargo's layouts), and skip notices that say what the user lacks.
- [ ] Full checks; final status with the supported SQL and engine
  matrix, defaults, evidence, commits and limitations. **Gate:** review
  of the whole diff against `750e4e59`.

## Each review's checklist

- Departures added to the spec with why; tests fail without the change.
- Engines run, skipped (with the privilege missing), compiled only.
- No `==`, `matches!` or `_` on `Driver`, `Dialect`, `AgentAccess`,
  `Environment`; no `unsafe`; keys only in the keymap; no view taking
  `App`; no em dashes.
- None of §13's items in logs, refusals, statuses, history or `Debug`.
