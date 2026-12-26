# Phase 4.5: agent investigations and desktop replay

A command-line agent can mark its calls as one investigation and ask for a
reference to each call. The person finds the call in Tabletist by that
reference, sees what was asked, and may deliberately run it again under
what programs may read now. Answers can be asked for in a smaller form.

```sh
tabletist query "Bookshop · dev" --investigation renewal-check --reference --format json --stdin
tabletist run "Bookshop · dev" monthly_revenue --param month=2026-11-01 --investigation renewal-check --reference --format json
tabletist describe "Bookshop · dev" orders --format json --compact
```

The plan is `docs/superpowers/plans/2026-12-25-agent-investigations.md`.
Out of scope: schema caching, a daemon, platform trust, packaging, Redis,
and any wire revision. Nothing here stores a result.

## 1. What exists (read at 635505df)

- Each command is its own process and its own session: a fresh session id.
  A `run` makes two calls, `inspect_query` and `run_query_operation`.
- `Service::record` writes the call after its work and before the answer is
  sent. A log that cannot be written is an error in the app's log only; the
  answer goes out all the same.
- The log is one SQLite table, `calls`, at `user_version` 1. `Log::open`
  moves a file of any other version aside as `.bad`. A row's id can come
  back after retention, so `holds` matches the id and the time.
- A statement and its values are kept for `query`. For a published run the
  log keeps name, publication and revision, never SQL and never values.
  Values over 100 kB are kept as `{"cut", "bytes"}`.
- **Open in SQL editor** puts the statement in an ordinary editor on the
  person's own session, values as comments. That session is not held to
  what programs may read.
- `Request` ignores unknown fields on `query` and `describe`. An older app
  would drop a new field there without a word.
- `Answer::Cli { protocol, revision }` has no `deny_unknown_fields`: an
  older command line ignores a field it does not know.

## 2. Decisions

| # | Decision | Why |
|---|---|---|
| D1 | `wire::REVISION` stays 4. The app says `features` in `Answer::Cli` | 5.1 may need the next revision |
| D2 | Tracked calls travel in a new request, `tracked`, around the old one | An app that does not know it refuses it; a new field would be dropped in silence |
| D3 | New columns in `calls`, still version 1 | An older app keeps reading and pruning the log |
| D4 | A reference is told only after the row is committed | No reference to a call that is not there |
| D5 | A keyed seal decides what may be replayed | The log is a file other programs can write |
| D6 | Replay has its own tab, not an SQL editor | The ordinary Run, the kept scripts and Ask never see it |
| D7 | Replay runs the very code a program's call runs, in the app's gateway | Current grants, masks and limits by construction |
| D8 | A published run's values are kept only where the owner allowed it, and then encrypted (§7) | Keeps the Phase 3 promise by default: a program alone cannot make Tabletist keep them |

## 3. References

`call_` and 32 lowercase hex digits of a random v4 uuid, as `prop_` ids are
made and parsed. It says nothing of the call, is no credential and opens
nothing: no command takes one, and no request looks one up. Its `Debug`
shows the first eight digits.

**Issued** for every tracked call that names a connection the caller may
use, whatever the outcome. `--reference` tells it to the caller;
`--investigation` alone stores it, for the person to copy.

**Order**: the work ends, the row (reference, label, pins, seal) is
committed in one statement, then the answer is written with the reference.
Where the commit fails the answer still goes out, with
`"call": {"reference": null, "recorded": false}` and a line on stderr. The
exit code stays the read's own. A call stopped while it was being logged is
answered `stopped` with no reference, as today.

**Lifetime** is the row's: **Keep the activity log** (1 to 3650 days, 30 by
default). Retention deletes the row and the reference with it. The desktop
also treats a row older than the setting as expired, whether or not
retention has run. Missing and expired references are told alike: "No call
with this reference is in the log. It may be older than the log keeps."

## 4. Investigations

A label the caller gives: 1 to 64 characters, ASCII letters, digits, `.`,
`_` and `-`, starting with a letter or digit. Anything else is
`invalid_arguments` (exit 2), checked by the command line and again by the
app. No spaces, controls or look-alike letters.

- It is kept apart from the session, the agent's name, the project and the
  reference. It grants nothing and is never an input to a check.
