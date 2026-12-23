# Phase 3: proposed changes, implementation plan

> **For agentic workers:** this plan is carried out batch by batch, each
> batch reviewed before the next starts. Steps use checkbox (`- [ ]`)
> syntax for tracking. No batch starts before the design
> (`docs/superpowers/specs/2026-12-22-proposed-changes-design.md`) is
> reviewed and accepted.

**Goal:** programs that may read a writable, non-production PostgreSQL,
MySQL, MariaDB or SQLite connection can propose one table's change, as
structured JSON or as one `INSERT`/`UPDATE`/`DELETE` with bound values;
the person approves it once in the desktop, and it is written once, in one
transaction, only while the reviewed rows and table are exactly as shown.

**Architecture:** one immutable `ChangePlan` (`tabletist-db/src/proposal.rs`)
built from either input by a strict parser and the catalog, previewed on
the program's read-only session, held in memory by one backend actor
(`tabletist-core/src/backend/proposals.rs`), and executed only by that
actor on a session the backend opens for the approval: lock, re-read pins,
re-evaluate the predicate with full preimage comparison, keyed DML from the
existing `Dialect` builders, read back, a commit boundary shared with
revocation. `tabletist-access` gains requests and statuses, never a write
method.

**Tech stack:** Rust workspace as it is; sqlparser 0.63 (already a
dependency); sha2, uuid (already dependencies). No new crate.

