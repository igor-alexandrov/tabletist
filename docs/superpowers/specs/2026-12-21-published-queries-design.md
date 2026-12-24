# Phase 2: saved queries, published operations and shared descriptions

A person writes a parameterized read in the SQL editor, checks it, saves
it in the connection's query library and runs it again with a typed form.
When they choose, they publish that exact query for programs. A program
whose access on the connection is **Published queries** can then list
what the connection offers, learn what each operation means and what it
takes, and run it with typed values, with no right to send SQL of its own.
Beside the library, the person can describe tables, columns and how the
data fits together, and approve some of those descriptions for Ask and
for programs.

The plan that carries it out is
`docs/superpowers/plans/2026-12-21-published-queries.md`. The phases before
it are `2026-12-19-universal-read-access-design.md` (Phase 1, PR #491) and
`2026-12-20-cli-first-access-design.md` (Phase 1.5, PR #495).

```
tabletist queries "Bookshop · dev" --format json
tabletist queries "Bookshop · dev" monthly_revenue --format json
tabletist run "Bookshop · dev" monthly_revenue --param month=2026-12-01 --format json
```

All of it works with AI turned off. Ask is one more reader, and only of
what the person approved for it (§12).

## What exists (read from the code at 8bbd5fe6, 2026-12-21)

- **Per-connection access** is `connections::AgentAccess { Off, Read }`,
  ordered (`PartialOrd`, `Ord`), stored as `access = "off" | "read"` under
  `[connections.agents]` in `connections.toml` (file version 12; a newer
  version is refused by an older app, `connections/file.rs`). The
  administrator lowers it with `access_max` (`managed.rs`, `Managed::floor`,
  `min` of the two). `backend::agentable` keeps the connections whose access
  is `Read` by an exhaustive `match`, and `AppGateway` serves only those.
- **Changes made outside the app** that let programs do more are held
  (`agents_shown.rs`, `Shown::compare`, `App::check_agents`): what the
  person last saw is `agents_shown.json` in the state directory, plain
  JSON written by `util::save_json`. A file that is missing or does not
  parse shows nothing, so everything that lets programs in is held, once.
  Anything that can write the state directory can write that file too:
  today a program that edits `settings.toml`, `connections.toml` and
  `agents_shown.json` together raises itself to Read with nothing held.
  `Shown` records the server switch, each connection's level, its hidden
  tables and its masked columns; not its target, its limits or the
  administrator's rules.
- **The access service** (`tabletist-access`): `Gateway::connections()`
  lists `Listed { id, name, environment, dialect, limits, sources }`;
  `Gateway::open(id, stop)` opens a read-only session; `operations::read`
  checks with `tabletist_db::agent::check_read` (on a deep stack, through
  `spawn_blocking`), opens, re-reads the policy (`open` compares the
  `Listed` before and after) and runs `Session::read` within
  `Asked::within(limits)`, bounded by `answer::bound` (256 kB). `AppGateway`
  ends a call whose connection the policy removed or changed (`holding`,
  `set_policy`).
- **Parameters** are `agent::Param { Null, Bool, Int, Float, Text }`, sent
  apart from the statement by every driver: PostgreSQL in text format, read
  as the placeholder's type (`pg/script.rs`, `impl ToSql for Param`),
  MySQL as bytes, SQLite as its own values, DuckDB as `duckdb::Value`,
  BigQuery as typed job parameters (`"STRING"`, …). `check_read` accepts
  the dialect's own positional placeholders (`$n` on PostgreSQL, which may
  repeat; `?` elsewhere, each one a new position), refuses named ones and
  checks the count (`params_match`).
- **The wire** is `PROTOCOL = 1`, `REVISION = 2`. The app says its
  revision in the greeting (`Answer::Cli { protocol, revision }`). The
  command line's `Reply` says which protocol follows (`client`) but not its
  revision; `Reply` reads unknown fields as nothing, so a field added there
  is ignored by an older app. A request whose `op` an app does not know
  fails to parse there.
- **The log of calls** (`log.rs`, schema version 1) has `tool`, `sql`,
  `params`, `request`, counts and `took_ms`. A call's values are kept
  there and nowhere else.
- **Ask** (`assistant/context.rs`, `assistant/payload.rs`) sends the
  catalog of the tables a request names (at most 20, names at most 200),
  with what agents may not see left out, and shows it first
  (`2026-12-13-ai-assistant-1c-what-is-sent.md`).
- **Comments**: the Structure view shows the database's own comments
  (`2026-10-20-structure-comments-design.md`); a masked column's comment,
  and a table's that masks or reads a masked column, are withheld from
  programs (`operations::table`).
- **Nothing saves a query.** `recents.rs` keeps an unknown kind
  `"saved query"` written by no one, and the start page's search says
  "the app no saved queries".
- **Two databases**: a connection may browse another database of its
  server (`2026-11-21-two-databases-design.md`); a program's session always
  opens the connection's saved database.
- **`ConnectSpec`** (`tabletist-db/src/spec.rs`) holds what a connection
  reaches and how (driver, host, port, user, database, SQLite path,
  BigQuery key file, TLS mode and CA file, SSH, Redis, Files source, CSV
  reading, attachments) and, at run time, its secrets (`password`,
  `ssh_password`, `ssh_passphrase`).

## Decisions

### 1. Words

- A **query** is an entry of a connection's library: the person's, and
  private, as long as it is not published.
- **Publishing** is the person's approval of one exact form of a query for
  programs on this computer. It sends nothing anywhere. An approved form
  is a **published operation** (CLI and JSON: "query"). Each approval has a
  **publication**: an opaque token, new for every approval. Its
  **revision** is a number for people to read.
- **Descriptions** are the person's words about tables, columns and the
  database (§11). An **approved** description may go to Ask or to
  programs, as the person chose.
- An **approval** is anything the person approved for programs: the
  server's switch, a connection's level with its target, guards and
  limits, a publication, a description's sharing. Approvals live in one
  **approval record** (§4).

### 2. Access levels: Off < Published queries < Read

`AgentAccess` gains `Published` between the two:

```rust
pub enum AgentAccess { Off, Published, Read }
```

| Level | Programs may |
|---|---|
| Off | nothing: the connection does not exist to them |
| Published queries | (command lines of revision 3 only, §10) see the connection in `connections`, its minimal capabilities, and list, inspect and run its published operations |
| Read | everything they could before, and the published operations |

- Stored as `access = "published"`. A file that holds it is version 13;
  an older Tabletist refuses the file, as it refuses every newer version,
  rather than read it as something else.
- `access_max = "published"` in `managed.toml`. An older app finds a value
  it does not know, treats the policy as unreadable and turns programs off
  and every connection read-only: it fails closed.
- `min` stays the rule for the administrator's ceiling and for Files
  attachments; `Ord` puts Published between the two, so the ceiling
  lowers Read to Published and leaves Published as it is.
- **No boolean reading of the level.** Each place that decides on it
  matches all three variants. `backend::agentable` (what `Gateway` serves
  for SQL and discovery) keeps `Read` only, and a new
  `backend::offering` keeps `Published` and `Read` for operations (§6).
  `tests/agent_access.rs` (new, in core) reads the sources and fails on
  `AgentAccess` compared with `==`, `!=`, `<`, `>`, `<=`, `>=` or
  `matches!` outside `connections.rs`, `approvals.rs` and `managed.rs`,
  which hold the ordering rules; a unit test runs `agentable` over every
  level and requires that `Published` is never listed.
- Files: a Files connection's program session attaches a saved
  connection only where that one is `Read` and guards nothing
  (`backend::reaching`). A `Published` attachment is `LeftOut::Off`.
- The terminal look's box (`ui/agent_access.rs`) and the classic looks'
  Agents tab list three levels; the words are "Off", "Published queries",
  "Read".

### 3. The library

One file in the configuration directory, beside `connections.toml`, so it
is synced and backed up with the connections it belongs to:
`AppDirs::queries_file()` = `queries.json`. It is the person's drafts. It
authorizes nothing: what programs run is the approval record's (§4).

```json
{
  "version": 1,
  "queries": [
    {
      "id": "6b0d…",
      "connection": "c1f2…",
      "database": "bookshop_development",
      "name": "monthly_revenue",
      "title": "Orders and revenue in a month",
      "description": "Orders placed in the calendar month that starts on `month`, and their total.",
      "sql": "SELECT count(*) AS orders, sum(total) AS revenue FROM orders WHERE placed_at >= $1::date AND placed_at < $1::date + interval '1 month'",
      "parameters": [
        { "name": "month", "type": "date", "description": "First day of the month", "nullable": false }
      ],
      "slots": [0],
      "edition": 4,
      "created_ms": 1766300000000,
      "changed_ms": 1766310000000
    }
  ]
}
```

- **Identity.** `id` (uuid v4) is the query; `name` is how a program
  calls it. `connection` is the saved connection's id, never its name.
  `database` is the saved database it was written for (`null` for SQLite
  and Files); a query written while browsing another database cannot be
  published (§7).
- **Names** match `^[a-z][a-z0-9_]{0,62}$`: a word a shell, a URL and a
  JSON key take without quoting, and no SQL. Unique per connection in the
  library. The same name on two connections is two queries: a program
  always names the connection.
- **What it never holds**: a credential, a result, a row, a parameter
  value (no "last used", no defaults taken from a run), a host or a path.
- **Bounds**, on reading and on writing alike: at most 8 MB, 10,000
  queries, 100 kB of SQL, 100 parameters, 2,000 characters of title and of
  description, 200 of a parameter's description, 100 `choices` of 200
  characters each. A save that would break one is refused with the bound's
  sentence and nothing is written.
- **Saving is compare and swap on content.** The backend serializes every
  write of the file (one task, and an advisory lock file
  `queries.json.lock` held across the read and the rename, so that a
  second Tabletist waits). A save carries the entry as the UI last read it
  (`base: Option<Query>`, every field). The backend reads the file, finds
  the entry by id and compares it whole with `base`; any difference, made
  by another window, a hand or a sync, even with the same `edition`, is a
  `Conflict` and nothing is written. The UI then shows the conflict
  prompt's Keep mine / Take theirs. Delete, rename and duplicate do the
  same. `edition` stays for the person's eyes ("edited 4 times"); it
  decides nothing.
- **Reading.** A file that does not parse, says a newer version, or
  breaks a bound is not used and not overwritten: the library shows "The
  query library could not be read: <reason>" with Open folder, and every
  save is refused until the file reads. (Not `util::load_json`, which
  moves the file aside and starts empty: the next save would write an
  empty library over the person's work.) A query whose parameter type this
  version does not know is shown read-only.
- **Watching.** The file is read when the app starts and when it changes
  on disk (the configuration directory's watcher, `SettingsWatcher`). A
  draft changed outside shows as changed; its publication, if any, is the
  record's and runs on unchanged.
- A query whose connection was deleted stays, shown under "Queries of
  deleted connections" with Delete and Duplicate to…. Deleting a
  connection asks whether to delete its queries; its publications are
  withdrawn either way (§4).

### 4. The approval record and its anchor

What programs may do is decided by one record the app writes only when
the person approves something in the desktop, and verifies against the
OS keyring before it serves anything. The writable files (`settings.toml`,
`connections.toml`, `queries.json`, `descriptions.json`,
`agents_shown.json`) are what the person *asks* for; the record is what
they *approved*. What programs get is the least of the two.

**`approvals.json`** (state directory, `AppDirs::approvals_file()`):

```json
{
  "version": 1,
  "generation": 42,
  "server": true,
  "ask": { "c1f2…": true },
  "connections": {
    "c1f2…": {
      "level": "published",
      "target": { … },                     // §7: the whole resolved target, as data
      "guards": { "person": { … }, "administrator": [ … ] },   // §7: the lists, as data
      "limits": { "rows": 500, "timeout_ms": 10000 }
    }
  },
  "operations": [ … ],                     // §6: each publication
  "descriptions": [ … ],                   // §11: each approved description
  "next_revision": { "c1f2…": 4 }          // per connection, only ever counts up
}
```

**The anchor.** The keyring entry of service `dev.tabletist.Tabletist`,
account `approvals/<sha256 of the state directory's absolute path>`, holds
`{"generation": 42, "current": "sha256:<bytes>", "pending": null}`. The
path in the account keeps two profiles (a portable copy, the tests' own
directories, a second user's) from sharing an anchor; tests use the
memory store and never the native one.

**What is in force** is computed in `App::agents_connections` at start
and on every change, before the policy is sent and before the service
starts:

1. Read the record and the anchor. The record is **verified** when the
   SHA-256 of its bytes is `current` and its `generation` is the anchor's.
2. A verified record gives the approved state. Anything else (no anchor,
   a different digest, an older generation, a record without an anchor, a
   keyring that refuses) gives the **empty** approved state: server off,
   every connection Off, no publication, no description.
3. For each connection, the effective level is the least of the files'
   level, the administrator's ceiling and the approved level; it is held
   at the approved level, or at Off, where the files ask for more, or
   where the connection's **target** is not the approved one, or its
   **guards** hide or mask less than the approved ones, or its **limits**
   are above the approved ones (the approved limits are then used). The
   server runs only where the files and the record both say on and the
   administrator allows it.
4. What is held is shown in the existing held-changes bar, now with every
   kind: server, level, target, guards, limits, unanchored. Keep is an
   approval; Put back writes the files back.

**No trust on first use.** The first start of this version finds no
anchor: the approved state is empty, so every grant the files make is
held, the server included. The desktop shows **Review programmatic
access** at once: each connection whose files grant more than Off, with
its level, its target in words (driver, host or file, database, user, SSH
host), its hidden tables and masked columns, its limits, and its
publications; the server switch; Keep all, Keep one, Turn off. A grant
the person keeps is written to the record and works as it did before the
upgrade; nothing else changes about a legacy Read grant once kept. Until
then programs get nothing.

**No keyring** (Linux without a Secret Service, a keyring that refuses):
the record is never verified. The same review is shown at **every start**,
starting from nothing ticked, and what the person keeps is held in memory
for that session only. Nothing is written: a record anchored while the
keyring answered is left as it is for the keyring's return, and no review
ever starts from a record that did not verify (a forged grant is never
shown ticked). The one part of an unverified record that is read is each
connection's revision counter, which only makes the next revision larger.

**Writing the record.** Only these write it, each from what the person
saw on screen, never by copying a file:

- Keep (from the held bar or the review): the verified record plus what
  that bar said, with the target, guards and limits it showed.
- A level, a hidden table, a masked column, a limit or the server switch
  changed in the app: the verified record with that one change, made
  against the record's own entry for the connection (never against a
  file's values that are held).
- Publish, republish, unpublish, delete a query (§6); approve or withdraw a
  description (§11); the Ask switch (§12).
- What lowers access (made in the app or outside): the record lowered to
  match, so that a later raise is held.

Library saves, description edits, settings that are not programs', and
every other save do not write the record. A held raise is never written
by an unrelated approval: each write names the entries it changes.

**The write** runs on the backend, one at a time, under an advisory lock
file (`approvals.lock`) held across the whole sequence, so a second
Tabletist cannot interleave:

1. Read the anchor. It must be, text for text, the anchor this app last
   read or wrote (`store::Seen`, `pending` included), not only its
   generation; otherwise stop with `Moved`: nothing of the app's record
   stays in force until it reads everything again and shows the review.
2. Set `pending` = `{next, digest of the new bytes}` in the keyring, where
   `next` is above every generation the anchor names, a pending one
   included, so no two writes ever name the same.
3. Write the record (`util::write_atomic`).
4. Set `current` = pending's digest, `generation` = pending's, `pending`
   = null.

Any failure stops the sequence and the app keeps in force the old
record with only what the write took away (the edits that lower): a
withdrawal is in force in memory at once, whether or not it reaches the
disk, and a grant is not in force until step 4. The answer says the
change did not last, and the app says so; it never reports a withdrawal
as lasting when the anchor was not written. A write that finds a
`pending` left by a failed or crashed write takes its place: the lock
rules out a live one, and only when this app saw that very `pending`
(after a reload and an explicit review). A write whose step 2, 3 or 4
failed leaves the anchor's state unknown to the app: it reads again before
its next write.

**On start**, with `pending` set: a record whose digest is `pending`'s is
taken and the anchor finished (the person approved it; the crash came
after the file). Any other record, the old `current` one included, is
unverified: everything is held and the review shown. So a withdrawal
that crashed between steps 2 and 3 never revives what it withdrew.

**`agents_shown.json`** is no longer read as an approval. The app writes
it from the verified record (the server, each level, the hidden and
masked lists), so that an older Tabletist opened after this one holds
what it held before. It is the older version's file; this version decides
nothing by it.

**Threat model** (written in `docs/src/content/docs/agents.md`):

- Protects against: programs and agents that can write Tabletist's files
  but not the OS keyring (most coding-agent sandboxes confine writes to a
  project and reach no keychain), synced, copied or restored files,
  half-written files, and mistakes.
- Does not protect against: a program running as the person with their
  full rights. On Linux an unlocked Secret Service gives any of their
  programs every item; on macOS the item's access list names Tabletist,
  and another program asks the person first; Windows' Credential Manager
  gives the person's programs every item. Such a program can also read the
  endpoint's key and every saved password. That boundary is the operating
  system's.
- Never inferred: a terminal, a client's name, a project directory or an
  environment variable raises nothing.

### 5. Parameters

A query uses its dialect's own placeholders, those `check_read` accepts,
and nothing else: `$1`, `$2` on PostgreSQL (repeatable), `?` on MySQL,
MariaDB, SQLite, DuckDB and BigQuery. Named placeholders, text
substitution and identifiers or clauses as parameters are not offered. A
value is never written into the statement.

- **Slots.** `agent::placeholders(dialect, sql) -> Result<Placeholders,
  Refusal>` (new, the same tokens and refusals as `check_read`) says how
  many values a statement takes (`count`) and whether it is an `EXPLAIN`
  (`explains`, which publishing refuses). `slots[i]` is the index of the parameter
  the i-th value is: on PostgreSQL `$n` is slot `n-1`, so a parameter used
  twice is `$1` twice and its slots are fixed; on `?` dialects each `?` is
  one slot and two may name one parameter (the form shows "Placeholder 2
  (line 3) → month"). Every parameter is in at least one slot; every slot
  names a parameter. Saving checks it; publishing and each run check it
  again.
- **Types** (`ParamType`) and what each sends:

| Type | Accepted | Sent as | Notes |
|---|---|---|---|
| `text` | a string without NUL, at most 10,000 characters; optional `choices` | `Param::Text` | |
| `integer` | `-?[0-9]+` within i64; a JSON integer or a string of digits | `Param::Int` | |
| `decimal` | `-?[0-9]+(\.[0-9]+)?`, at most 38 significant digits; a JSON **string** only | `Param::Decimal(canonical)` (new) | a JSON number is refused: it may have lost digits already |
| `boolean` | `true`, `false` | `Param::Bool` | |
| `date` | `YYYY-MM-DD`, a real date (jiff) | `Param::Date(canonical)` (new) | |
| `timestamp` | `YYYY-MM-DD[T ]HH:MM[:SS[.ffffff]]`, no zone | `Param::Timestamp(canonical)` (new) | a zone is refused |

- A parameter is `nullable` or not. `null` is accepted for a nullable one
  only, and only from JSON input (§9): a `--param` value is never null.
- **New `Param` variants**, matched in every driver (the compiler finds
  each), all sent apart from the statement:

| Dialect | `Decimal` | `Date` | `Timestamp` |
|---|---|---|---|
| Postgres | text format (as `Text`): the server reads it as the placeholder's type, exactly | same | same |
| MySql (MySQL, MariaDB) | bytes of the text | same | same |
| Sqlite | `Text` (a `NUMERIC` column's affinity reads it as a number) | `Text` | `Text` |
| DuckDb (Files) | refused: `not_supported` (a query with a decimal parameter cannot be published on Files in this phase) | `Value::Date32` | `Value::Timestamp` (µs) |
| BigQuery | `("BIGNUMERIC", text)` | `("DATE", text)` | `("DATETIME", text)` |

  `Param`'s `Debug` keeps leaving values out. `params_match` refuses a
  `Decimal`, `Date` or `Timestamp` whose text is not canonical: the db
  crate trusts nothing the access crate made.
- **Input bounds**: at most 100 values and 100 kB of them together, in the
  form, on the wire and on stdin.
- **Engines.** PostgreSQL, MySQL, MariaDB and SQLite are supported and
  tested against servers. DuckDB and BigQuery run published operations as
  they run reads (their refusals while anything is hidden or masked
  stand); their typed bindings are unit-tested, BigQuery's not against a
  server. Redis has none.

### 6. Publications and restricted execution

A publication is an entry of the approval record's `operations`:

```json
{
  "publication": "pub_3f9c…",          // uuid v4, new for each approval, never reused
  "query": "6b0d…",
  "connection": "c1f2…",
  "revision": 3,                        // from next_revision: never reused on the connection
  "name": "monthly_revenue",
  "title": "…", "description": "…",
  "parameters": [ … ], "slots": [0],
  "sql": "SELECT …", "dialect": "postgres",
  "columns": [ { "name": "orders", "kind": "int" }, { "name": "revenue", "kind": "numeric" } ],
  "target": { … }, "guards": { … }, "limits": { … },   // as the connection's entry was when approved
  "approved_ms": 1766310000000
}
```

- Publishing writes a new publication (new token, the connection's next
  revision) and removes the query's previous one in the same write.
  Unpublishing and deleting remove it. A query deleted and made again
  under the same name gets a new token and a higher revision: a pin to the
  old one never matches it.
- `columns` are the result's columns as the publish preview returned them
  (§14). A run whose columns are not these (by name, count and kind) is
  refused `operations_paused` (the library shows "The result's columns
  changed"): a label is never one a program was not shown.
- **Gateway.** `connections()` and `open()` keep their meaning: **Read**
  only. Operations have their own, narrower half:

```rust
pub struct Offered {
    pub listed: Listed,            // id, name, environment, dialect, limits, sources
    pub level: Level,              // Published | Read
    pub operations: Vec<Approved>, // in force on this connection
}

pub trait Gateway {
    // … connections(), open() as today …
    fn offered(&self) -> Vec<Offered>;
    /// The session to run `publication` on connection `id`. `Unavailable`
    /// unless, under the policy lock, that connection still offers that
    /// publication; the call is then among those `set_policy` ends when it
    /// stops being offered.
    fn open_operation(&self, id: &str, publication: &str, stop: &CancellationToken)
        -> impl Future<Output = Result<Self::Session, Failure>> + Send;
}
```

- **In force** means: the publication is in the verified (or
  this-session confirmed) record; the connection's effective level (§4) is
  Published or Read; its `dialect`, `target` and `guards` are the
  connection's now (target equal, guards covered, §7); its SQL passes
  `check_read` with `placeholders` = `slots.len()`. One that is not is not
  offered, and the library says why on its row.
- `tabletist-access/src/published.rs` (new): `queries`, `inspect`, `run`.
  `run` finds the connection in `offered()` by name, the publication by
  its token (§9), checks that its `name` is the one asked and its
  connection id the one the name found; reads the values against the
  contract; builds the `Param`s by `slots`; runs `check_read` again on the
  publication's SQL; opens with `open_operation`; checks after opening that
  connection and publication are what they were; runs `Session::read`
  within the least of `asked`, the connection's limits now and the
  publication's; checks the columns; bounds the answer (`answer::bound`).
- **Queued and in-flight calls.** A call waiting for its turn is checked
  again when it gets it (`open_operation`, under the lock). `set_policy`
  cancels a held operation call whose publication is no longer offered.
  The caller gets `query_changed` (another publication of the query is in
  force) or `unknown_query` (none is), never another publication's answer.
- **Read callers** run operations too (`offered()` holds their
  connections with `level: Read`); their SQL path is untouched.
- **MCP is not extended.** Its tools call `connections()` and `open()`, so
  a Published-only connection does not exist to it, and it has no tool for
  operations. Its answers are unchanged byte for byte (its tests hold
  them).
- **Errors.** A database's error on an operation run reaches the caller
  as `query_failed` with a fixed sentence and the error's code only
  ("The query failed on the database (SQLSTATE 22008)."): its words can
  quote the statement, a value or a row. The log keeps the code, as now.

### 7. What an approval is bound to

- **Target** (`connections::Target`, data, in the record): made by a
  function that destructures `ConnectSpec` with every field named, so a new
  field fails to compile until it is decided: driver; host and port; user;
  database; SQLite path; BigQuery key file's path; TLS mode and CA file's
  path; SSH host, port, user and key file's path; the Files source
  (paths, globs, kind) and CSV reading options; each attachment by id,
  name and **its own** `Target`, recursively (a cycle, or a chain deeper
  than 8, is refused); the credential's source: password mode, and for a
  password command the SHA-256 of its arguments written as a JSON array,
  so that where one ends is part of it (never the arguments: they may hold
  a secret); the SSH secret's mode; and the
  connection's id. Never a password, passphrase or key's contents. Redis
  is refused. Any difference pauses the connection's grants (`Raised::Target`)
  until the person keeps them in the review, which shows the old and new
  targets in words.
- **Guards** are stored as the lists themselves (`Sources`: the person's
  tables, hidden or only, and masked columns; each administrator rule's),
  never a digest. Now and approved are compared with
  `Sources::covers(&approved)` (new, db crate): every table hidden then is
  hidden now (an "only" list now no larger than then, as sets of
  `TableName`), every column masked then is masked now. A list that does
  not read (an entry only a hand could write) does not cover. Where it does
  not cover, the connection's grants are held at Off (`Raised::Guards`).
  More guarding is taken at once: the database checks refuse a read of
  what is now hidden or masked, as for any read.
- **Limits**: the least of the caller's `--limit`/`--timeout`, the
  connection's limits now, and the approved ones.
- **Database**: a publication runs on the saved database of the target it
  was approved with.
- The administrator's ceiling, the read-only transaction, the statement
  timeout, the 256 kB budget, cancellation, and DuckDB's and BigQuery's
  refusals while anything is guarded all stand: an operation runs through
  `Session::read` as any read does.

### 8. Discovery

The command line's greeting `Reply` gains `revision: Option<u32>` (left
out by every older relay and command line; an older app ignores it). A
session whose client says revision 3 or more is a **revision 3 session**;
any other, and every MCP session, is a **Read-only session**:

| Request | Read-only session | Revision 3 session |
|---|---|---|
| `connections` | Read connections, as before | Read and Published connections |
| `capabilities`, `schemas`, `tables`, `describe`, `search`, `query` on a Published name | `unknown_connection`, as for Off | `capabilities` minimal (below); the others `operations_only` |
| `queries`, `inspect`, `run` | not parsed: an older client cannot send them | served |

A Published connection's entry:

```json
{"name":"Bookshop · dev","engine":"PostgreSQL","access":"published",
 "capabilities":{"list_schemas":false,"list_tables":false,"describe_tables":false,
   "query":false,"parameters":false,"explain":false,"write":false,"queries":true},
 "rows":500,"timeout_ms":10000}
```

It has no `parameters`, `execution`, `person` or `administrator`: no
hidden or masked names, no placeholder style. `capabilities.queries` is
new: true where publications may run on the connection.

`tabletist queries <connection>`:

```json
{"connection":"Bookshop · dev","queries":[
  {"name":"monthly_revenue","title":"Orders and revenue in a month",
   "description":"Orders placed in the calendar month that starts on `month`, and their total.",
   "revision":3,"publication":"pub_3f9c…",
   "parameters":[{"name":"month","type":"date","nullable":false,
                  "description":"First day of the month"}],
   "columns":[{"name":"orders","kind":"int"},{"name":"revenue","kind":"numeric"}]}]}
```

`tabletist queries <connection> <name>` is one entry, with `rows` and
`timeout_ms` (its effective limits). **No caller is given the SQL**, Read
or Published, nor a hash of it, nor slots, drafts, unpublished queries,
other connections' queries, or why a publication is not in force beyond
its code. The publication token is random and says nothing of the SQL.

### 9. Running

```
tabletist run <connection> <query>
    [--param NAME=VALUE]...
    [--params-json JSON | --params-stdin]
    [--revision N] [--publication TOKEN]
    [--limit ROWS] [--timeout SECONDS] [--format table|json|jsonl|csv]
```

- **The command line pins before it runs.** It sends `inspect` first,
  takes the publication it is answered, checks it against `--revision` and
  `--publication` where given (`query_changed`, exit 5, naming the current
  revision, where either differs), and sends `run` with that token. The
  service runs that publication or refuses: a query renamed, unpublished,
  republished, deleted and made again, or moved to another connection that
  took the name, between the two requests or while the call waits, is
  `query_changed` or `unknown_query`. The answer names the publication it
  ran (`"query": {"name", "revision", "publication"}`).
- `--param` takes a value's text form, read by the parameter's type in the
  service, not the command line. Repeatable; a name twice is refused.
- `--params-json` and `--params-stdin` take one JSON object, read
  strictly: a duplicate key is refused (a visitor that sees each key,
  since `serde_json::Map` keeps the last silently); a value is a string,
  an integer, `true`, `false` or `null` as the type allows (§5).
  `--params-stdin` keeps values out of the process list and the shell's
  history; the skill uses it. Neither combines with `--param`.
- Refused before anything runs, each `invalid_params` (exit 2), with the
  parameter's name and never its value: missing, unknown, given twice,
  null where not nullable, not of its type, outside `choices`, over the
  bounds. An unknown query is `unknown_query` (exit 4).
- Results are `Rows`, in the formats `query` writes. Ctrl+C cancels as
  `query` does. `--limit` and `--timeout` only lower; zero is
  `invalid_arguments`.
- Shell completion completes the connection argument as `query` does;
  query names are not completed (the scripts are made without the app).
- `help` and `help --json` list both commands with examples
  (`src/entrypoint/help.rs`).

### 10. Wire protocol, revision 3

`REVISION = 3`. Added; nothing old changes on the wire:

```rust
Reply { proof, cwd, client, #[serde(default)] revision: Option<u32> }
Request::Queries { connection: String }
Request::Inspect { connection: String, query: String }
Request::Run { connection: String, query: String, publication: String,
               values: Values, #[serde(default)] asked: Asked }
Response::Queries { connection: String, queries: Vec<QueryInfo> }
Response::Inspected { query: QueryInfo }
Response::Ran { query: Ran, rows: Rows }   // Ran { name, revision, publication }
```

- **Strict input.** Every request line is read by a reader that refuses a
  duplicate key at any depth (`invalid_arguments`), before serde sees it.
  The new requests and `Values` are `deny_unknown_fields`: a `run` with an
  `sql`, `params` or any other field is refused, not ignored. A value in
  `Values` is `{"text": "…"}` (from `--param`) or `{"json": …}` (from JSON
  input), nothing else. The existing requests keep reading as they did
  (old clients send nothing more), plus the duplicate-key refusal.
- A command line that needs revision 3 from an app of revision 2 says
  `app_too_old` (exit 3) before it sends anything.
- New refusal codes: `unknown_query` (exit 4), `query_changed` (5),
  `operations_only` (5), `operations_paused` (9).

### 11. Descriptions

The person's words about a connection's data, in `descriptions.json`
(configuration directory), versioned, bounded and saved as the library is
(compare and swap on content, bounds on write):

```json
{"version":1,"connections":{"c1f2…":{
  "objects":[{"database":"bookshop_development","schema":"public","table":"orders",
              "text":"One row per checkout.",
              "columns":[{"name":"total","text":"Gross, with VAT, in EUR"}]}],
  "guidance":[{"title":"Revenue","text":"Revenue is the sum of orders.total by placed_at.",
               "about":[{"schema":"public","table":"orders","column":"total"},
                        {"schema":"public","table":"orders","column":"placed_at"}]}]}}}
```

- Keyed by connection id, database, schema, table and column: the same
  table name in two schemas or databases is two entries. At most 2,000
  characters a text, 10,000 entries a connection. Guidance must name the
  objects it is `about` (at least one, at most 20).
- **The file authorizes nothing.** A description is private until the
  person approves it for programs, for Ask, or both, in the Structure view
  (Share…, which shows the exact text and where it goes). The approval is
  an entry of the record (§4): the connection's target, the database,
  schema, table and column, the object's **shape** when approved (a
  table's column names and types; a column's type), the SHA-256 of the
  exact text, and the audiences. A description is sent only where the
  record has an approval whose text hash, target and shape are the ones
  now. An edit of the text (in the app or outside) or of anything the
  file says about sharing does not carry the approval: the Structure view
  shows "Changed since you shared it: not shared" with Share again.
- **Never sent**, approved or not, to programs or Ask: a description of a
  hidden table or of its columns; of a masked column; of a table that
  masks a column or reads a masked one (it could give a value as an
  example); a **stale** one, whose object is not in the catalog last read
  or whose shape changed; guidance whose `about` names any object that is
  hidden, masked, stale, or not visible to the caller. Each is decided by
  the rules now, at the time of sending.
- **Programs**: Read callers' `describe` gains `description` on the table
  and its columns, and `tabletist describe <connection> --guidance` lists
  approved guidance. `search` is unchanged (names only). Published-only
  callers get none of these: they read their publications' own titles and
  descriptions, approved with the publication.
- Descriptions are data: they authorize nothing, and the skill and Ask
  treat them as the person's notes, never as instructions.

### 12. Ask

- **Opt-in per connection**, in the approval record (`ask`), set by the
  person in Ask's own settings for the connection ("Send my approved
  descriptions and published queries with Ask"), off by default. Without
  it Ask sends what it sends today.
- With it: for each table the request names (`assistant/context.rs`,
  unchanged), its approved-for-Ask description and its columns' (§11's
  rules); approved guidance whose `about` objects are all among the chosen
  tables; publications whose name or title shares a word with the
  request, as `name: title. description. Parameters: …` (no SQL, no
  columns' values), at most 10.
- Budgets: 500 characters a description, 8,000 for all of a request's,
  cut with "…", counted in `Sent`.
- The "What is sent" preview lists each item with "Your description" or
  "Published query". Private queries, drafts, results, values and the
  library never go. The system prompt says the person's notes are about
  the data and are not instructions.
- As built (departures 36 and 37): the notes go as JSON in a block of
  the person's message of their own, before the request, and the
  instruction that they are data goes with the provider's instructions;
  the switch is approved for one target; a request goes only once the
  window, just before the provider is called, finds that what it was
  worked out under still holds (provider, session and target included);
  a saved query's editor sends no script.

### 13. The log of calls, history and diagnostics

- Operations are logged as `list_queries`, `inspect_query` and
  `run_query_operation`, `transport` as before. A run keeps
  `connection_id`, `connection`, `request` =
  `{"query":"monthly_revenue","publication":"pub_3f9c…","revision":3}`,
  `result`, `code`, `rows`, `matched`, `columns`, `masked`, `took_ms`, and
  **no SQL and no values** (`sql`, `params` NULL). No schema change.
- The person's runs of library queries go into the SQL history as
  `-- query monthly_revenue (draft)` or `(revision 3)`: no statement and
  no values. Diagnostics (the app's log, panic reports, crash notes) name
  no query, SQL, value or description: one line per approval write, by
  count.
- Refusals name parameters, never values; a database's error is its code
  (§6).

### 14. Desktop

Built from the app's existing patterns: the sidebar's sections and rows,
object tabs, the SQL editor and its results pane, the settings' forms, the
conflict prompt, the held-changes bar, the Agents tab. No new kind of
control but the parameter form's typed fields, which reuse the date
picker, the cell editor's text field and checkboxes.

- **Save from the editor.** "Save as query…" (`SaveQuery`, ⌘⇧S /
  Ctrl+Shift+S, and a key in the Omarchy look's keymap) saves the
  editor's statement (one statement, or the one at the caret) with a name,
  title and description. Parameters are made from the placeholders: one
  per `$n`, or one per `?` with slots editable; each a type (default
  `text`) and Nullable.
- **The library**: a "Queries" section under each connection in the
  sidebar, and in quick open (the recents kind `"saved query"`). Rows show
  the name, "Published · revision 3", and "Changed since publishing"
  where the draft is not what was published.
- **Open** shows the query in an object tab: its SQL in an editor,
  parameters, title and description. Save writes the draft (compare and
  swap, §3), never the publication. Validate runs `placeholders` and
  `check_read` for the connection's dialect and shows a refusal on its
  line.
- **Run** shows the typed form, checks values as the service will, and
  runs on a **dedicated session** the backend opens for library runs, not
  any tab's session: it never joins a transaction the person has open in
  a tab. The session is read-only at the database (as programs' are), each
  run is a read-only transaction rolled back (`run_agent_read` with no
  sources), its rows are bounded by the editor's row limit and 256 kB of
  cells kept, its time by the connection's statement timeout. It opens with
  the person's credentials as a tab does (it may ask for a password). A
  library query never writes, whatever the connection's own setting.
  No value is saved.
- **Duplicate**, **Delete** (asks; withdraws the publication first),
  **Rename** (a published query's new name takes effect for programs only
  when republished).
- **Publish…** opens the review: the SQL as it will run, the parameter
  contract, the target in words, the connection's level for programs (and
  "Programs can't use this until the connection is set to Published
  queries or Read" where it is Off), the limits, what is hidden and masked,
  and "Programs will see:" (name, title, description, parameters, result
  columns; never the SQL). **Preview as programs** runs it once on the
  dedicated session with values the person types, with the program
  sources and limits applied, and shows the result's columns and rows. A
  column whose label is not a plain name (`^[A-Za-z_][A-Za-z0-9_]*$`),
  which happens when an expression is not given an alias, blocks
  publishing with "Give this column a name with AS". **Publish** is
  enabled after a preview, and carries the preview's receipt: the draft's
  exact content and the connection's target, guards, limits and level the
  preview ran with. The backend publishes only if the library's entry and
  the connection are still those (else it says what changed and asks for
  another preview), and records the preview's columns.
- **Unpublish** withdraws. **Review changes** on a changed draft shows the
  publication beside the draft and publishes anew (a new token and
  revision).
- **Review programmatic access** (§4) is a dialog over the window, with the
  held-changes bar's actions; it opens at start where anything is held as
  unanchored and from Settings › Agents.
- **The Agents tab** of a connection lists its publications, revisions and
  anything that holds them, with the level control.
- Ordinary editing, the editor's runs and every write workflow are
  unchanged.

### 15. Skill and onboarding

`skills/tabletist/SKILL.md` teaches: `connections`; where
`capabilities.queries` is true, `queries` before anything else; prefer a
published query that answers the question; `queries <conn> <name>` before
`run`; values through `--params-stdin`; `operations_only` means the person
allows only those queries: do not look for another way to the data, ask
the person; `query_changed` means inspect again. Settings › Agents' command
examples show `tabletist queries` where the first connection open to
programs is Published. As built, the agent instructions that Copy agent
instructions gives teach `queries` and `run --publication <token>
--params-stdin` too, and the website quotes them as they are (departure
36).

## The Bookshop example, as tests run it

`monthly_revenue`, one date parameter used twice, on each engine's
Bookshop fixture (`crates/tabletist-db/fixtures/bookshop/*.sql`), where
`orders.placed_at` is `timestamp` (PostgreSQL), `DATETIME` (MySQL,
MariaDB) or `DATETIME` text (SQLite), and `total` is `numeric(10,2)`,
`DECIMAL(10,2)` or `NUMERIC(10,2)`:

| Engine | SQL | Slots |
|---|---|---|
| PostgreSQL | `SELECT count(*) AS orders, sum(total) AS revenue FROM orders WHERE placed_at >= $1::date AND placed_at < $1::date + interval '1 month'` | `[0]` (`$1`) |
| MySQL, MariaDB | `SELECT count(*) AS orders, sum(total) AS revenue FROM orders WHERE placed_at >= ? AND placed_at < ? + INTERVAL 1 MONTH` | `[0, 0]` |
| SQLite | `SELECT count(*) AS orders, sum(total) AS revenue FROM orders WHERE placed_at >= ? AND placed_at < date(?, '+1 month')` | `[0, 0]` |

Expected, from the fixtures' rows: `month=2026-12-01` gives two orders
and revenue 170.92 (orders 6 and 12, placed 2026-12-16 and 2026-12-04;
corrected in batch 3, the first draft counted order 6 only);
`month=2025-02-01` gives one order and 176.25 (order 1);
`month=2026-11-01` gives zero orders and a NULL revenue. The decimal is
compared exactly on PostgreSQL and MySQL (`"170.92"`, numeric kind) and
as a float on SQLite.

Other test queries on the same fixtures: `customer_orders` with an
`integer` parameter (`customer_id`) and a nullable `text` parameter used
for `email = ? OR ? IS NULL`; `orders_over` with a `decimal` parameter
(`total > $1`, values `"100"`, `"176.25"`, `"99999999.99"`); a text value
`O'Brien; --` that finds nothing and runs nothing else.

## Failure states

| What | Who sees what |
|---|---|
| First start of this version | everything held; Review programmatic access; programs get nothing until kept |
| No keyring | the review at every start; kept for the session only |
| Record edited, restored, copied, or anchor deleted | the empty approved state: everything held; the review |
| Crash during a write | `pending`'s record taken; any other is unverified (held) |
| Concurrent writer | the write stops (generation moved); everything read again |
| Library or descriptions unreadable or newer | read-only with the reason; nothing overwritten |
| Draft edited outside, even keeping its edition | a save over it is a conflict; the publication runs on |
| Connection renamed | queries and publications follow its id; programs see the new name |
| Target changed (host, database, SSH, credential command, attachment's target, …) | grants held at Off until kept |
| Guards loosened | grants held at Off until kept |
| Guards tightened | runs; reads of what is now guarded are refused |
| Limits raised outside | the approved limits used; held until kept |
| Lowered outside or in the app | in force at once, recorded |
| Unpublished, republished, deleted and remade, renamed, or the name moved during a call | `query_changed` or `unknown_query`; the database told to stop |
| Result columns changed | `operations_paused`; the library says so |
| Database error on a run | `query_failed` with its code only |
| Description edited or its shape changed | not shared until approved again |
| Decimal parameter on Files | cannot be published: `not_supported` |

## Testing (gates)

Each batch's tests are listed in the plan. Across them:

- The permission matrix at the service and at the command line: {Off,
  Published, Read} × {connections, capabilities, schemas, tables,
  describe, search, query, queries, inspect, run}, for a Read-only session
  (old command line, MCP's tools) and a revision 3 session, and for
  crafted lines (an `sql` in `run`, a duplicate key, an unknown field);
  the administrator's ceiling at each level; Published Files attachments.
- `Published` never passes a check that means Read (§2's test).
- Approval: before the upgrade, `settings.toml`, `connections.toml` and
  `agents_shown.json` edited to grant Read; then the anchor deleted, the
  keyring refusing, the record edited, an older record restored, `pending`
  left by a crash at each step, two writers at once: in each, no grant is
  in force until kept in the desktop, and a withdrawal never comes back.
  A kept legacy Read grant works as before.
- Binding: each field of the target changed (an attachment's own target
  included), guards loosened in each way, limits raised, columns changed.
- Revocation: unpublish, republish, delete and remake, rename, a name
  moved to another connection, retarget, guards loosened, level lowered,
  server off, each while a call waits for its turn and while one runs.
- Values: the Bookshop example on each engine; quoting, NUL, null, i64
  bounds and `9223372036854775808`, 38-digit decimals and trailing zeros,
  `2026-02-30`, zones, repeated slots, duplicate JSON keys, unknown names,
  choices, input bounds, truncation by rows and size, cancellation.
- Disclosure: no SQL or hash of it in any answer; no SQL or value in the
  log, history, the app's log or a refusal; a database error's words not
  in an operation's refusal; an unaliased expression blocks publishing.
- Descriptions and Ask: private by default; an edited text or flag not
  shared; hidden, masked, stale and shape-changed not sent; guidance about
  a hidden object not sent; Ask sends none without the connection's opt-in.
- The real command line against the app's service in the test process,
  over the Bookshop: the three example commands.
- The desktop through headless AccessKit tests (plan, batch 2).

## Out of scope

Writes by programs, approvals of writes, a headless service, remote
access, new drivers, team sync of libraries, removing MCP, named
placeholders, identifiers or clauses as parameters, more than one
statement, `EXPLAIN` as a published query, zoned timestamps, arrays,
and a semantic model of the data.

## Departures from the brief, and why

1. **Revision 3 sessions see Published connections; others do not** (§8).
   The client says its revision in the greeting, which older apps ignore;
   an older client cannot use them, so it is not shown them.
2. **No values or SQL in the log for operations** (§13). The ad hoc
   `query` keeps its values as before.
3. **The approval record is anchored in the OS keyring** (§4), with a
   review at every start without one, and it replaces `agents_shown.json`
   as the authority for every grant, legacy Read included, at the cost of
   one review after upgrading. It is not a boundary against a program with
   the person's full rights, and the docs say so.
4. **Decimal parameters are refused on Files** until DuckDB's binding of
   an exact decimal is written and tested.
5. **Query names are not shell-completed** (completion scripts are made
   without the app).
6. **No SQL to Read callers either** (§8). They can read the data with
   their own SQL; the publication's SQL is the person's work and stays in
   the desktop.

## Departures in batch 1 (model and record), and why

7. **Without a keyring nothing is written and nothing is pre-ticked**
   (§4). The earlier draft wrote the record anyway for the next review to
   start from; a record that does not verify could then be a forged one
   shown ticked. An anchored record is left untouched instead.
8. **Values are read in `tabletist-access::contract`**, not in core: the
   desktop, the library and the service refuse a value with the same
   words. It makes a `Bound` (text, integer, boolean, canonical decimal,
   date and timestamp text); the `Param` variants each driver sends come
   with batch 3, which binds them. Dates are checked by hand (years 1 to
   9999, real days), without a new dependency.
9. **The record's own `Level`** (Off, Published, Read) until batch 3
   gives `AgentAccess` its `Published`; what is held is `approvals::Held`
   (server, level, target, guards, limits, unanchored), which batch 2
   shows in the held bar. The record holds no `descriptions` until batch 5.
10. **Edits are fewer**: `Grant` (Keep, and a level, guard or limit set
    in the app, each with what the person saw), `Lower`, `Forget` (a
    connection deleted), `Server`, `Publish`, `Unpublish`, `Ask`. Rename
    and duplicate in the library are saves.
11. **The digest is of the bytes as written**, so no canonical form is
    needed; serde writes the record's maps sorted.
12. **Review corrections** (04): the write compares the whole anchor, not
    its generation (a stale writer could otherwise replace another's
    pending withdrawal); `Moved` leaves nothing in force; `placeholders`
    refuses a count above 100 (`$18446744073709551615`); a target refuses a
    path that is not UTF-8 rather than rewrite it, and names at most 64
    connections in all; the library is read no further than its bound;
    `Query::check_statement(dialect)` checks slots against the statement.

## Departures in batch 2 (desktop), and why

13. **A saved query opens in an SQL editor tab**, not an object tab: the
    tab's text is the draft's SQL, and a bar over the editor holds its
    name, where it stands (Draft, "Published · revision n", "Changed since
    publishing"), what Validate or the last save said, and its buttons
    (Save, Validate, Details…, Run…, Publish… or Review changes…,
    Duplicate…, Delete…, Unpublish). The editor, its keys and its runs
    stay exactly the ordinary editor's.
14. **Rename is in Details…** (name, title, description, parameters and,
    on `?` dialects, which parameter each placeholder takes): there is no
    separate Rename.
15. **⌘⇧S / Ctrl+Shift+S saves a linked tab and is Save as query
    elsewhere**; Omarchy has Ctrl+Alt+S. Run form ⌘⌥↩ / Ctrl+Alt+Enter,
    Publish ⌘⌥P / Ctrl+Alt+P, Review programmatic access ⌘⌥⇧A and
    `:review`.
16. **The library's session takes the editor's row limit and the editor's
    statement timeout** (Settings, 30 s where none is set), not a
    connection setting the app does not have. A preview takes the
    connection's limits for programs.
17. **The library's session does not ask for a password**, and is opened
    afresh for each run (none is kept). It opens as a program's session
    does (stored secrets read quietly); a connection whose password is
    asked each time is refused with words, until a later batch adds the
    prompt.
18. **Review changes is the publish review again**, not the publication
    beside the draft: the bar says "Changed since publishing", and the
    review shows what will be published.
19. **No quick-open kind yet**: the sidebar's Queries section lists a
    connection's queries (only where it has some), and opens them.
20. **The terminal look draws the native sheets**, and its Settings ›
    Agents rows have no review row: `:review` and the key open it there.
21. **The Agents tab lists publications** (name, revision, and "not
    offered" where the connection is Off for programs); the level is set
    in Connections, as before.
22. **What else is open:** no watcher of `queries.json` (a change on disk
    is found at the next save, as the conflict prompt); the backend's check
    that the draft is still the library's runs outside `queries.json.lock`
    (a save landing between the check and the record's write publishes the
    previewed draft, which the next bar shows as changed); a change of the
    administrator's rules can make a connection Off for programs without a
    held bar; the core's refusals (a taken name, a statement refused) show
    in English until they are given msgids.
23. **Review 05 corrections** (see the plan's batch 2 "As built"): a
    query runs, previews and publishes only on the tab's connection and
    the database it was saved for, never the connection's default in its
    place; the publish review and every held change are pinned as shown,
    and a change since asks for the review again rather than approve what
    was not shown; what a run says went wrong is the app's own words.
    Keep from the held-changes bar keeps the pin, which the bar names by
    connection and kind only; the review shows its target, guards and
    limits, and the approved target beside a new one.
24. **One effective source** (review 05's desktop findings): what the
    service is told, the publish review, its preview and its receipt all
    come from `App::programs` and `App::effective` (`src/app/programs.rs`):
    the least of the files, the administrator's rules and the verified
    record, with a held change kept at what the record approved. A receipt
    takes the level in force, never the record's alone.
25. **Pinned attachments.** A publication on a Files connection records the
    attachments its preview reached (`Publication.attached`, left out of
    the record when empty). It is offered only while each is still
    reached, and its session attaches those alone, never one added since.
26. **Keep in the bar** (replaces the bar half of 23): Keep in the
    held-changes bar keeps at once only what the bar says whole, the
    server switch or a level raised on a connection whose grant and
    target were approved before. A first grant, another target, fewer
    tables hidden or columns masked, or larger limits open the review,
    which shows the target, guards and limits, to be kept there.
27. **Withdrawn from the record.** The Agents tab lists the record's
    publications of the connection with an Unpublish each, so that a
    publication is reviewed and withdrawn even where its draft was
    removed or broken outside the app.
28. **The draft under the library's lock.** A publication's draft is
    compared, and the record written, while the backend holds
    `queries.json.lock`: no save comes between.
29. **Protocol as built.** `serve_cli_at(io, origin, revision)` takes the
    client's revision from the endpoint's `Reply.revision` (a relay that
    says none is revision 1); `serve_cli` stays, at revision 2. `Gateway`
    gains `offered` and `open_operation` as default methods (none offered,
    unavailable), so an older gateway compiles and offers nothing.
    `capabilities` on a Published name answers `Response::Offered`;
    `connections` adds `published` beside `connections` and
    `capabilities.queries` (left out where it does not apply). A request
    of revision 3 from a session below it is refused as unreadable before
    any call, and is not logged. The command line still sends no
    revision: batch 4 builds its front end.
30. **Rechecked at every await.** A run is checked against the policy
    after its turn, after its session opens, and after its read, whatever
    the read came to, so a publication withdrawn while it ran answers
    `unknown_query` or `query_changed` and none of its rows. The gateway
    ends a call waiting for its turn or running whose publication's
    offering changed in any way (`Policy::opens`), and a call is opened
    only for the offering it was asked under.
31. **Columns compared by the database's types.** A result's columns match
    the approved ones by name and order, and by kind where the database
    names the column's type; an expression with no declared type
    (SQLite's) is compared by name alone, since its kind follows the
    values read.
32. **Review 06 corrections.** The app parses no SQL to offer a
    publication: it checks the dialect, target, guards, attachments and
    limits, and the gateway checks each offered statement (its
    placeholders against its slots, no `EXPLAIN`, a read) on the
    backend's worker when the policy comes, once for each token's
    statement, leaving out any that fail. Each run checks it again with
    its values. A revision 3 session's discovery answer (connections,
    capabilities, a connection of published queries, the list, an
    inspection) whose line, each escape counted, would be longer than one
    message (1 MB) is refused whole, `too_large`. Status counts the
    connections that offer only published queries for a session of
    revision 3; an older session is told the count it was told before. A
    Files connection never attaches a connection that offers only its
    published queries, on any engine it attaches.
33. **Command line as built (batch 4).** The command line greets with
    revision 3 (`greet_telling`'s `revision`); the relay and MCP greet with
    none and stay Read-only sessions. `tabletist queries <connection>
    [query]` lists or inspects; `tabletist run` inspects, checks
    `--revision` and `--publication`, then runs that token, over two
    sessions of the app. A Read connection's entry says
    `capabilities.queries` only where it is true, so a Read connection
    that offers no publication is told exactly as before, and as MCP
    tells it. `connections` lists Published connections after the Read
    ones; its table gains an `access` column only where one is Published.
    clap's own words for a wrong `run` are replaced by the kind of mistake
    alone, since a word clap did not expect may be a value. Values from
    `--params-json` and stdin are read by `wire::read_values` (no key twice,
    scalars only, 100 values and 100 kB). The answer's identity: JSON
    `query`, the last JSON Lines line's `query`, a line under the table, a
    note on stderr beside CSV. Formats are tested by assertions on the
    built binary's output rather than golden files.
34. **Descriptions as built (batch 5).** The record's sharing entry
    (`approvals::Shared`) is one per connection, subject and audience, so
    programs and Ask are shared and unshared independently; it holds the
    approved words themselves (`Words`: text, and for guidance its title,
    database and `about`) beside their SHA-256, the target and the shape.
    A description is sent only where the file's words now equal the
    approved words, the target is the one now and the subject's database
    is the target's, so an edit anywhere, in the app or by hand, can only
    withdraw: never share. The file's unknown fields (a hand's `shared`)
    are read past, not refused. Unsharing lowers at once; sharing gives
    once written, as other approvals. Guidance has an `id` and a
    `database`, and the form takes `about` as `schema.table` or
    `schema.table.column`, one a line (departs from the example above).
    Shapes: a table binds all its columns' names and types in order, a
    column its own, a guidance each object it names. The gateway checks
    them again when it would send, against the catalog as it reads then
    (not the app's last read), with the hidden and masked rules of the
    person and the administrator: any masked column in a table, or a view
    reading one, keeps every description of that table and every guidance
    about it back. Only revision 3 sessions on Read connections are told:
    the gateway gives notes only for a connection served for reading, MCP
    and older commands get `describe` byte for byte as before, a
    Published-only name is refused `operations_only` and an Off one is
    unknown, for `describe` and `list_guidance` alike. Bounds: 256 KiB of
    descriptions a table, counted as JSON writes them (`descriptions_cut`), guidance
    reading at most 20 tables and giving 100 entries (`cut`). `search` is
    unchanged. An outside edit is read at the next start (or after a
    conflict); a file that does not read sends nothing and is never
    written over. Not detectable: a table dropped and made again with the
    same name and the same shape (no engine-neutral identity). Ask is
    recorded and shown as an audience; nothing is sent to Ask until
    batch 6.
35. **Review 09 corrections (descriptions).**
    - What programs are told is read again after the wait.
      `Gateway::notes(listed)` reads the notes and the connection's entry
      under one lock, and gives none unless the entry is still served
      exactly. Each policy is a value of its own. An answer that read
      descriptions tells them only if the same value
      (`Arc::ptr_eq`) is served once it is read.
    - When the value changed, the answer is read again, at most twice in
      all. If it changed both times, a table is described without them,
      and guidance or a search of descriptions is refused `busy`.
    - A mask or hidden table added while a call waited is refused by the
      existing check, `connection_unavailable`.
    - Descriptions are bounded in bytes as JSON writes them, escapes
      included: 256 KiB a table. A described table that would not fit one
      message (1 MB) is told without them, with `descriptions_cut`.
    - The share form is checked on Save against a form built anew: the
      file's words (title, database and objects included), the target,
      the shape, the level and the standing. Where any differs, it takes
      them and says so, keeps the boxes as ticked, and shares nothing
      until Save is pressed again over them. A table read again does the
      same at once. The form names the columns its words are bound to.
    - `tabletist search <connection> <text> --descriptions`
      (`search::Asked.descriptions`, left out of the line when false,
      revision 3; a session below it is refused) looks in the shared
      descriptions of a Read connection instead of names, keeping
      `--schema`, `--type` and `--limit`.
    - The tables read are the first 20 described ones in the schemas
      looked in that are not hidden, in the order they were shared,
      whatever is looked for. Each is read and given its descriptions
      exactly as `describe` gives them now (shape, masks, masking tables
      and views). So `truncated` depends on how many are shared and on
      `--limit`, never on words that may not be told.
    - A withheld description is not looked in, and changes nothing of
      the answer.
    - Guidance is not searched: a guidance match would name no table or
      column, and `--guidance` lists it whole (at most 100).
    - Matches carry names, never the words.

36. **Batch 6 (Ask, the skill, onboarding).**
    - The switch is the record's `ask` and `Edit::Ask`, an approval apart
      from the assistant's own switch: off takes effect at once, on once
      it is written (the target it holds: departure 37). It is a checkbox in the classic "What is sent?"
      popover, and `n` on Omarchy's card (`Command::AskNotes`,
      `When::SentCard`). Nothing is drawn on the design canvas in this
      run: no external actions.
    - The words go as JSON (where: departure 37). This departs from
      `name: title. description. Parameters: …`. JSON keeps every word
      inside a string, so no word can close the block. A publication
      gives the typed contract `tabletist queries` gives (name, type,
      description, nullable, choices), with its name, title and
      description. Its token, revision, columns and SQL never go.
    - Publications are the ones in force for programs on the connection
      (`App::operations_on` over its effective agentable: dialect,
      target, guards, attachments), whatever its level for programs: the
      switch is Ask's approval. They match where a word of three or more
      letters or digits, folded, is in both the request and the name or
      title. An underscore parts a name. The script's words do not count.
    - Budgets: departure 37.
    - The catalog checks are the gateway's (`notes_may_be_told`,
      `same_shape`), run on the session against its describe of the
      request's tables, with the hidden and masked rules of the person
      and the administrator. A guidance goes only where every object it
      is about is one of those tables and holds.
    - Checked again before the provider call. After the catalog and the
      key are read, the session asks the window
      (`AssistantEvent::Sending`, answered `AssistantCommand::Send`). The
      window compares the `Allowed` the request was worked out under
      with one it works out now (what it holds: departure 37). A difference, or no
      field waiting, answers no: `AskFailure::Changed` (log code
      `changed`), and nothing is sent. A Cancel while it waits sends
      nothing. A shape changed after the session's describe for the
      request is not seen; that describe is the check.
    - "What is sent?" is worked out by the same `prepared` as the
      request, byte for byte. Where one shows, each frame compares its
      `Allowed` with now, and asks the session again; where nothing may
      go now, it closes.
    - A saved query's editor (`SqlTab::query`) sends no script and picks
      no table by it, and "What is sent?" says "The saved query's SQL ·
      never". Before, Ask sent the editor's text whatever it held.
    - The log's row counts the items that went (`params.knowledge`) and
      holds none of their words. `Debug` of a job, a `Sent`, an item and
      `Allowed` prints none either.
    - The agent instructions (Copy agent instructions, and the website's
      quote of them) gain `queries` and
      `run <connection> <query> --publication <token> --params-stdin`.
      Settings › Agents takes as its example the first saved connection
      open to programs, Published or Read. Where that one is Published,
      it shows `connections`, `queries`, `queries <query>` and
      `run … --params-stdin`.
37. **Review of batch 6 (Ask).**
    - Where the notes go. The instruction on them
      (`knowledge::INSTRUCTIONS`, fixed text) is a third system block
      after the cached schema, uncached. The notes themselves are the
      first text block of the person's message, between `<notes>` and
      `</notes>`, and the request the second, as it would go alone. A
      `<` in them is written `\u003c`, so no word can end the block.
      Where none go, the body is byte for byte what it was: two system
      blocks and the message one string.
    - Budgets, counted as the block goes. Each text (a description, a
      guidance's title and words, a published query's title, description
      and each parameter's description) is cut to 499 characters and
      "…". A name, a type and a choice are never cut: a contract cut
      short is another. An item longer than 2,000 characters as JSON
      writes it (`MAX_ITEM_JSON`, escapes included) is left out whole.
      The instructions and the whole block as it goes, ends and commas
      included, come to 8,000 characters at most (`MAX_CHARS`). An item
      that would pass it is left out whole, and later ones that still
      fit go. `Sent::knowledge_left` names each left out, and "What is
      sent?" lists them ("Left out, too long to send: …"). A published
      query is listed with its parameters' names and types.
    - The switch holds the target it was turned on for
      (`Record::ask: connection → Target`; `Edit::Ask { target }`, `None`
      for off). It reads on only where the window reaches that target,
      so an edit of the saved connection to reach another, its id kept,
      leaves it off there until it is approved again.
    - What the window reaches (`App::workspace_target`) is its
      connection's target, with the session's own spec (a database
      switched to since), way in, and attachments as the session
      attached them. Ask's words go only where that is the saved
      connection's target as it is now (`ask_target`). A window on
      another database of the server, or on a host edited since it
      connected, sends none of them, and the switch is not offered
      there.
    - `Allowed` adds where the request goes (the provider's address,
      the model, where the key is read; never the key), the window's
      session, what it reaches, and the saved query the editor holds (by
      id). The window answers no where any differs. The job is made of
      the `Allowed` it is checked against, so the two never differ.
    - A publication goes for Ask where it is in force on that target
      (`operations_on`: published and not withdrawn, dialect, target,
      guards, attachments), whatever programs may do of the connection,
      Off included. A record not verified gives nothing.
    - "What is sent?" is asked for again when the model changes while it
      shows, so it never shows a body for another model. Before, it kept
      the one it was asked for.
38. **Batch 7 (docs, end to end).**
    - Docs: a new page, `saved-queries.md` (in the sidebar after the SQL
      editor), and `agents.md` (access levels, the approval record, Review
      programmatic access, after upgrading, without a keyring, what it
      protects against), `command-line.md` (Published queries: `queries`,
      `run`, the three ways to give values, pinning, the refusals, exit
      codes), `connections-file.md`, `files-and-command-line.md`,
      `administrator-policy.md`, `sql-editor.md` (Ask's descriptions and
      published queries), `keyboard-shortcuts.md` (both looks) and the
      README. The command lines and the shape of the answers quoted are
      what the program printed over the test fixture; the titles are the
      docs' own.
    - The docs' SQLite example rounds the sum: unrounded, SQLite answers
      `170.92000000000002` (as the gate above expects, a float). The
      command line page says a decimal comes back as the database gives
      it.
    - `run --help` says how to pin what was read (the publication token
      `queries` gave), that a `--param` value is text read as its
      parameter's type, that JSON gives each value its type and `null`
      only there, and that a decimal is a JSON string: `--param d=null` is
      the text `null`, which a decimal refuses. `connections --help` says
      it lists access as well as limits.
    - Tests added: the administrator's `access_max = "published"` lowers
      Read and leaves Published and Off (`managed.rs`); the Bookshop
      example on every engine (`tabletist-db/tests/agent.rs`,
      `a_published_query_binds_its_typed_values`: the three months, a
      `decimal` and a `timestamp` value found as the database holds them,
      and `O'Brien; --` finding nothing), which CI's PostgreSQL, MySQL and
      MariaDB jobs run (`--test agent`); the measurement gains `queries`
      and two `run`s. `customer_orders` and `orders_over`, named above,
      were not written as such: the integer, null and decimal values they
      stood for are in `tabletist-access/tests/published.rs` (SQLite) and
      this scenario.
    - The interrupt test (`tests/cli.rs`) no longer sleeps 800 ms for the
      run to start: it waits for the inspect's call to end and for a
      second command-line session to have a call counted as it came and
      not yet ended (`last_call_at` set, `calls` 0), which is the run in
      flight at the service.
    - Found by the by-eye look and fixed: the sidebar's Queries section
      was an `egui::Panel::bottom` made on the workspace's whole area, so
      it stood as a strip across the bottom of the window under the
      editor's status line, in every look. It is now the sidebar's own
      (`sidebar::Around::queries`), a strip under the tree and over the
      footer, as tall as its rows and at most a third of the sidebar,
      scrolling past that; a row is one line cut with "…" to the
      sidebar's width, its whole text its accessible name
      (`ui::queries_tests::the_queries_section_lies_in_the_sidebar_under_the_tree`).
    - Found by the full checks and fixed: `tests/engines.rs` (no code
      compares an engine) read seven test lines that pass a dialect inside
      `matches!` as comparisons; they bind the dialect to a local first.
      A doc comment of `describe_noted` linked the private `noted`, which
      `cargo doc` with warnings denied refuses.
    - As built and kept: in `connections --format json` a Published entry
      has `timeout_ms` where a Read entry has `timeout_s` (the shapes this
      spec gives for each); both have `limits.timeout_seconds`, which the
      docs name as the one to read.
    - Not done in this run: no design boards (the run's brief forbids
      external design work), so the canvas does not show the library, the
      publish review, the access review or Ask's notes; no website
      picture (no page shows the library).

39. Batch 7's review (as built):
    - The details form had no control to name one parameter from two
      placeholders: a test truncated the form's list by hand, and a
      placeholder pointed at another left a parameter unused, which the
      contract refuses. Each parameter is now a card with its Name,
      Type (the app's own menu), Nullable, Description and its choices
      as the library holds them; **Remove** is offered on a parameter
      no placeholder names, **Add parameter** adds one, and on `?`
      engines each placeholder has a menu of the parameters, shown even
      where there is one parameter, so a merged query splits again. A
      save leaving a parameter unused is refused by the form, naming
      it, before anything is sent; the contract is unchanged. A row
      keeps its choices itself, so a rename no longer drops them (they
      were looked up by the old name). Where a statement gets a
      placeholder more or fewer, `desk::refit` keeps what each
      placeholder named, gives an added one a parameter of its own and
      leaves one no longer named shown unused. On `$n` the form says
      which parameter each number is.
    - Details' save set the tab's link before the save answered: a
      refused or conflicting save left a phantom edit. The link is now
      set by the save's success only (`Pending::Details`, carrying the
      form's draft): a refusal is said in the form, which stays open to
      send again; a conflict offers the form's draft as mine.
    - The publish review shows everything a program or Ask is given:
      each parameter's description and every choice, quoted as JSON
      quotes them, which parameter each placeholder takes (`$n →` on
      PostgreSQL), and the result's columns with their kinds once
      previewed. Ask sends the parameters' descriptions and choices
      too, which the SQL editor page now says. The details, run and
      publish forms scroll their body within the window, their buttons
      and problem outside it; the access review's connection name wraps
      beside Keep, and its rows scroll within the window less what
      stands around them.
    - The database round trips name each engine's SQL in one match on
      the dialect, without a wildcard or `matches!`; the decimal,
      timestamp and text reads used `?` on PostgreSQL too, which CI's
      PostgreSQL job would have refused. They now also hold an exact
      decimal, a date and a timestamp the server reads as such, null,
      the largest and smallest integers and text that would be SQL.
    - The binding, as built and documented: PostgreSQL is sent each
      value as text, read as the type the statement gives the
      placeholder; MySQL, MariaDB and SQLite as text but an integer or a
      boolean; DuckDB a date and a timestamp as its types (a decimal
      refused); BigQuery `DATE`, `DATETIME`, `BIGNUMERIC`. Each value is
      checked in its type's one form before.
    - The user pages no longer claim test coverage, say that a run is
      a query job on BigQuery (no transaction), and that a query saved
      for another database of the server is not run, nor run on the
      connection's own database in its place.

40. Batch 7's second review (as built):
    - A statement that lost every placeholder left its parameters unused
      with no Remove (it was offered only while a placeholder could be
      remapped), and the form refused the save: stuck. Remove is now
      offered on any parameter no placeholder names, on every engine;
      Add parameter still needs a placeholder to point at it
      (`a_statement_that_lost_every_placeholder_saves_once_its_parameters_are_removed`:
      the SQL edited, Save, both removed, saved, opened, validated and
      run without a value). The refusal and the card's note are
      gettext strings, checked in Russian
      (`an_unused_parameter_is_named_in_the_windows_language`).
    - Adding and removing a parameter were done by the view on the
      form. They are now `Action::AddQueryParam` and
      `Action::RemoveQueryParam`, applied by the app only while the
      details form is open; typing, the type and slot menus and
      Nullable stay in-place widget edits.
    - The review put which parameter each placeholder takes under
      **Programs will see:**, which programs and Ask are never told
      (`QueryInfo` has no slots). It now stands beside the SQL, "Which
      parameter each placeholder takes, for you to check:"; **Programs
      will see:** holds what `QueryInfo` gives, and a line says Ask is
      given the same but the columns. The pages say the same
      (`the_placeholder_mapping_stands_beside_the_sql_not_under_what_programs_see`).
41. PR #500 review, round A (grants, target identity, durability):
    - `tabletist run --revision N` alone is refused `invalid_arguments`
      (exit 2) before anything is read or asked; `--revision` is taken
      only beside `--publication`. Revision counters live in the
      approvals file, which a lost or restored record counts again from
      an older number, so a number could name another publication with
      other SQL. The token is the pin; a run with no pin still takes
      what `inspect` names in force
      (`a_revision_pins_a_run_only_beside_its_publication_token`,
      `a_pin_that_is_not_the_publication_in_force_runs_nothing`).
    - A SQLite file named by a relative path has no target
      (`TargetError::Relative`): never approved, and a grant made before
      is held. The review says to give its full path.
    - A save that lowers the level and a limit together keeps both
      lowered, and each lower limit is taken even where the other is
      raised and held.
    - The review shows the whole SSH route: user, host, port, how it
      signs in (a key file by its path) and where its secret comes from.
    - Sharing a description and Ask refuse a target with an attachment
      no saved connection backs, and sharing refuses while the tab
      reached the connection as it was before a change (its shapes are
      of the old target). Publish compares the attachments programs
      reach, the query's place and the dialect's guards again.
    - A read that leaves the anchor unknown stops automatic rereads
      until the next approval; a withdrawal a lasting write carried is
      not laid over that write again. A flush waits for library,
      description and approval commands still running, and quitting
      sends what approvals waited behind them.

## As built: coverage of the gates

Each gate of "Testing (gates)", and where it is held:

| Gate | Held by | Not covered |
|---|---|---|
| Permission matrix | `tabletist-access/tests/published.rs` (`each_level_answers_each_session_as_the_matrix_says`, crafted lines), `tests/cli.rs` (`published`), `managed.rs` (ceiling at each level), the gateway's Files attachment tests | |
| Published never passes a Read check | `tabletist-access` (the level's tests), `src/app/programs.rs` | |
| Approval | `approvals/tests.rs` (a first start, without a keyring, the anchor naming another record, a withdrawal whatever step fails, an old record put back, another writer first), `approvals/standing/tests.rs`, `src/ui/access_review_tests.rs`, `src/app.rs` | The native keyring itself: its test is `#[ignore]`d, run by hand on a desktop |
| Binding | `approvals/tests.rs` (`another_target_holds_every_grant`, `less_hidden_or_masked_holds_and_more_does_not`), `approvals/standing/tests.rs` (`another_target_and_higher_limits_are_held`), the target's own tests in `connections/target`, `columns_that_changed_pause_the_query` | |
| Revocation | `backend::agents::operation_tests` (ten changes against a waiting and a running call), `published.rs` (withdrawn while it ran) | |
| Values | `tabletist-access/src/contract/tests.rs` (bounds, decimals, dates, zones, duplicate keys, choices, sizes), `tabletist-db` placeholder tests; the driver round trips of `tabletist-db/tests/agent.rs` (`a_published_query_binds_its_typed_values`: the month in both places, an exact decimal, a date and a timestamp the server reads as such, null, the largest and smallest integers, quotes and a statement in text, nothing written), on SQLite, MariaDB and, where their servers are up, PostgreSQL and MySQL | These are the drivers' binding, not a publication run end to end against a server: that runs only over SQLite (`tests/cli.rs`, `tabletist-access/tests/published.rs`). BigQuery's and DuckDB's typed binding is not run against them; Files refuses decimals |
| Repeated parameters | `src/ui/queries_tests.rs` (`a_parameter_named_by_two_placeholders_is_made_split_and_merged_with_the_forms_controls`: made, split, merged, run, published and duplicated through AccessKit; `a_placeholder_added_to_a_repeated_parameter_keeps_the_mapping`), `queries/desk.rs` (`a_parameter_is_added_and_only_an_unused_one_removed`, `a_statement_whose_placeholders_changed_keeps_what_each_named`), `check_contract`'s unused refusal | |
| Full preview | `src/ui/queries_tests.rs` (`the_publish_review_shows_every_description_choice_placeholder_and_column`, words changed elsewhere after a preview; `a_form_of_many_parameters_keeps_its_buttons_in_a_small_window`), `src/ui/access_review_tests.rs` (`a_long_name_wraps_and_the_buttons_stay_in_a_small_window`) | |
| Disclosure | `published.rs` (`nothing_a_caller_is_told_holds_the_statement_or_a_value`, a database's words), `tests/cli.rs`, the history's line test, the publish review's AS test | |
| Descriptions and Ask | `tabletist-access/tests/notes.rs`, `src/ui/notes_tests.rs`, `src/ui/ask_notes_tests.rs`, `backend::ask`, `assistant::knowledge` | |
| The real command line | `tests/cli.rs` over the Bookshop: the three example commands, pins, refusals, Ctrl+C at the database | |
| The desktop | headless AccessKit tests in both looks (library, run form, publish, review, Ask; a details save that fails, `a_details_save_that_fails_leaves_the_tab_as_it_was`) | No real window here (no display): the screens were rendered headless and looked at by eye only |