- A group is `(connection id, label)`. The same label on two connections is
  two groups, each named with its connection, also where their display
  names are the same or a connection was renamed.
- Two agents may use one label on one connection. The group then names both
  agents and projects. Nothing claims they are one piece of work.
- It is caller text, so it stays in the log of calls and its views: never in
  the app's log, the SQL history, notifications or Ask.
- The commands that name a connection and read take both flags: `query`,
  `run`, `describe`, `schemas`, `tables`, `search`, `queries`.
  `capabilities`, `propose`, `proposal`, `doctor` and `connections` do not.
- In a `run`, only the run itself is tracked, not the `inspect` before it.

## 5. Wire

```rust
// endpoint.rs
Cli { protocol: u32, #[serde(default)] revision: u32,
      #[serde(default, skip_serializing_if = "Vec::is_empty")] features: Vec<String> }

// wire.rs
pub const REVISION: u32 = 4;                 // unchanged
pub const TRACKED_CALLS: &str = "tracked_calls";

Request::Tracked(TrackedAsked)               // "op": "tracked"
#[serde(deny_unknown_fields)]
pub struct TrackedAsked {
    pub investigation: Option<Investigation>,
    pub reference: bool,
    pub request: Box<Request>,
}
Response::Tracked { call: CallTold, response: Box<Response> }
pub struct CallTold {
    pub reference: Option<Reference>,        // null unless asked and recorded
    pub investigation: Option<Investigation>,
    pub recorded: bool,
    pub replayable: bool,
}
```

- **No flags**: request and response are byte for byte what they are now.
- **New command, older app**: `features` is absent. The command refuses
  with `app_too_old` (exit 3) before the request is written, naming the
  flag. It never asks again without it. `--compact` needs nothing of the
  app and works with any.
- **Older command, new app**: ignores `features` and never sends `tracked`.
- **If the gate were ever missed**, an older app reads `tracked` as no
  request it knows and refuses it: nothing runs untracked.
- `Request::revision`, `operation` and `connection` answer for the request
  inside, so revision checks still hold for it. Tracked inside tracked, and
  a tracked request of a kind §4 does not list, are unreadable.
- MCP gets no tool and no field.

`replayable` is true only for a sealed call that ended `ok` with complete
bindings. It says the call can be offered for replay, not that a later
replay will be allowed.

## 6. The log

Four columns added to `calls`, each nullable:

| Column | Holds |
|---|---|
| `reference` | `call_…` |
| `investigation` | the label |
| `replay` | JSON. Sealed: `{"v":1, "target", "schema", "rows", "timeout_ms", "bindings"}`. Not replayable: `{"v":1, "withheld": code}` |
| `seal` | hex HMAC-SHA256; null where the call cannot be replayed |

with a unique partial index on `reference` and one on
`(connection_id, investigation, id)`, both only where not null.

- **Migration**: `open` and `open_to_write` add what is missing under
  `BEGIN IMMEDIATE`, after reading `pragma_table_info` again inside it, so
  that two Tabletists starting together do not both add them.
  `user_version` stays 1. A migration that fails leaves the old log in use:
  calls are recorded as before, a tracked one with `recorded: true` and no
  reference or label, since the row keeps neither, and the app's log says why. The file is never set aside for it.
- **Older app on a migrated file**: it names its columns when it inserts and
  selects, so it reads, writes and prunes as before. Deleting a row deletes
  its reference: there is no second table to leave orphans in.
- **`open_to_read`** changes nothing. Where the columns are missing it reads
  them as null.
- **The standalone audit** (`open_shared`) is not migrated. Nothing in the
  desktop opens it.
- Untracked calls leave all four null.

**Export** gains two columns at the end, `reference` and `investigation`.
`replay` and `seal` are never exported, and no view of a call shows them.
The row of a published run keeps `sql` and `params` null, as before.

## 7. Provenance

The log is an ordinary file of the person's. A program could add a row that
looks like an agent's call. Being in the log therefore proves nothing.