**Baseline:** `750e4e59` (merge of #500), branch
`phase3-proposals-8dCVu01x`, worktree
`/home/igor/Work/tabletist/.claude/worktrees/phase3-8dCVu01x`. Builds keep
`CARGO_TARGET_DIR` inside the worktree's `target/` (not `/tmp`); cargo is
`~/.cargo/bin/cargo`.

## Checks (every batch, before its status report)

```
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace --all-targets
RUSTDOCFLAGS='-D warnings' cargo doc --locked --workspace --no-deps
assets/i18n/update.sh && assets/i18n/update.sh --check      # batches with strings
(cd docs && npm ci && npm run check)                       # batch 5, and any docs change
```

Database suites, where the servers are up (`ss -ltn` for 55432, 53306,
53307):

```
TABLETIST_TEST_PG_URL=postgres://tabletist:tabletist@localhost:55432/tabletist \
TABLETIST_TEST_MYSQL_URL=mysql://tabletist:tabletist@localhost:53306/tabletist \
  cargo test --locked -p tabletist-db --test agent --test proposals
TABLETIST_TEST_MYSQL_URL=mysql://tabletist:tabletist@localhost:53307/tabletist \
  cargo test --locked -p tabletist-db --test proposals          # MariaDB
```

A new server test file is added to `ci.yml`'s PostgreSQL, MySQL and
MariaDB jobs in the batch that adds it. Each status report lists which
engines ran, which printed "skipped", and every `#[ignore]` added.

## File map

| File | Change |
|---|---|
| `crates/tabletist-db/src/proposal.rs` (+ `proposal/`) | new: `ChangePlan`, `Pinned`, `Predicate`, `Before`, `Effect`, `Precondition`, canonical JSON and digest, the SQL subset parser, the structured reader's catalog half |
| `crates/tabletist-db/src/proposal/{pg,mysql,sqlite}.rs` | new: pins, effects, visibility, preview read, execution per engine |
| `crates/tabletist-db/src/dialect.rs` | `Dialect::predicate` (render a `Predicate` with bound parameters), `Dialect::lock_for_plan` |
| `crates/tabletist-db/src/lib.rs` | `Connection::pin_and_preview`, `Connection::apply_plan`, exhaustive over `Driver` |
| `crates/tabletist-db/tests/proposals.rs` | new: engine suites (SQLite always; servers by env) |
| `crates/tabletist-access/src/proposals.rs` | new: `propose`, `proposal`, `withdraw` operations; `ProposalStatus` |
| `crates/tabletist-access/src/{wire,service,refusal,gateway,log}.rs` | revision 4 requests, codes, `Gateway::propose`/`proposal`/`withdraw` defaults, log schema 2 |
| `crates/tabletist-core/src/connections.rs`, `connections/file.rs` | `Agents.propose`, file version 14 only when used |
| `crates/tabletist-core/src/managed.rs` | `proposals`, `proposal_rows_max`, `proposal_pending_max` |
| `crates/tabletist-core/src/approvals.rs`, `approvals/standing.rs` | `ProposeGrant`, record version 2 when used, `Held::Propose`, `Edit::Propose` |
| `crates/tabletist-core/src/backend/proposals.rs` | new: the actor, states, timers, revocation guard, execution queue |
| `crates/tabletist-core/src/backend/agents.rs` | `AppGateway` proposal methods; lowering hooks into the actor |
| `crates/tabletist-core/src/cli.rs`, `cli/output.rs`, `src/entrypoint.rs`, `src/entrypoint/help.rs` | `propose`, `proposal` |
| `src/app/proposals.rs`, `src/ui/proposals.rs`, `src/ui/proposals_tests.rs` | inbox, review, actions |
| `crates/tabletist-core/src/keymap.rs` | `OpenProposals` (keys in both looks), `ApproveProposal` (no key) |
| `skills/tabletist/SKILL.md`, `docs/src/content/docs/*.md`, `docs/src/sidebar.mjs` | batch 5 |

## Batch 1: grants, policy, capabilities, lifecycle model, audit

Nothing reachable by programs yet: the model and its tests.

- [ ] **1.1 `Agents.propose`** in `connections.rs`/`file.rs`: `#[serde(default)]
  bool`; written only when true; the file is version 14 only when some
  connection has it (`file.rs` picks the version as it picks 12 and 13).
  Tests: a version 13 file reads `propose = false` everywhere; a file with
  `propose = true` writes 14; one without writes 13 byte for byte;
  version 15 is refused.
- [ ] **1.2 Administrator**: `Rule.proposals: Option<bool>` (`false`
  forbids; `true` refused as "a policy can only forbid"),
  `proposal_rows_max` (1..=1000), `proposal_pending_max` (1..=100).
  Tests: each key read, out-of-range refused (policy unreadable, fails
  closed), the least of several rules.
- [ ] **1.3 Record**: `ProposeGrant { rows, pending, expiry_s }` on
  `Granted` (`#[serde(default, skip_serializing_if = "Option::is_none")]`),
  bounds checked in the record's validation; `VERSION` stays 1 for a
  record without any grant, 2 with one; reading accepts 1 and 2, refuses
  3. `Edit::Propose { connection, grant: Option<ProposeGrant>, target,
  guards }` (off lowers at once). `Held::Propose`. Tests: a Phase 2
  record fixture (bytes from the baseline's tests) reads and rewrites byte
  for byte; a version 2 record is refused by a copy of Phase 2's reader
  (fixture test: `Record` deserialized with `version` 2 → `Newer`); a
  grant with another target or looser guards is held; turning off lowers
  without a write; limits above the approved are held.
- [ ] **1.4 Effective decision**: `approvals::proposable(...) ->
  Result<ProposeLimits, ProposeRefusal>` with every condition of the
  spec's §2 table, each an exhaustive `match` on `AgentAccess`, `Driver`,
  `Environment` (no `_`). `tests/agent_access.rs` extended: no
  comparison of `AgentAccess` in the new files. Tests: the full matrix of
  level × grant × read-only × environment × driver × administrator, one
  table-driven test whose rows are the spec's matrix.
- [ ] **1.5 Lifecycle model** in `tabletist-core/src/proposals.rs` (new,
  no I/O): `State` (`Pending`, `Executing`, `Committed`, `Rejected`,
  `Expired`, `Revoked`, `Withdrawn`, `Stale`, `Failed`, `Uncertain`),
  `Transition`, `fn step(state, event) -> Result<State, Refused>`; every
  pair tested (allowed and refused); ids `prop_` + 128 random bits base32;
  `Debug` without values.
- [ ] **1.6 Bounded pending state**: the store (in memory) with per
  connection and global bounds, terminal retention (1 hour, 1,000),
  expiry by a clock injected for tests (`util::pin_now`).
- [ ] **1.7 Log schema 2**: `proposals` table; migration from 1 in one
  transaction; status lookup; on open, `pending` → `expired (restart)`,
  `executing` → `uncertain`. Tests: migrate a schema 1 fixture; restart
  marks; no SQL or value columns in the new table (a test reads the
  schema).
- [ ] **1.8 Upgrade**: a test builds Phase 2's files and record, starts
  the app model, and asserts no connection is proposable.
- [ ] Checks; status report. **Gate:** review of batch 1.

## Batch 2: vertical slice, structured keyed updates

Structured `update` only, on SQLite first and then PostgreSQL, MySQL and
MariaDB; CLI submission and status; read-only preview; execution behind a
test-only approval hook (the desktop comes in batch 3, so no UI path
approves yet).

- [ ] **2.1 `ChangePlan`** types, canonical JSON, digest, `Debug`
  without values. Tests: digest stable across runs, changes with any
  value, row order normalised by key, floats by bits.
- [ ] **2.2 Pins per engine** (`proposal/{pg,mysql,sqlite}.rs`): identity,
  shape, effects, visibility, connection identity, as the spec's §6 table.
  Tests per engine: each pin read on the Bookshop; `book_covers` refused
  (trigger) on PostgreSQL and SQLite; `stock_moves` refused (partitioned);
  a MyISAM table refused (MySQL test creates one); RLS refused; MySQL
  without `TRIGGER` privilege refused (`metadata_not_visible`, the test
  creates a user where the server allows).
- [ ] **2.3 Structured reader**: strict JSON (the wire's duplicate-key reader, as `wire::read_values` uses),
  table resolution, key = primary key exactly, values by column type
  through `contract`. Tests: every refusal of §4's structured rules, by
  code and without values in the sentence.
- [ ] **2.4 Preview**: `Connection::pin_and_preview(plan_input, sources,
  limits)` on the read-only session: rows by key, every column, `LIMIT
  rows + 1`; masked column on the table refused; hidden table
  `table_hidden`. Tests: no write happens (a fixture checksum before and
  after on every engine), over-limit refused, a missing key refused
  (`unknown_row`).
- [ ] **2.5 Execution** `Connection::apply_plan(plan, stop, hooks)` for
  updates: per-engine begin and lock, step 2 re-pin, step 3 full preimage,
  keyed `UPDATE` via `Dialect::update_row`, step 5 read back, commit
  boundary callback, `COMMIT`; `PlanOutcome { Committed, Stale(Why),
  Failed(code), Uncertain }`. `hooks` (testing feature only) pause at each
  step and can drop the connection after `COMMIT` is sent. Tests per
  engine: the spec's §9 timelines for updates (stale on a changed unset
  column, equal-count key substitution, busy on an uncommitted lock,
  stale on DDL, stale on drop and recreate, rollback when the second of
  two rows fails a constraint, uncertain on a dropped connection after
  `COMMIT`).
- [ ] **2.6 Actor** `backend/proposals.rs`: submit (bounded preview on
  the gateway's session), status, withdraw, approve (digest compare and
  swap), the per connection execution queue, the revocation guard,
  expiry timer, log rows. Lowering hooks from `set_policy` and the
  approvals write. Tests: double approve, a wrong digest, approval after
  expiry, revocation at each pause point of 2.5 (before the boundary:
  revoked, nothing written; after: committed).
- [ ] **2.7 Access and wire**: `REVISION = 4`; `Request::Propose`,
  `Proposal`, `Withdraw`; new codes; `Gateway` default methods (MCP's
  gateway proposes nothing); `proposals.rs` operations; log rows. Tests:
  the permission matrix at the service; a direct wire line from a
  revision 3 session refused unparsed; duplicate keys, unknown fields,
  `changes` with `sql` refused; status for another connection's id
  `unknown_proposal`; nothing a caller is told holds a value, key or
  database words.
- [ ] **2.8 CLI**: `tabletist propose --json-stdin`, `tabletist proposal
  [--wait] [--withdraw]`, help, help JSON, completion, `app_too_old`
  against revision 3. Tests (`tests/cli.rs`, the real binary over the
  app's service on SQLite): submit leaves the data unchanged; status from
  a second invocation after the first exited; `--wait` times out on
  pending; exit codes.
- [ ] Checks (SQLite, PostgreSQL, MySQL, MariaDB suites); status report.
  **Gate:** review of batch 2, including the per-engine timeline tests.

## Batch 3: desktop inbox and review

- [ ] **3.1 State and actions**: `App.proposals` mirrors the actor's
  pending and recent list (events from the backend); `Action::OpenProposals`,
  `OpenProposal(id)`, `ApproveProposal { id, digest }`,
  `RejectProposal { id, note }`. Views push actions; `App::apply` sends
  them; no view mutates state.
- [ ] **3.2 Indicator**: the Agents tab count and the status-bar line;
  no focus change, no window raised. Test: a proposal arriving while the
  SQL editor has the keyboard leaves focus and caret where they were.
- [ ] **3.3 Inbox and review views** (`src/ui/proposals.rs`, both looks,
  Omarchy's own keys from the keymap): rows; review with target in words,
  reason quoted, expiry, As sent, Rows (before/after grid read-only, each
  cell an AccessKit node named "<column>, before: …, after: …"), What will
  run (`review::of`), Also happens, counts. Typography through
  `TextRole`s; focus through `focus.rs`; strings through gettext.
- [ ] **3.4 Approve safety**: no default button; Enter/Space with another
  control focused do nothing; arming delay one second after a changed
  draw; `ApproveProposal` command with no key; the dialog never opens by
  itself. Tests: Enter in the review does nothing; Space on Reject rejects;
  Tab to Approve and Space approves only after arming; typing in a field
  of another window approves nothing; a status change while hovering
  rearms.
- [ ] **3.5 Outcomes**: executing, committed, stale (what differed),
  failed (code and the database's words, to the person only), uncertain
  (Open the table); no overwrite offered. Reject with note. History line.
- [ ] **3.6 Grant controls**: the connection's Agents row, "Programs may
  propose changes" with its limits; writes `Edit::Propose`; the held bar
  and Review programmatic access show `Held::Propose`. Tests: turning on
  needs the review; turning off revokes pending at once.
- [ ] i18n update and check; checks; status report with headless shots
  looked at by eye (kept local, never pushed). **Gate:** review of
  batch 3.

## Batch 4: inserts, deletes, bounded multi-row, custom SQL

- [ ] **4.1 Structured insert and delete**: explicit keys, `Absent`
  precondition, effects (defaults constant only, identity always refused,
  counters disclosed, cascades refused, inbound references with actions
  refused, MySQL visibility of inbound references). Tests per engine and
  per §7 row.
- [ ] **4.2 Mixed structured proposals** on one table (updates, deletes,
  inserts; one per key): one transaction, keyed statements in the
  `ChangeSet` order (inserts, updates, deletes), rollback on any failure.
- [ ] **4.3 SQL subset parser** (`proposal/sql.rs`): sqlparser's dialect
  parse, positive AST walk to `Predicate`, `SET`, `VALUES`; the
  tokenizer cross-check; comments refused; placeholder typing by column;
  bounds. Table-driven tests per dialect for every row of §4's table and
  the edge cases the spec's gates list; a seeded fuzz pass (no new crate:
  a deterministic generator in the test).
- [ ] **4.4 SQL preview**: the predicate rendered by `Dialect::predicate`
  with bound values, read with every column and `LIMIT rows + 1`; inserts'
  keys read. Tests: practical multi-row predicates (`BETWEEN`, `IN`,
  `OR`, `IS NULL`, `LIKE`) match exactly the fixture rows expected; the
  rendered `SELECT` never contains a value.
- [ ] **4.5 SQL execution** for all three families through 2.5's
  `apply_plan`: the predicate re-evaluated under the lock. Tests per
  engine: the §9 timelines with SQL predicates (matching insert before
  the lock: stale; after: waits and untouched; a row updated into the
  predicate: stale; out of it: stale), over-limit predicates, and the
  desktop's As sent / What will run both present in the plan.
- [ ] **4.6 Review each engine and operation** separately and record in
  the status report what was refused, as the spec's §7 says, and any gap
  found (fail closed, reported).
- [ ] Checks with all engines; status report. **Gate:** review of
  batch 4.

## Batch 5: diagnostics, guidance, docs, translations, end to end

- [ ] **5.1 CLI diagnostics**: `tabletist doctor` reports whether the
  app's revision proposes and the connections that do (no connection is
  opened); table output wording; `help` examples.
- [ ] **5.2 Skill**: `skills/tabletist/SKILL.md` "Proposing a change"
  (spec §14); `tests/skill.rs` passes.
- [ ] **5.3 Docs**: `proposed-changes.md` (new, sidebar), `agents.md`,
  `command-line.md`, `editing-data.md`, `administrator-policy.md`,
  `connections-file.md`, `keyboard-shortcuts.md` (both looks; Approve has
  no key); README line. Commands and answers quoted as the binary printed
  them over the fixtures.
- [ ] **5.4 Translations**: `update.sh` and `--check`; Russian and pt-BR
  catalogs get the new msgids (English shown until translated).
- [ ] **5.5 End to end**: both request forms through the real binary,
  approve in the headless desktop, `proposal --wait` sees `committed`;
  data unchanged after reject, expire, withdraw, revoke and a connection
  edit; restart turns pending into `expired`. SQLite in process; the
  servers where up.
- [ ] **5.6 Preservation**: `query`, `run`, `queries`, Ask and MCP's
  byte-for-byte tests pass untouched; a test asserts MCP's tool list.
- [ ] Full checks, docs `npm run check`, every engine; final status with
  the supported SQL and engine matrix, permission defaults, evidence,
  commits, limitations. **Gate:** final review of the whole diff against
  `750e4e59`.

## Gate checklist for each review

- Spec sections touched, and departures added to the spec's departures
  list with why.
- Tests named in the batch exist and fail without the change (stated how
  checked).
- Engines run, skipped, and compiled only; platforms compiled only.
- No `==`, `matches!` or `_` on `Driver`, `Dialect`, `AgentAccess`,
  `Environment` in new code; no `unsafe`; no key spelled outside the
  keymap; no view taking `App`; no em dashes.
- No value, SQL, key or database words in the app's log, a refusal, a
  status, history, or `Debug` output.
