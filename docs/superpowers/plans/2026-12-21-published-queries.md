# Phase 2: saved queries, published operations and shared descriptions: plan

Design: `docs/superpowers/specs/2026-12-21-published-queries-design.md`
(§ numbers below are its sections).

Each batch ends with `cargo fmt --all --check`, `cargo clippy --locked
--workspace --all-targets -- -D warnings`, the tests it touches and then the
workspace's, and `RUSTDOCFLAGS='-D warnings' cargo doc --locked --workspace
--no-deps`; `assets/i18n/update.sh` where strings changed; `npm run check`
in `docs/` where pages changed. Each is one commit or a few, one topic each,
and is reviewed before the next starts. Nothing new is served to programs
before batch 3, and batch 3's grant checks land before batch 4 adds a
command that reaches them.

## Batch 0. Design

- The spec and this plan. No code.

## Batch 1. Model, persistence and the approval record (`tabletist-core`, `tabletist-db`)

Files:

- `crates/tabletist-core/src/queries.rs` (new): `Query`, `QueryId`,
  `Parameter`, `ParamType { Text { choices }, Integer, Decimal, Boolean,
  Date, Timestamp, Unknown(String) }`, `Library`; the name rule; the
  bounds (§3), checked by `Library::read` and by `Library::write` alike;
  `Library::read(bytes) -> Result<Library, Unreadable>` (strict, never
  `load_json`); `Library::write() -> Result<Vec<u8>, Bound>`;
  `Change::{Save, Delete, Rename, Duplicate}` each with `base:
  Option<Query>`; `Library::apply(change) -> Result<(), Conflict>`
  comparing the entry whole with `base`.
- `crates/tabletist-core/src/queries/values.rs` (new): a value by its type
  (`Value::from_text`, `Value::from_json`), canonical forms (decimal; date
  and timestamp via `jiff`), `strict_object(bytes)` refusing duplicate
  keys at any depth, `bind(&[Parameter], &slots, values) -> Result<Vec<Param>,
  ParamProblem>` (problems name parameters, never values). Batch 3 moves
  what the service needs into `tabletist-access`.
- `crates/tabletist-core/src/approvals.rs` (new): `Record { generation,
  server, ask, connections: BTreeMap<id, Granted { level, target, guards,
  limits }>, operations: Vec<Publication>, descriptions: Vec<Shared>,
  next_revision }`; canonical bytes (sorted keys, no floats); `Anchor {
  generation, current, pending }`; `verify(bytes, anchor) -> Verified |
  Pending | Unverified`; `Record::empty()`; `Approved::in_force(files,
  managed) -> (InForce, Vec<Raised>)` (§4 step 3); the edits a write may
  make (`Edit::{Keep(Vec<Raised>), SetLevel, SetGuards, SetLimits, Server,
  Publish, Unpublish, Share, Unshare, Ask, Lower}`), each applied to the
  verified record only.
- `crates/tabletist-core/src/agents_shown.rs`: `Raised` gains `Target`,
  `Guards`, `Limits`, `Unanchored`; `Shown` stays as the file older
  versions read, written from the verified record.
- `crates/tabletist-core/src/connections.rs`: `Target` and
  `target(&SavedConnection, &[SavedConnection]) -> Result<Target, Cycle>`
  destructuring `ConnectSpec` with every field named, attachments
  recursive, password command as a SHA-256 of its arguments.
- `crates/tabletist-db/src/agent.rs`: `placeholders(dialect, sql) ->
  Result<usize, Refusal>`; `Sources::covers(&Sources) -> bool`.
- `crates/tabletist-core/src/secrets.rs`: `approvals_account(&AppDirs)`
  (`approvals/<sha256 of the state directory>`), `Keyring::anchor`,
  `set_anchor`; the memory store for tests.
- `crates/tabletist-core/src/paths.rs`: `queries_file()`,
  `descriptions_file()` (config), `approvals_file()` (state), and the
  `.lock` beside each written by the backend.
- `crates/tabletist-core/src/backend.rs`: `Command::Library(Change)`,
  `Command::Approve(Vec<Edit>, expected_generation)`; one task writes each
  file; `fs` advisory locks across the read and rename; the four-step
  write (§4); events `LibraryRead`, `LibraryConflict`, `Approved {
  record, verified }`, `ApprovalFailed`.

Not yet: `AgentAccess::Published`, the gateway's operations, any UI.

Tests (unit, in each module):

- Library: round trip; each malformed file (not JSON, newer version, each
  bound, duplicate ids, a name twice on one connection, a bad name, slots
  that skip a parameter or name a missing one) is `Unreadable` and never
  written over; a write over a bound refused; a save whose `base` differs
  in any field from the file's entry, with the same `edition`, is a
  conflict and writes nothing; two writers (two backends on one directory)
  serialize on the lock.
- Values: §5's table; i64 bounds and `9223372036854775808`; 38-digit
  decimals and trailing zeros; a JSON float for a decimal; `2026-02-30`; a
  zone; null only where nullable and only from JSON; duplicate keys at
  depth; unknown and missing names; choices; input bounds; `bind` with
  PostgreSQL `$1` twice (one slot) and `?` twice to one parameter.
- `placeholders` agrees with `check_read`'s count on the check's existing
  statements, and refuses what it refuses.
- `Sources::covers`: each way of hiding or masking less; an "only" list
  grown; an unreadable entry.
- Target: changes with every field of `ConnectSpec` but the secrets, with
  an attachment's own target changing, with the password command's
  arguments; not with name, group, colour; a cycle refused; no secret in
  its bytes (a connection with a password, a passphrase and a command
  serialized and searched).
- Record and anchor: canonical bytes stable across key order;
  `verify` for current, pending, an edit, an older generation, no anchor,
  a keyring error; the write failing at each of its four steps leaves the
  old grant or the new withdrawal in force, never a revived one; a crash
  after step 2 of a withdrawal leaves the old record unverified on start;
  a generation moved by another writer stops the write; edits apply to the
  verified record and never copy a held value.
- In force: the files granting more than the record (each kind) are held;
  less is taken and recorded; the empty record holds everything.

As built (departures 7 to 11 in the spec):

- `tabletist-access/src/contract.rs`: `Parameter`, `ParamType`,
  `valid_name`, `check_contract`, `Given`, `Bound`, `read_value`, `bind`,
  `strict_object`, the canonical `decimal`, `date` and `timestamp`.
- `tabletist-core/src/queries.rs`: `Query`, `Library::{read, write,
  apply, clashes}`, `Change::{Save, Delete}` with whole-entry compare and
  swap, `Reserved` (names publications hold), `load` and `change` under
  `queries.json.lock`, reads bounded before parsing;
  `Query::check_statement(dialect)` for the save path in batch 2.
- `tabletist-core/src/connections/target.rs`: `Target`, `target()`,
  `TargetError::{Redis, Loop, TooLarge, NotUtf8, Unwritable}` (depth 8, 64
  connections in all, no lossy paths).
- `tabletist-core/src/approvals.rs` and `approvals/store.rs`: `Record`,
  `Granted`, `Guards` (the lists, as text), `Limits`, `Publication` with
  a `pub_` token, `Edit`, `Anchor`, `verify`, `in_force`,
  `server_in_force`, `Held`; `store::{load, approve}` over `AnchorStore`
  and `RecordFile` (the keyring and the disk, or a test's faults).
  `Loaded.base` is the verified record, or an empty one. A write carries
  `store::Seen`, the anchor's exact text from the last load or write, and
  is refused (`Moved`, nothing in force) where the keyring holds another;
  after a failed step `seen` is `None` and the app reads again.
- `secrets::approvals_account(&Path)`; `util::{sha256, locked,
  read_bounded}`; `paths` as listed.
- `backend/stored.rs`: `Command::Stored(StoredCommand::{ReadLibrary,
  ChangeLibrary, ReadApprovals, Approve})` and `Event::Stored`, each on a
  blocking thread, writers serialized by the lock files. Nothing sends
  them yet; the app ignores the event.
- `tabletist-db`: `agent::placeholders -> Placeholders { count, explains
  }` (a count above `MAX_PARAMS` refused), `Sources::covers`.

## Batch 2. Desktop: the review, the library, publishing (`src/ui`, `src/app.rs`)

Built from existing patterns (spec §14): the sidebar's sections, object
tabs, the SQL editor, the conflict prompt, the held-changes bar, the
settings forms. No design-canvas step in this run (the coordinator's
decision).

Files:

- `src/app.rs`: the record read and verified at start before
  `serve_agents`; `agents_connections` built from `in_force` (§4);
  `check_agents` against the record; Keep and Put back as approval edits;
  every in-app change of access, guards, limits or the switch as its own
  edit; the review opened at start where anything is unanchored; the
  per-session keep without a keyring; `agents_shown.json` written from the
  verified record.
- `crates/tabletist-core/src/keymap.rs`: `SaveQuery`, `RunQueryForm`,
  `PublishQuery`, `ReviewAccess` with macOS, Windows and Omarchy keys.
- `crates/tabletist-core/src/model.rs`: `QueryTab` (its `QueryId`, its
  draft and the base it was read from), `RunForm`, `PublishReview` (with
  the preview's receipt), `AccessReview`; actions `SaveQueryAs`,
  `OpenQuery`, `SaveQuery`, `RunQuery`, `DuplicateQuery`, `DeleteQuery`,
  `RenameQuery`, `PreviewAsPrograms`, `Publish`, `Unpublish`,
  `KeepAccess`, `TurnOffAccess`.
- `src/ui/queries.rs`, `src/ui/query_form.rs`, `src/ui/publish_review.rs`,
  `src/ui/access_review.rs` (new; `Paint` and borrowed state in, `Action`s
  out).
- `crates/tabletist-core/src/backend.rs`: a dedicated library session per
  connection, read-only at the database, apart from every tab's;
  `Command::RunQuery` (`run_agent_read`, no sources, rows bounded by the
  editor's limit and 256 kB, the connection's timeout, cancellable);
  `Command::PreviewAsPrograms` (program sources and limits) answering rows,
  columns and a receipt; `Command::Approve(Publish { receipt })` checking
  the receipt against the library entry and the connection before writing.
- History: library runs recorded as `-- query <name> (draft|revision n)`.

Tests (headless AccessKit, `src/ui/queries_tests.rs`,
`src/ui/access_review_tests.rs`; all four looks where a look differs):

- Upgrade: settings, connections and `agents_shown.json` granting Read, no
  anchor: the review shows at start, the service lists nothing, Keep makes
  the Read grant work as before, Turn off leaves it Off; with the keyring
  refusing, the review again at the next start.
- Held changes of each new kind (target, guards, limits) shown and kept.
- Save as query makes parameters from `$1`/`?`; slots editable on SQLite;
  a taken name refused.
- Open, edit, Save; a save over an entry changed on disk with the same
  edition shows the conflict prompt; Keep mine and Take theirs.
- Validate shows `check_read`'s refusal for a write, two statements, a
  named placeholder.
- Run form: each type's field; invalid values refused; null where
  nullable; rows shown; a write refused on a writable connection; a tab
  with an open transaction is untouched by a library run.
- Duplicate, rename, delete (asks; withdraws).
- Publish: the review's contents; an unaliased expression blocks;
  Publish disabled before a preview; a draft changed after the preview
  refuses the publish and asks for another; Publish writes a publication
  with a token and revision 1; editing shows "Changed since publishing";
  Review changes publishes revision 2 with a new token; Unpublish; delete
  and remake under the name gets revision 3.
- History holds no SQL or value of a library run.
- The editor's ordinary runs and writes unchanged (existing tests).

As built (departures 13 to 22 in the spec):

- `tabletist-db/src/agent/values.rs`: the canonical `decimal`, `date` and
  `timestamp` moved here from the access crate (which re-exports them);
  `Param::{Decimal, Date, Timestamp}` sent by every driver (PostgreSQL,
  MySQL and SQLite as text, DuckDB as `Date32` and microsecond
  timestamps, BigQuery as `BIGNUMERIC`, `DATE`, `DATETIME`); `params_match`
  refuses text that is not canonical; a decimal is refused on DuckDB
  (`ParamFault::Unsupported`). Moved forward from batch 3, as the brief
  asks.
- `tabletist-core/src/approvals/standing.rs`: `Now`, `compare` (what the
  files grant against the record: raises held, lowerings as edits),
  `grant_for` (only what was said), `granted`. `agents_shown.rs` gains
  `Raised::{Target, Limits}` and `Shown::of_record`; `agents_shown.json` is
  written from the verified record and never read as an approval.
  `store::MemoryAnchor` (tests), `Failure::Draft`.
- `backend/stored.rs`: `Validate` and `Inspect` (placeholders and
  `check_statement` off the interface thread); `ChangeLibrary` checks the
  statement before a save; `Approve` carries the draft and answers
  `Failure::Draft` where the library no longer holds exactly it.
- `backend/library.rs`: a fresh read-only session for each run, apart
  from every tab's (none kept: no reuse across credentials, host keys or
  attachments); a run is registered before it is spawned, so a Cancel
  right after finds it, and an open under way is given up when it is
  stopped; `Run` checks the statement again (`check_read`, no `EXPLAIN`,
  `unguarded` for the sources), runs `run_agent_read`, keeps 256 kB of
  cells and column names, and answers a `RunFailure`, never the
  database's words. `agents::open_read_only` is shared with the service's
  sessions.
- `queries/desk.rs`: `params_from`, `QueryLink`, `QueryDetails`,
  `RunForm`, `PublishReview`, `Receipt`, `bind`, `plain_label`,
  `changed_since`, `history_line`. `model.rs`: `SqlTab.query`, the
  dialogs `AccessReview`, `QueryDetails`, `RunQuery`, `PublishQuery`,
  `QueryConflict`, `DeleteQuery`, and their actions.
- `src/app/approvals.rs`: the record read at start (nothing served until
  it is), keep and put back as edits, the app's own changes approved,
  `within_approval` capping what `agents_connections` sends, the
  per-session keep without a keyring, the review opened at start.
  `src/app/library.rs`: save as, open, save with the conflict prompt,
  validate, details, duplicate, delete, run, preview, publish with the
  receipt taken once and checked again, unpublish.
- `src/ui/queries.rs` (the bar over a saved query's editor, the sidebar's
  Queries section, the five dialogs), `src/ui/access_review.rs`, a button
  in Settings › Agents, the Agents tab's publications.
- Keys: `SaveQuery` ⌘⇧S / Ctrl+Shift+S (Omarchy Ctrl+Alt+S),
  `RunQueryForm` ⌘⌥↩ (Ctrl+Alt+Enter), `PublishQuery` ⌘⌥P (Ctrl+Alt+P),
  `ReviewAccess` ⌘⌥⇧A (Omarchy `:review`).
- Tests: `src/ui/queries_tests.rs` (16), `src/ui/access_review_tests.rs`
  (5), `src/app/approvals/tests.rs` (9), `approvals/standing/tests.rs`
  (6), `backend/library.rs` (4, on a real SQLite Bookshop), `queries/desk.rs`
  (4), the stored and placeholder tests; the attached-files fixture now
  approves what it grants, as a person would in the review.
- Review 05 corrections: a run, a preview and a publish are bound to the
  tab's connection and the database the query was saved for
  (`place_of`); the publish review pins what it shows (`PublishReview.shown`)
  and a preview or publish refuses where the draft, the connection, the
  guards, the limits (within the administrator's ceilings) or the level
  moved; the preview's session is built as programs' are
  (`program_agentable`: the served list, its attachments); the run form
  refuses a draft edited since it opened and says which draft or
  revision it runs; a save whose placeholders changed opens Details on
  matching parameters; each held connection is pinned when first held and
  Keep approves only the pin while the files still ask it, else pins
  again and reopens the review, which shows the approved target beside
  the new one; a write another Tabletist got to first, or a read that
  finds no keyring, gives up every waiting grant and publication (no
  replay, no read loop); publications are written one at a time, each
  with its own draft; a published query is deleted only once its
  withdrawal lasted.

## Batch 3. Restricted execution and permissions

Files:

- `crates/tabletist-core/src/connections.rs`: `AgentAccess::Published`,
  version 13 in `connections/file.rs`; `managed.rs` reads
  `access_max = "published"`; every `match` on `AgentAccess`;
  `backend::agentable` Read only; `backend::offering` (new); `reaching`
  treats Published as Off; `ui/agent_access.rs` and the Agents tab's
  control with three levels.
- `crates/tabletist-core/tests/agent_access.rs` (new): no comparison of
  `AgentAccess` outside `connections.rs`, `approvals.rs`, `managed.rs`.
- `crates/tabletist-db`: `Param::{Decimal, Date, Timestamp}` in every
  driver (§5); `params_match` checks canonical text.
- `crates/tabletist-access/src/published.rs` (new): `Approved`, `Offered`,
  `Level`, `Values`, `QueryInfo`, `Ran`; `queries`, `inspect`, `run`
  (§6); the value reader moved from core; the columns check; the fixed
  error sentence.
- `crates/tabletist-access/src/gateway.rs`: `offered`, `open_operation`;
  `tests/support/shop.rs` implements both.
- `crates/tabletist-access/src/service.rs`: the session's client revision;
  Read-only sessions' answers for Published names (`unknown_connection`);
  revision 3 sessions' (`operations_only`, minimal capabilities); the log
  entries of §13.
- `crates/tabletist-access/src/wire.rs`: `REVISION = 3`; the requests and
  answers of §10; the strict line reader; `deny_unknown_fields` on the new
  ones; `crates/tabletist-core/src/endpoint.rs`: `Reply.revision`.
- `crates/tabletist-access/src/refusal.rs`: `unknown_query`,
  `query_changed`, `operations_only`, `operations_paused`.
- `crates/tabletist-core/src/backend/agents.rs`: `AgentsCommand::Policy {
  offered }`; `AppGateway::offered`, `open_operation` (under the policy
  lock, holding the publication), `set_policy` cancelling operation calls
  no longer offered.

Tests:

- `crates/tabletist-access/tests/published.rs` over the Bookshop gateway:
  the matrix {Off, Published, Read} × every request × {Read-only session,
  revision 3 session}; crafted lines (an `sql` in `run`, a duplicate key at
  each depth, an unknown field, a `Values` entry of another shape); the
  same query name on two connections; a token from one connection sent
  for another; `query_changed` and `unknown_query` for each way a name can
  move; every value problem; the Bookshop example and the other test
  queries (spec, "The Bookshop example"); columns changed; a database
  error's words absent from the refusal; truncation by rows and size;
  cancel; timeout lowered only. No answer contains the SQL or a hash of it
  (a test searches each answer's bytes for the SQL's text).
- Revocation in `AppGateway` (core's `backend::agents` tests): unpublish,
  republish, delete and remake, rename, a name moved, retarget, guards
  loosened, level lowered, server off, each with a call waiting for its
  turn and one running against a slow SQLite read.
- Policy (`src/app.rs` tests): the administrator's `access_max` at each
  level; a Published attachment left out; raises of every kind held;
  operations offered only from a verified record.
- MCP: `tabletist-mcp`'s tests unchanged and passing; a new one lists no
  Published connection and refuses it as unknown.
- `Published` never treated as Read: `agentable` over every level; the
  source scan.
- Database suites (PostgreSQL, MySQL and MariaDB where up; SQLite always):
  the Bookshop example per engine with exact decimals; the new `Param`
  variants on a date, a timestamp and a `NUMERIC(10,2)` column; `$1` twice
  on PostgreSQL; `?` twice on MySQL.

As built (departures 24 to 31 in the spec):

- `connections.rs`: `AgentAccess::Published` with `above`, `reads` and
  `offers`, the only comparisons outside the approvals and `managed.rs`
  (`tests/agent_access.rs` scans core's and the app's sources);
  `connections.toml` version 13 is written only where a connection is
  Published. `standing::{level_of, access_of}` convert to the record.
- `backend/agents.rs`: `Offering`, `Operation`, `offering`,
  `reach_attachments_within`; `AgentsCommand::Policy { connections,
  offered, host_keys }`; `AppGateway::set_policies` ends each holding
  whose `Policy::opens` changed; `open_as` serves `open` and
  `open_operation`.
- `tabletist-access`: `gateway.rs` (`Level`, `Approved`, `ApprovedColumn`,
  `Offered`, the default methods), `published.rs` (`queries`, `inspect`,
  `run`, `columns_match`), `wire.rs` (`REVISION = 3`, the strict reader
  refusing a duplicate key at any depth), `requests.rs`, `service.rs`
  (`serve_cli_at`), `refusal.rs`, `operations.rs`
  (`Capabilities.queries`).
- App: `src/app/programs.rs` (new); `receipt_now` and the preview's
  session from it; `KeepAgentChangesFromBar`; `UnpublishPublication` and
  the Agents tab's Unpublish buttons; `Approve` compares the draft under
  `queries.json.lock`. The three levels in the connection editor, the
  Agents tab and the picker.
- Tests: `tabletist-access/tests/published.rs` (13: the matrix, the
  Bookshop example, pinning, a token across connections, values,
  disclosure and the log, a database error, columns changed, hidden and
  masked, withdrawn while running, cancel, timeout lowered only, crafted
  lines); `tabletist-mcp/tests/published.rs`; core's
  `backend::agents::operation_tests` (4: ten changes each against a call
  waiting for its turn and one reading slowly); `backend/stored/tests.rs`
  (the library's lock); `connections/file.rs` (version 13); `src/app.rs`
  (the ceiling at each level; the receipt held, capped and retargeted;
  operations from a verified record only); `src/app/programs.rs` (5);
  `src/ui/queries_tests.rs` (Unpublish with the library broken);
  `src/ui/agents_tests.rs` (three levels; the bar's Keep opens the
  review).
- The database suites' Bookshop example on PostgreSQL and MySQL: written
  in batch 7 (`tabletist-db/tests/agent.rs`,
  `a_published_query_binds_its_typed_values`); run here on SQLite and
  MariaDB, and on PostgreSQL and MySQL by CI's jobs.
- Review 06 (departure 32): `AppGateway::checked` (the statement checks,
  cached by token, on the backend's worker); `requests::within_a_message`
  (revision 3 discovery answers within `MAX_MESSAGE_BYTES`); Status counts
  Published from revision 3. Tests: the gateway's statement checks, a
  discovery answer over a message (escapes counted), Status at
  revisions 1, 2 and 3, a Files connection through the service and the
  app's gateway that never attaches a Published SQLite connection, and the
  reaching rule over Published PostgreSQL, MySQL and SQLite.

## Batch 4. Command line

Files:

- `src/entrypoint.rs`: `Sub::Queries { connection, query: Option<String>,
  common }`, `Sub::Run { connection, query, param: Vec<String>,
  params_json, params_stdin, revision, publication, limit, timeout, common
  }` (an `ArgGroup` makes the inputs exclusive), with examples.
- `crates/tabletist-core/src/cli.rs`: the greeting says revision 3;
  `app_too_old` before sending to a revision 2 app; `run` sends `inspect`,
  checks the pins, then `run` with the token; `--param NAME=VALUE` split
  at the first `=`; stdin bounded (100 kB) and read with the strict
  reader; the new codes in `exit_code`.
- `crates/tabletist-core/src/cli/output.rs`: `queries` and an entry in
  table, json, jsonl and csv; `run` as `query` writes rows, with the
  query's name, revision and publication (json: a `query` key; table: a
  line after the rows; jsonl: in the last line; csv: on stderr).
- `src/entrypoint/help.rs`: both commands in `help` and `help --json`.
- `crates/tabletist-core/src/cli/doctor.rs`: Published connections counted
  as open to programs.

Tests:

- `tests/cli.rs` (the real binary against the app's service in the test
  process, the Bookshop in SQLite): the three example commands and their
  outputs; each format; each new exit code; `--params-stdin`; duplicate
  and unknown `--param`; null through JSON; `--revision` and
  `--publication` stale; a query republished between the command's
  `inspect` and `run` (a test hook in the service) refused; the process
  killed mid-run (the call stops, `cancelled` in the log); an app of
  revision 2 (`app_too_old`); `connections` from a revision 2 greeting
  lists no Published connection.
- `help --json` lists both; completions for the four shells include them.
- Output goldens for each format (`eol=lf`).

As built (departure 33 in the spec):

- `src/entrypoint.rs`: `Sub::Queries`, `Sub::Run` (group `values`,
  exclusive), `parse` (clap's words for `run` redacted), examples in
  `help.rs`. `crates/tabletist-core/src/cli.rs`: `Pins`, `ValuesFrom`,
  `values`, `unpinned`, `asked` (inspect, check the pins, run the token),
  exit codes `unknown_query` 4, `query_changed` and `operations_only` 5,
  `operations_paused` 9. `cli/output.rs`: `published_json`,
  `offered_out`, `queries_out`, `inspected_out`, `rows_out` with the
  publication's identity. `endpoint/reach.rs`: `greet_telling(.., revision,
  ..)`, `testing::app_of_revision`. `wire::read_values`. The skill's
  workflow step 5 and exit codes.
- Tests: `tests/cli.rs` `command_line::published` (8, the built binary
  against the app's backend and gateway over SQLite Bookshops: every
  format, the Bookshop example, each value type, refusals by name without
  values, wrong arguments, the level matrix and doctor, pins and paused,
  an older client over the endpoint, Ctrl+C mid-run); help and
  completions; core `cli::tests` (values, pins, exit codes, an app of
  revision 2 asked nothing).
- Not built: a test hook in the service to republish between the
  command's two requests (the service's pinning is tested in
  `tabletist-access/tests/published.rs`).

Acceptance commands (from the worktree, with the app's Agents on):

```sh
CARGO_INCREMENTAL=0 cargo test --locked -p tabletist --test cli -- published
CARGO_INCREMENTAL=0 cargo test --locked -p tabletist --test cli --test skill
CARGO_INCREMENTAL=0 cargo test --locked -p tabletist-core --lib -- cli:: endpoint::
tabletist queries "Bookshop · dev" --format json
tabletist queries "Bookshop · dev" monthly_revenue --format json
tabletist run "Bookshop · dev" monthly_revenue --param month=2026-12-01 --format json
echo '{"month": "2026-12-01"}' | tabletist run "Bookshop · dev" monthly_revenue --params-stdin --revision 3
```

## Batch 5. Descriptions

Files:

- `crates/tabletist-core/src/descriptions.rs` (new): the file (§11),
  bounded on read and write, compare-and-swap saves; `stale(catalog)`;
  shapes; `sendable(record, connection, hidden, catalog, audience) ->
  Vec<Sendable>` applying every rule of §11 at the time of sending.
- `src/ui/structure.rs`: a Description field for the table and each
  column; Share… (shows the text and the audiences, writes an approval
  edit); "Changed since you shared it"; guidance with its `about` list;
  the stale list.
- `crates/tabletist-access`: `TableDescription.description`,
  `ColumnDescription.description` (absent unless approved for programs:
  MCP's JSON unchanged byte for byte, since MCP writes none);
  `Gateway::descriptions(id)`; `describe --guidance`.

Tests: private by default; text edited in the app or outside not shared;
the file's own sharing fields ignored; the same table in two schemas;
shape changed and renamed or dropped objects stale; hidden, masked and
masking tables never sent; guidance about a hidden or masked object not
sent; Published-only callers get none; MCP answers unchanged; the UI's
edit, share, re-share and stale actions headless.

As built (departure 34 in the spec):

- `crates/tabletist-core/src/descriptions.rs` (new): the file, `Change`
  with compare and swap, `Words` and their digest, `standing`,
  `notes_for(record, file, connection, target)`; `descriptions/desk.rs`
  the forms and the view's lines. `approvals.rs`: `Audience`, `Subject`,
  `Shaped`, `Shared`, `Record.descriptions`, `Edit::Share` and
  `Edit::Unshare`. `backend/stored.rs`: `ReadDescriptions`,
  `ChangeDescriptions`. `backend/agents.rs`: `NotesById` in the policy,
  `Gateway::notes` for Read connections only.
- `crates/tabletist-access/src/notes.rs` (new): what the gateway is given.
  `operations.rs`: `describe_noted`, `notes_may_be_told`, `guidance`;
  `wire.rs`: `list_guidance` at revision 3; `requests.rs` tells only
  revision 3 sessions. `cli/output.rs` and `src/entrypoint.rs`:
  `description` in every format, `describe <connection> --guidance`.
- `src/app/notes.rs` (new) and `src/ui/notes.rs` (new): the Describe and
  Share forms; `src/ui/structure.rs` the Descriptions part and the
  column menu's Describe column…; `src/app/programs.rs` the notes of each
  Read connection. Skill step 3 and `command-line.md`.
- Tests: `tabletist-access/tests/notes.rs` (6: revision 3 only, MCP and
  revision 2 unchanged, another schema's table, shape drift, rename and
  drop, masks, an administrator's rule, a masking view, hidden tables,
  Published and Off refused, bounds); core `descriptions::tests` (8: file
  bounds, a hand's `shared` ignored, two schemas and databases, compare
  and swap, each audience on its own, edited words, another target or
  database, the record's own checks, the lock) and
  `backend::agents::tests::notes_are_given_only_for_a_connection_served_for_reading`;
  `tests/cli.rs` `command_line::described` (3, the built binary: every
  format, words changed by a hand after a restart, a file that does not
  read, a mask, a table renamed and made again, another file);
  `src/ui/notes_tests.rs` (3, both looks: write, share, change, unshare,
  remove; a column and a guidance; a guidance that cannot be shared
  stays open; a guidance without objects is not saved).
- Not built: boards on the design canvas (external); terminal-look keys
  for describing (buttons and the column menu only); Ask's use (batch 6).
- Review 09 (departure 35):
  - `requests.rs` `noted_read!` and `still_noted`, with
    `Gateway::notes(listed)` under one lock and fresh values a policy;
  - `MAX_NOTES_BYTES` and `described_within_a_message`;
  - `search::search_described` and `search --descriptions`;
  - `ShareForm::shows_as` / `take` / `changed`, with `App::share_form`
    rebuilt on Save and on a table read again.
  - Tests: `tabletist-access/tests/notes.rs` (+7: unshared, masked or
    made Published while held at the database, changed on each try,
    search finds what describe tells, says nothing of the withheld, cut
    by count not words, byte bound); `backend::agents::tests::notes_are_
    given_only_for_a_connection_served_for_reading` (fresh values, a
    mask); `tests/cli.rs` `described` (+1, the built binary's search);
    `src/ui/notes_tests.rs` (+4: shape, words, target changed while
    the form is open, a table read again).

Acceptance commands (from the worktree):

```sh
CARGO_INCREMENTAL=0 cargo test --locked -p tabletist-access --test notes
CARGO_INCREMENTAL=0 cargo test --locked -p tabletist-core --lib -- descriptions:: approvals:: backend::agents::tests::notes
CARGO_INCREMENTAL=0 cargo test --locked -p tabletist --test cli -- described
CARGO_INCREMENTAL=0 cargo test --locked -p tabletist --lib -- ui::notes_tests
tabletist describe "Bookshop · dev" orders --format json
tabletist search "Bookshop · dev" vat --descriptions --format json
tabletist describe "Bookshop · dev" --guidance --format table
```

## Batch 6. Ask and the skill

Files:

- `crates/tabletist-core/src/assistant/payload.rs`, `context.rs`: with the
  connection's opt-in only, approved-for-Ask descriptions of chosen
  tables, guidance all of whose `about` objects are chosen, matching
  publications (no SQL); the budgets; `Sent` counts them.
- `src/ui/ask.rs`: the opt-in switch in Ask's settings for the connection
  (an approval edit); the preview's marks.
- The system prompt's sentence on notes being data.
- `skills/tabletist/SKILL.md`: §15's workflow and refusals;
  `tests/skill.rs`.
- Settings › Agents command examples.

Tests: nothing new sent without the opt-in; with it, approved items only;
private, edited, hidden, masked and stale never; budgets cut with "…";
the preview lists each; no request with AI off; skill lines parse.

As built (departure 36):

- `assistant/knowledge.rs`: `Knowledge`, `Published`, `Allowed`, `said`
  (the catalog checks, the budgets, the JSON block), `matching`.
- `descriptions::notes_shared(…, audience)`, with `notes_for` the
  programs' case. `tabletist_access::operations::notes_may_be_told` is
  public.
- `payload::Sent.knowledge` / `knowledge_left`, `ask::Asked.knowledge`,
  the third system block. `AskJob.knowledge` / `confirm`;
  `AskFailure::Changed`; `AssistantEvent::Sending` and
  `AssistantCommand::Send`; `Asks::confirming`.
- App: `ask_switch`, `set_ask_notes`, `ask_knowledge`, `ask_allowed`,
  `confirm_ask`, `refresh_what_is_sent` (each frame), and `script_of` for
  a saved query's editor. `Ask.allowed`, `SentTo.allowed` and
  `saved_query`. `Action::SetAskNotes`, and `n` on Omarchy's card.
- Views: the switch's checkbox and the rows of "What is sent?" in both
  looks; Settings › Agents' examples (`cli_test::commands(…, published)`).
- Skill: §15's steps and refusals, with eight commands in the agent
  instructions; the website quote follows.
- Tests:
  - `assistant::knowledge` (9);
  - `assistant::ask` (+1, the block);
  - `backend::ask` (+5: preview and request bodies equal with the
    words, the log counts them, nothing without the switch, shape and
    mask keep them back, the window's no and yes, a Cancel while it
    waits);
  - `descriptions::tests` (each audience its own);
  - `src/ui/ask_notes_tests.rs` (7: the switch, the window's word
    after the switch, the assistant, a share and a mask changed, a saved
    query's editor and its publication, "What is sent?" in both looks,
    closed once the assistant is off, the Changed sentence);
  - `ui::settings::cli_test` (+1);
  - `tests/skill.rs` (+1, eight instructions).
- Not built: a classic key for the switch (the popover's checkbox only);
  boards on the design canvas (external).
- Review of batch 6 (departure 37):
  - `knowledge::INSTRUCTIONS`, the `<notes>` block in the message,
    `MAX_ITEM_JSON`, counting as it goes, and `Said::left_out` naming;
  - `Record::ask` holding a `Target`;
  - `App::workspace_target` / `ask_target`;
  - `Allowed.provider` / `session` / `target` / `linked`;
  - `ask_job` made of the `Allowed`.
  - Tests:
    - `assistant::knowledge` (+4: large choices, quotes and `<`, wide
      characters, many tiny items; every answer checked against the
      block as it goes);
    - `assistant::ask` (the notes in the message, the system as before);
    - `backend::ask` (the guidance, the query's name and contract in
      the body that went);
    - `approvals::tests` (+1, the target);
    - `src/ui/ask_notes_tests.rs` (+5: another database, a retargeted
      connection, a publication with programs Off then withdrawn or
      unverified, another provider, model, key or session, an editor
      saved as a query while its request waits);
    - `ui::ask_tests` (the model test now asks again).

Acceptance commands (from the worktree):

```sh
CARGO_INCREMENTAL=0 cargo test --locked -p tabletist-core --lib -- assistant:: backend::ask backend::assistant descriptions::
CARGO_INCREMENTAL=0 cargo test --locked -p tabletist --lib -- ui::ask_notes_tests ui::ask_tests app::ask ui::settings::cli_test
CARGO_INCREMENTAL=0 cargo test --locked -p tabletist --test skill
```

## Batch 7. End to end, docs, translations, review

- Pages: `agents.md` (levels, the approval record, the upgrade review,
  the threat model), `command-line.md` (`queries`, `run`, exit codes),
  `connections-file.md` (`access = "published"`, version 13),
  `files-and-command-line.md` (`queries.json`, `descriptions.json`,
  `approvals.json`), `administrator-policy.md` (`access_max =
  "published"`), `sql-editor.md` § Ask (what is sent, the opt-in),
  `keyboard-shortcuts.md` (the new keys, every look), and a new page
  `saved-queries.md` in the sidebar; README. `npm run check`.
- `assets/i18n/update.sh` and `--check`; Russian and pt-BR entries.
- Screenshots: throwaway scenes looked at by eye; website pictures only if
  a page shows the library (`docs/scripts/pictures.sh`), shown to the
  person before any push.
- The repository's checks, the database suites where the servers are up
  (said which ran and which skipped), the Phase 1 measurement again with
  `run` added.
- The outcome section below, and the spec's "As built".

## Outcome

Batches 1 to 7 are built in one worktree, reviewed batch by batch, and
staged; nothing is committed or pushed. What each batch built, and where
it departed from the spec, is in the batches above and in the spec's
departures 1 to 38.

### What a person gets

- **The query library.** A connection's saved queries in the sidebar's
  Queries section, each in a SQL editor with a bar (Draft, Published ·
  revision n, Changed since publishing): Save, Validate, Details…, Run…,
  Publish… or Review changes…, Duplicate…, Delete…, Unpublish. Typed
  parameters (text, integer, decimal, boolean, date, timestamp) from the
  engine's own placeholders; a run form on a session of its own; history
  lines that name the query and never hold its SQL or values.
- **Publishing.** A review with a preview as programs, which publishes
  exactly what was previewed as a new revision and token; Unpublish, and
  the Agents tab's list of publications.
- **A third level.** Off, Published queries, Read, in the connection
  editor, the Agents tab, `connections.toml` (`access = "published"`,
  version 13) and the administrator's policy (`access_max =
  "published"`).
- **The approval record.** `approvals.json`, anchored in the system
  keyring; Review programmatic access at the upgrade and wherever the
  files give more than was approved; withdrawals in force at once.
- **The command line.** `tabletist queries` and `tabletist run`, with
  values by `--param`, `--params-json` or `--params-stdin`, pins by
  `--revision` or `--publication`, and the codes `unknown_query`,
  `query_changed`, `operations_only`, `operations_paused`,
  `invalid_params`, `app_too_old`. No SQL to any caller; the log keeps no
  SQL or value of a published query's calls.
- **Descriptions and guidance**, private until shared, with programs
  (`describe`, `describe --guidance`, `search --descriptions`) or Ask,
  and not shared again once edited or drifted.
- **Ask** sends the descriptions and published queries that bear on a
  request where the connection's switch is on, as data, within budgets,
  listed in What is sent before they go and checked again just before.
- **The skill and the agent instructions** use `queries` and `run` first.
- **Docs**: Saved queries (new), Agents, Command line, the connections
  file, Files and command line, the administrator's policy, the SQL
  editor's Ask, Keyboard shortcuts, and the README.

### Checks (batch 7)

Run in the worktree with `CARGO_INCREMENTAL=0`:

- `cargo fmt --all --check`, `cargo clippy --locked --workspace
  --all-targets -- -D warnings`, `RUSTDOCFLAGS='-D warnings' cargo doc
  --locked --workspace --no-deps`: pass.
- `assets/i18n/update.sh` and `--check`: 3201 messages translated in each
  catalog.
- `cd docs && npm ci && npm run check`: the Markdown tests pass, 36 pages
  build, every internal link and anchor is valid.
- Tests: the user's quota on `/tmp` does not hold every test program of
  the workspace at once, so `cargo test --locked --all-targets
  --no-fail-fast` ran one package at a time, with
  `TABLETIST_TEST_MYSQL_URL` at MariaDB (53307) and
  `TABLETIST_TEST_SSH_URL` (52222). PostgreSQL (55432) and MySQL (53306)
  were not listening: their suites skipped. Passed: access 121, mcp 68,
  db 1563, core 1596, the app 3938, sqlite-ffi 14, menubar 7. Failed,
  each of this machine and not of the change: eight SSH tunnel tests (the
  SSH server forwards to `postgres` and `mysql`, which were not up), the
  ProxyCommand test (no `nc` here), the Redis probe (the local server is
  Valkey); two font tests of core that read egui's bundled Hack, which
  only the workspace's feature set builds (they pass with
  `-p tabletist-core -p tabletist`). `tests/engines.rs` failed on seven
  test lines and was fixed (spec, departure 38).
- The new Bookshop example ran on SQLite and MariaDB; PostgreSQL and
  MySQL run it in CI.
- The interrupt test passed 16 runs in a row with its readiness wait.

### Checks (batch 7's review)

After the review's fixes (spec, departure 39), with
`CARGO_INCREMENTAL=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_PROFILE_DEV_DEBUG=0`,
the whole workspace in one run:

- `cargo fmt --all --check`, `cargo clippy --locked --workspace
  --all-targets -- -D warnings`, `RUSTDOCFLAGS='-D warnings' cargo doc
  --locked --workspace --no-deps`: pass.
- `cargo test --locked --workspace --all-targets --no-fail-fast`, with
  MariaDB (53307), the SSH server (52222) and
  `TABLETIST_TEST_REDIS_SERVER` set to a Redis 7.2.7 build: 7317 passed,
  22 ignored, 9 failed, all of this machine: eight SSH tunnel tests
  (the SSH server forwards to `postgres` and `mysql`, not up) and the
  ProxyCommand test (no `nc`). PostgreSQL (55432) and MySQL (53306) were
  not listening; their suites skipped. A PostgreSQL on 5432 belongs to
  another project and was not used.
- What ran against servers is the drivers' binding (the database
  suites' Bookshop round trips, on SQLite and MariaDB here). A
  publication run end to end, through the service and the command line,
  runs over SQLite only.
- `assets/i18n/update.sh --check`: 3215 messages translated in each
  catalog. `cd docs && npm ci && npm run check`: 36 pages, links valid.

After the second review (spec, departure 40): the library's and the
access review's tests, the translations (3217 each) and the pages again;
the workspace suite is left to Codex's independent run.

Codex's independent verification of the final tree (batch 7's second
review), with the compact debug profiles as before, `RUST_TEST_THREADS=6`,
a Redis 7.2.7 test binary, MariaDB on 53307, no SSH server set for this
run, and no PostgreSQL or MySQL server: `cargo test --locked --workspace
--all-targets --no-fail-fast` 7329 passed, 22 ignored, 0 failed (the
suites whose server is not set return early and count as passed). The
nine SSH failures of a run with the SSH server set stay as recorded
above. `cargo fmt --all --check`, `assets/i18n/update.sh --check` (3217
messages per catalog) and the pages' check (36 pages) passed.

Codex's own run, separately, before this batch: 7319 passed over the
whole workspace with the Redis fixture and compact debug profiles.

### Performance

`measure_the_command_line`, release build, 30 runs after a warm-up,
medians (p90), on this machine in this run:

| Command | Phase 1.5 | Now |
| --- | --- | --- |
| `tabletist --version` | 1.5 ms (1.9) | 1.8 ms (2.0) |
| `connections --format json` | 2.2 ms (2.6) | 2.3 ms (2.7) |
| `describe books --format json` | 2.4 ms (2.6) | 2.6 ms (2.9) |
| `query count(*) --format json` | 2.2 ms (2.7) | 2.5 ms (2.8) |
| `query` 500 rows `--format csv` | 3.1 ms (3.5) | 3.1 ms (3.5) |
| `queries --format json` | | 2.4 ms (2.7) |
| `run monthly_revenue --format json` | | 2.9 ms (3.4) |
| `run --params-stdin --revision 3` | | 2.8 ms (3.1) |
| `mcp`: initialize + `run_query` | 2.3 ms (2.5) | 3.3 ms (4.9) |

The Phase 1.5 column was measured in another session; the differences
are within what two sessions of this machine differ by, and were not
measured side by side. A `run` costs its inspect and its run: two calls.

### Limitations

- `decimal` parameters cannot be published on Files (DuckDB)
  connections.
- BigQuery binds typed values (`BIGNUMERIC`, `DATE`, `DATETIME`) but no
  test runs them against BigQuery.
- Query names are not shell-completed, and Quick open does not list
  saved queries (the sidebar does).
- No watcher of `queries.json`: a change made outside Tabletist is met as
  a conflict at the next save.
- A connection whose password is asked each time cannot run saved
  queries (the library's session needs a saved password or a password
  command).
- Without a system keyring the review shows at every start, what is kept
  lasts the session, and nothing can be published.
- The approval record protects against programs that can write
  Tabletist's files but cannot reach the keyring; not against a program
  running with the person's full rights (agents.md says so).
- MCP and command lines before revision 3 see Read connections only; a
  Published connection is unknown to them.
- `connections --format json`: a Published entry has `timeout_ms` where a
  Read entry has `timeout_s`; both have `limits.timeout_seconds`.

### Gaps

- Hand tests in a real window: none (no display here). The library,
  the run form, the publish review, a published and a changed query, and
  Review programmatic access were rendered headless in the macOS light
  and Omarchy dark looks and looked at by eye; the renders were not kept.
  The look found the Queries section across the window's bottom, fixed.
- No design boards for these screens (no external design work in this
  run), and no website picture.
- PostgreSQL and MySQL suites not run here; CI runs them. No publication
  is run end to end against a server but SQLite.
- Windows and macOS not built here.
- Russian and Brazilian Portuguese strings are machine-filled and need a
  native reader.