- **Key**: 64 hex digits from `endpoint::new_key`, in the OS keyring under
  `calls/<sha256 of the state directory>`, beside the approvals' anchor and
  apart from it. It is read quietly, and made when a tracked call first
  needs it, only where the keyring says plainly that there is none. It is
  never `mcp.key`, which command lines can read.
  A call waits a few seconds for it at most. That ends the wait and not the
  keyring's work, so a key may be written after its call went unsealed. The
  keyring does its jobs in order and writes only where it still holds
  nothing, so the next call finds that key and makes no other.
- **One key per use.** What the keyring holds signs nothing itself. Three
  keys are derived from it, by HMAC over a name each: the seal's, the
  target pin's and the bindings'.
- **Seal**: HMAC-SHA256 over a fixed domain string and each field with its
  length before it: reference, time, session, connection id, tool, SQL,
  values, request, result, investigation and `replay`. A null and an empty
  text differ.
- **Target pin**: `Target` (`connections/target.rs`) is what an approval is
  already bound to. Its digest is worked out with the policy the gateway
  serves and goes in `Listed`, so the check that the connection is unchanged
  after opening covers it. The log keeps an HMAC of the digest, not a plain
  hash: hosts and users are guessable.
- `tabletist-access` defines a `Sealer` trait and holds no key; core
  implements it. What it is given to seal can be made only by the service,
  from the call it has just answered. Nothing seals a row read back from the
  log, so the log cannot be used to have a forged row signed.
- **A query's text and values** are in the row already. The seal covers them
  there and copies neither.
- **No key, or a keyring that refuses**: the call is answered and recorded,
  with a reference and `replayable: false`. After a restart, a seal that
  cannot be checked blocks replay and nothing else: the row still shows,
  filters and opens by hand.

**A published run's values** (D8). By default they are kept nowhere, as
Phase 3 promises. They are kept only when all three hold:

1. the owner turned on `mcp.keep_published_values` in the desktop's settings
   (`false` by default; its control comes in batch 3);
2. the caller gave `--reference`;
3. the run was authorized and ended `ok`.

They are then encrypted with AES-256-GCM (`ring`, which TLS already brings)
under the bindings' key, with a fresh random nonce. The row's other sealed
fields are the additional data, so the text cannot be moved to another row.
They go in `replay` alone: never plaintext, never `params` or `request`,
and never in details, exports, history or Ask. Opening them asks the
setting again: turned off, it also closes what was kept before, which goes
with its row at the end of retention. A run whose values are not kept has a
reference, is found by it, and says why it cannot be replayed.

The setting counts its changes. A run takes a permit, the count as it is
before the keyring is asked, and the permit ends with the next change:
turned off and on again, it is not given back. The permit goes with the
entry into the log's queue, so it counts also where the command is gone and
only the writer goes on. Once the writer has the file locked against readers
too, it looks at the permit and holds the setting as it is until the row is
committed. Where the permit ended, or a change waits, it waits for nothing
and writes the row as `not_allowed`, with no seal: values that may not be
kept are never written, not for a moment. A change of the setting is made by
the backend, in the order of its commands. It waits for a commit under way,
and for neither the keyring nor another's lock on the file, and the window
never waits for it. What was committed before it was kept while that was
allowed.

This is no boundary against a program with the person's full rights, which
may be able to ask the keyring too. The approvals record says the same of
itself. What limits the harm is §9: a replay reads only what programs may
read now, and only when the person presses Run.

## 8. What can be replayed

| Call | Replay |
|---|---|
| `query`, tracked, ended `ok`, values whole | yes |
| `run --reference`, ended `ok`, the owner keeps values | yes, while that exact publication is in force and the setting is on |
| `run --reference`, the owner does not keep values (a run that takes none too) | no: `not_allowed` |
| `run --investigation` without `--reference` | no: `not_asked` |
| Any, without a key in the keyring | no: `no_key` |
| Refused, failed, timed out, cancelled, stopped | no |
| Untracked or older calls, other tools, MCP calls | no |
| Proposals, writes, Ask requests, replays | never |
| Values cut at 100 kB, or not readable | no |

**Values keep their type and every digit.** For `query` the log already has
the JSON array as it came. It is read back from its raw text: a whole number
as `i64`, any other as `f64` with Rust's correctly rounded parser, which
returns the number the shortest form was written from. `serde_json`'s
default float reading does not promise that, so it is not used here. A
decimal an agent sent as a string stays a string. For `run`, the decrypted
bindings are the given values by name as the wire had them, and
`contract::bind` binds them again to the same publication. Nothing is put into SQL text.

**Schema context.** `Target` pins host, user, database, file and
attachments, but on PostgreSQL a role's `search_path` can change on the
server. A tracked `query` or `run` therefore asks its own session what an
unqualified name means, just before the read:

| Dialect | Context |
|---|---|
| PostgreSQL | `current_schemas(false)`, as JSON |
| MySQL, MariaDB | `DATABASE()` |
| SQLite | `main` and attached names, in order |
| DuckDB (Files) | current schema and attached names, in order |
| BigQuery | the default dataset, or none |

Redis serves no programs and answers "none", which is never replayable. A
context that cannot be read makes the call not replayable; it does not fail
the call. A replay reads it again on the session it will use and stops if it
differs. Untracked calls make no extra round trip.

A table's own definition, or a SQLite file replaced under the same path, is
not pinned. The tab says that results can change.

## 9. Replay

`AgentsCommand::Replay { asked, reference }` carries the reference alone.
The backend trusts nothing the window holds. In order, it:

1. reads the row by its reference; none or expired: *not in the log*;
2. checks the kind, the outcome and the bindings (§8);
3. checks the seal: *cannot be verified*;
4. checks that access is on and the connection id is still offered: Read for
   a `query`; for a `run`, the same publication token in force;
5. compares the target with the one served now: *the connection changed*;
6. builds the `Request` again, by the connection's current name, a `run`
   pinned by its token;
7. calls the function a command line's request goes through, with the
   schema context it must find.

Step 7 is the whole restricted path: `check_read`, hidden tables, masks,
the administrator's ceilings, current limits, revocation, `still()` before
and after, bounded output. The limits asked in the original call are asked
again and only ever lower the current ones. There is no fallback to the
person's session. With programmatic access off, replay is unavailable.

Opening the tab does steps 1 to 5 only (`AgentsCommand::ReplayCheck`) and
opens no database. Run does all of them again.

**Cancel** goes through the call's `Stop`, as a client's does. Closing the
tab or window cancels. Withdrawing access ends the run as it ends a
program's.

**A replay is logged** as a call by `Tabletist` with the tool `replay`, its
request `{"reference": "call_…"}`, its outcome and counts. No SQL or values
are copied, and it gets no entry in the SQL history. A replay that cannot be
logged says so in the tab.

**Reasons** are a closed enum, each with its own sentence: not in the log,
not a replayable call, did not end with an answer, values not asked to be
kept, values not allowed to be kept, no key, values cut, cannot be verified, access off, connection gone, no longer allowed,
target changed, schema context changed, publication changed. A refusal from
step 7 uses the words programs get. None quotes a value or a database.

## 10. Desktop

**Finding a call.** The Log's search takes a whole reference and matches
that call alone. If it is on another connection than the one shown, the
empty list says so and offers **Show all connections**: the scope is never
changed silently. Pasting only fills the search.

**Grouping.** The Log gets a **Calls / Investigations** switch.
Investigations lists the groups of the scope: label, connection, agents,
calls, first and last time, newest first, 100 at most and saying when there
are more. Opening one shows its calls, with the label as a filter beside the
present ones. A call's details name its investigation and reference.

**Actions on a call**, each separate:

- **Copy reference**
- **Replay…**, opening the replay tab. Where unavailable it is disabled and
  the reason stands beside it.
- **Open in SQL editor**, unchanged: the person's own session.

**The replay tab** is `Tab::Replay`. It shows the connection and
environment, reference, investigation, agent, time and:

- for a `query`, the statement, read-only, and its values with their types;
- for a `run`, the query's name, revision, parameters and values, and
  "Tabletist does not show the statement here." Never SQL.

Above Run: "Runs with what programs may read now. Results can differ from
the agent's." Nothing runs on open, selection, focus or paste. The answer
sits below in the results grid, masked values as `•••`.

**Edit a copy** (`query` only) detaches: it puts the statement alone in an
ordinary read-only editor on the person's own session, under lines saying
it is no longer the agent's call, is not held to what programs may read, and
has the call's values left out. An editor's text is saved and sent to Ask,
so no value goes into it. Open in SQL editor, the manual way, is as it was.

Once keeping published values is no longer in force, an open replay of a
published run lets go of its values and of what they answered, a late
answer to a check or a run among them.

Another check, by Check again or by opening the call once more, lets go of
what the last run came to before it is answered.
The replay tab itself cannot be edited, so no edited text ever carries the
reference.

**Privacy by type.** What keeps or sends editor text (kept scripts,
relaunch, closed tabs, history, Ask, result export) takes it from
`Tab::Sql`, which a replay is not. Exhaustive matches on `Tab` get an arm
that keeps nothing. Others, in `src/app/ask.rs` for one, pick `Tab::Sql` out
and pass over the rest without the compiler asking, so a test looks for a
marker in each place too. The tab is not restored after a restart, and its
`Debug` leaves out SQL, values and rows.

**Keys**, in the Agents tab's scope, none taken there today: `Y` copy
reference, `r` replay, `i` Calls / Investigations in the Omarchy look. In
the replay tab the look's Run and Cancel keys apply, through commands of
their own (`RunReplay`, `CancelReplay`), so Run statement never reaches it.
On macOS, Windows and Linux the controls are reached by Tab and by the
menus' usual path. Focus lands on the tab's heading, not on Run.

**The owner's setting** stands with the log's other settings in Settings ›
Agents, off, and says that values are kept encrypted for as long as the log
keeps the call.

The controls follow the patterns the Agents tab and the grids already have,
in both looks, and are checked by headless tests in this worktree. No canvas
is needed for this phase.

## 11. Command line

**Flags.** `--investigation <LABEL>` and `--reference` on the commands of
§4. `--compact` on every reading command, `connections` and `capabilities`
included.

**Where the reference goes.** `json`: a `call` key.

```json
"call":{"reference":"call_5f0c…","investigation":"renewal-check","recorded":true,"replayable":true}
```

`jsonl`: in the last line of `query` and `run`, which already carries
metadata; for others a line on stderr. `csv` and `table`: a line on stderr.
A refusal keeps its `error` object and gains `call` beside it in JSON.
`--investigation` alone adds no output unless the call was not recorded.

**`--compact`** is JSON on one line and implies `--format json`; with
another format it is `invalid_arguments`. The default forms do not change.

| Answer | Compact form |
|---|---|
| Rows | `{"compact":1,"columns":[names],"types":[…],"kinds":[…],"masked":[indexes, where one is masked],"rows":[…],"truncated":bool,"truncated_by":…}` |
| Description | one line; each column `{"name","type"}` plus `nullable`, `masked`, `generated` only when true, and the texts it has |
| Tables, schemas, search, others | one line; the schema said once for a listing |

Columns keep their order. Names are an array, so duplicates survive, and
`masked` gives indexes for the same reason. Cells are exactly those of the
full form: null, `{"cut","characters"}`, `{"binary_bytes"}` and decimals as
text. `truncated` is always there. Left out are `row_count`, which is the
array's length, and `took_ms`. `compact` is the form's version.

**Standalone.** `--compact` works. `--investigation` and `--reference` are
refused with `not_in_standalone` before the profile is read: standalone has
its own audit, which the desktop does not read or import. Help, completions
and docs say so.

## 12. Settled in review

1. **D8**: the owner's opt-in, `--reference` and a successful authorized run
   together, encrypted, as §7 says. The Phase 3 promise holds by default.
2. **No design canvas gate**: existing patterns and headless checks (§10).
3. **Integration.** `Response`, `Request`, `Answer::Cli` and `Listed` gain
   members and `Session` gains `schema_context`. 5.1 will touch the same
   types; both changes are additive. 5.1 must answer "none" for Redis. No
   overlap with 4.3 is expected beyond `tabletist-cli/src/standalone.rs`.

## 13. Limits, stated

- The seal is no defence against a program that can read the keyring.
- The target pin covers how a server is reached, not that the same server
  answers there.
- Without a keyring there is no replay.
- Turning the setting off closes kept values; it does not rewrite the log.
  The ciphertext goes with its row.
- A label is what the caller typed. The docs ask agents to put no customer
  data in it; Tabletist cannot check that.
