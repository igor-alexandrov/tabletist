# Phase 3: changes programs propose and a person approves

A program that may read a connection can ask for a change to it. It sends
the change as structured JSON (rows by key) or as one SQL statement of its
own (`INSERT … VALUES`, `UPDATE … WHERE`, `DELETE … WHERE`) with bound
values. Tabletist checks it, reads what it would touch through a bounded
read-only preview, and holds it as a **proposal**. Nothing is written. The
person sees it in the desktop, exactly: where, which rows, every value
before and after, the SQL as sent and the statements that will run. One
explicit approval writes it once, in one transaction, and only while the
database still holds exactly the rows the person saw. Anything else (a row
changed, a matching row added, the table altered, the grant withdrawn, the
proposal expired) writes nothing and says so.

The plan that carries it out is
`docs/superpowers/plans/2026-12-22-proposed-changes.md`. The phases before
it are `2026-12-19-universal-read-access-design.md` (Phase 1, #491),
`2026-12-20-cli-first-access-design.md` (Phase 1.5, #495) and
`2026-12-21-published-queries-design.md` (Phase 2, #500). The 2026-10-13
MCP plan's approved writes are history only: nothing here follows them.

```
tabletist propose "Bookshop · staging" --json-stdin <<'JSON'
{"reason":"Customer asked us to remove the old phone number",
 "changes":[{"operation":"update","schema":"public","table":"orders",
             "key":{"id":12},"set":{"phone":null}}]}
JSON

tabletist propose "Bookshop · staging" --sql-stdin --reason "Drop phones of old orders" \
    --params '["2026-01-01", 3]' <<'SQL'
UPDATE orders SET phone = NULL WHERE placed_at < $1 AND customer_id = $2
SQL

tabletist proposal prop_7q2m… --format json
tabletist proposal prop_7q2m… --wait 300 --format json
tabletist proposal prop_7q2m… --withdraw
```

## What exists (read from the code at 750e4e59, 2026-12-22)

- **Levels.** `connections::AgentAccess { Off, Published, Read }`
  (`connections.rs`), stored in `connections.toml` version 13. Every
  decision matches all three (`tests/agent_access.rs`). The administrator's
  `access_max` (`managed.rs`) lowers it; `Rule::read_only` and
  `Managed::forces_read_only` can make a connection read-only, never
  writable.
- **Approvals.** `approvals.json` (`approvals.rs`, `Record` version 1,
  `deny_unknown_fields`), anchored in the OS keyring (`approvals/store.rs`):
  generation and SHA-256 of the bytes, written under `approvals.lock` in
  four steps. `in_force` gives the least of the files, the administrator and
  the verified record; `Held { Server, Level, Target, Guards, Limits,
  Unanchored }` is what the held-changes bar and Review programmatic access
  show. `connections::target::Target` destructures `ConnectSpec` with every
  field named. Without a keyring, what the person keeps lasts the session.
- **Access service.** `tabletist-access` (`service.rs`, `operations.rs`,
  `published.rs`, `wire.rs` at `REVISION = 3`, `refusal.rs`, `log.rs`
  schema 1, `contract.rs`): strict request lines (duplicate keys refused at
  any depth, `deny_unknown_fields` on revision 3 requests), the log of calls
  as the only place a caller's statement and values are kept, a database's
  error told by its code only. `Gateway` lists `Listed` connections, opens
  read-only `Session`s, offers publications (`offered`,
  `open_operation`), and `set_policy` ends calls whose grant changed.
  `tabletist-access` has no write method anywhere.
- **Values.** `contract.rs` reads typed values (`text`, `integer`,
  `decimal` as a JSON string, `boolean`, `date`, `timestamp` without zone)
  into `Bound`; `agent::Param` sends them apart from the statement on every
  driver; `agent::placeholders` and `check_read` (sqlparser 0.63 and the
  app's own tokenizer, on a 64 MB stack) count and check placeholders.
- **Writes the person makes.** `tabletist_db::ChangeSet { object, inserts,
  rows, deletes }` (`write.rs`) is one table's save in one transaction:
  PostgreSQL (`pg/write.rs`) and MySQL (`mysql/write.rs`) lock each row
  `FOR UPDATE` and compare the changed cells with what the page loaded;
  SQLite (`sqlite/write.rs`) takes `BEGIN IMMEDIATE`. A delete can carry
  `expected` values (`RowDelete::expected`). `WriteOutcome` distinguishes
  `Written`, `Conflicts`, `Changed` and failures; `Written.inserted` is
  `None` where a trigger, rule or cascading key could have changed a row.
  MySQL asks the table's engine and holds the table with `SELECT 1 … LIMIT
  0 FOR UPDATE` before an insert. `review::of(dialect, &ChangeSet, …)`
  builds the Review SQL the save confirmation shows. The conflict prompt
  offers Keep mine / Take theirs on a cell conflict.
- **Bookshop fixtures** (`crates/tabletist-db/fixtures/bookshop/*.sql`):
  `orders (id, customer_id, email, phone, placed_at, total)` has no
  `status` column; `order_items.order_id` references `orders` `ON DELETE
  CASCADE` on all three engines; `book_covers` has triggers on PostgreSQL
  and SQLite; PostgreSQL has a partitioned `stock_moves`. The examples
  below use these, not the brief's `status`.

## Decisions

### 1. Words

- A **proposal** is a change a program asked for, as Tabletist checked and
  previewed it. It is immutable: nothing a program, the files or the
  person does edits it. A different change is a new proposal.
- Its **plan** (`ChangePlan`, §5) is the typed, complete description of
  what would be written and of every condition under which it may be: the
  only thing ever executed, the only thing the desktop shows, and what an
  approval names by its **digest** (SHA-256 of the plan's canonical JSON).
- **Approve and save** is the person's one action that writes it. There is
  no other: no approval request, flag, rule, setting, MCP tool or API.
- A **proposal grant** is the person's opt-in, per connection, that lets
  programs submit proposals there. It lets them queue requests; it never
  lets anything be written.

### 2. The proposal grant and who may propose

A new flag beside the level, not a fourth level: proposing is not "more
than Read" on the same axis (a program that may propose still reads
exactly what Read gives), and keeping `AgentAccess` at three variants keeps
every existing decision unchanged.

```toml
[connections.agents]
access = "read"
propose = true          # new; absent means false
```

- **Default off, everywhere.** A file without `propose` (every file
  written before this version) proposes nothing. `connections.toml` gains
  version 14 only when a connection holds `propose = true`, so a person
  who never turns it on can still open the file with Phase 2's app; a file
  that holds it is refused by an older app, as every newer version is.
- **Effective** only where all of these hold, each decided by an
  exhaustive `match` (no `==`, `matches!` or `_` on `AgentAccess`,
  `Driver`, `Dialect` or `Environment`):

| Condition | Refused with |
|---|---|
| effective level is `Read` (Off and Published refuse; Read never implies propose) | `unknown_connection` for Off, `operations_only` for Published, `proposals_off` for Read without the grant |
| `propose = true` in the files **and** in the verified record (§3) for the same target and guards | `proposals_off` |
| the administrator allows it: no matching rule says `proposals = false`, and no rule's `access_max` is below `read` | `proposals_off` |
| the connection is writable: `SavedConnection::read_only()` false and `Managed::forces_read_only` false | `proposals_off` |
| environment `Local`, `Dev` or `Staging`. `Production` refuses; `None` (no environment set) refuses too: an unlabelled connection may be anything | `proposals_off` |
| driver `Postgres`, `MySql` (MySQL and MariaDB) or `Sqlite`. `DuckDb` (Files), `BigQuery`, `Redis` refuse | `not_supported` |
| not reached as a Files attachment: a proposal names its own connection, never one through another | `not_supported` |

- **Administrator** (`managed.toml`, per rule): `proposals = false`
  forbids proposals on what the rule matches; `proposal_rows_max = N`
  (1..=1000) lowers the most rows one proposal may touch;
  `proposal_pending_max = N` (1..=100) lowers the queue. An older app
  meets an unknown key, treats the policy as unreadable and fails closed,
  as `access_max = "published"` did.
- **The person's limits** for a connection's proposals (Settings ›
  Agents, the connection's row), recorded with the grant: rows a proposal
  may touch (default 100, at most 1000), proposals pending at once
  (default 10, at most 100; 100 across the app), and how long one waits
  (default 15 minutes, 1 to 60). What is in force is the least of the
  person's, the administrator's and the record's.
- **MCP** never proposes and lists nothing new; its answers stay byte for
  byte. The relay and any session below revision 4 cannot send the new
  requests (they do not parse there).

### 3. Trust: the grant is an approval, and upgrades grant nothing

The grant is part of the approval record, so a program that can write
`connections.toml` cannot turn it on.

- `approvals::Granted` gains `propose: Option<ProposeGrant>`:

```rust
pub struct ProposeGrant {
    pub rows: u32,            // most rows one proposal touches
    pub pending: u32,         // most pending at once on this connection
    pub expiry_s: u32,        // how long one waits
}
```

  It is approved with the connection's `target` and `guards` already in
  `Granted`: a changed target or loosened guards hold the grant with the
  level, as Phase 2 holds every grant (`Held::Target`, `Held::Guards`).
- **Record version.** A record holding any `propose` is written as
  `version: 2`; one holding none stays `version: 1`, byte for byte as
  Phase 2 writes it. Phase 2's app refuses version 2 (`Newer`), treats the
  record as unverified and holds everything: it fails closed and never
  reads a grant it does not understand. This version reads both.
- **Held.** `Held` gains `Propose`: the files ask for `propose = true`
  where the record does not grant it, or ask for larger limits than
  approved. The held-changes bar never keeps a proposal grant in place:
  Keep opens Review programmatic access, which shows the grant, its
  limits, the target and guards, and keeps it there (as a first grant
  does, Phase 2 departure 26).
- **Upgrade.** Phase 2 records hold no `propose`; connection files hold
  no `propose`. After upgrading nothing proposes. Turning it on is a
  desktop action (the connection's Agents row, "Programs may propose
  changes"), which writes the record through the anchored sequence.
- **Without a keyring** the grant is kept for the session only, as every
  approval is. Pending proposals live in memory (§8), so a session-only
  grant changes nothing about what survives a restart.
- **Lowering** (grant off in the app or in the files, the level lowered,
  the target changed, guards loosened, the connection made read-only or
  production, the administrator's rule, the server switched off, the
  connection deleted) is in force at once, in memory, before the record is
  written: every pending proposal of the connection becomes `revoked`, and
  an executing one is decided by §9's boundary.

### 4. What may be proposed

One proposal changes one table of one connection, in one transaction.

**Structured (`--json-stdin` with `changes`)**:

```json
{"reason": "…",
 "changes": [
   {"operation": "update", "schema": "public", "table": "orders",
    "key": {"id": 12}, "set": {"phone": null, "email": "a@example.com"}},
   {"operation": "delete", "schema": "public", "table": "orders", "key": {"id": 11}},
   {"operation": "insert", "schema": "public", "table": "customers",
    "values": {"id": 900, "name": "Ada", "email": "ada@example.com"}}]}
```

- `schema` is optional and names the schema exactly; without it the table
  is looked up in the connection's home schema (`Schemas::home`). `table`
  is a name, never parsed for dots. Every change names the same table,
  or the proposal is refused (`not_supported`: one table per proposal).
- `key` names exactly the columns of the table's primary key; a table
  without one is refused. `set` and `values` name columns as the catalog
  spells them (no case folding, as `write::spelled_otherwise`).
- Values are JSON scalars read by the **column's** type through
  `contract`'s readers: integer columns take a JSON integer, decimal
  columns a JSON string (a number may have lost digits), dates and
  timestamps strings in the contract's one form, booleans `true`/`false`,
  text a string without NUL, `null` where the column is nullable. Types
  the contract does not read (arrays, JSON, bytes, intervals, enums,
  geometry, …) refuse the proposal (`not_supported`, naming the column).
- At most 100 changes, one per key (an update and a delete of one key, or
  two of either, refuse), 100 columns a row, 100 kB of values in all.

**SQL (`--sql-stdin`, or `--json-stdin` with `sql` and `params`)**: one
statement in the connection's dialect, with the dialect's own placeholders
(`$n` on PostgreSQL, `?` elsewhere) and values in a JSON array. The
accepted subset, parsed with sqlparser's dialect and then checked
positively (what is not listed is refused, `not_allowed`, naming it):

| | Accepted | Refused (examples) |
|---|---|---|
| Statement | exactly one `INSERT`, `UPDATE` or `DELETE`; a trailing `;` | two statements, `BEGIN`, `COMMIT`, `SET`, DDL, `MERGE`, `REPLACE`, `CALL`, `COPY`, `LOAD`, `PRAGMA`, `TRUNCATE`, `EXPLAIN`, a `WITH` |
| Target | one table, by `name` or `schema.name`, resolved exactly once (§6) | alias, `ONLY`, a view, `LOW_PRIORITY`, `IGNORE`, `OR REPLACE`, an index hint, a partition clause |
| `INSERT` | `INSERT INTO t (c1, …) VALUES (v, …)[, (v, …)]…`, the column list naming every primary key column | no column list, `DEFAULT`, `SELECT` source, `ON CONFLICT`, `ON DUPLICATE KEY`, `RETURNING`, `OVERRIDING`, `SET` form |
| `UPDATE` | `UPDATE t SET c = v[, …] WHERE p` | no `WHERE`, `FROM`, joins, `ORDER BY`, `LIMIT`, `RETURNING`, a key column set, a column set twice, `c = c + 1` or any expression |
| `DELETE` | `DELETE FROM t WHERE p` | no `WHERE`, `USING`, joins, `ORDER BY`, `LIMIT`, `RETURNING` |
| `v` (a value) | a placeholder, a string, integer or decimal literal, `TRUE`, `FALSE`, `NULL`; on PostgreSQL `$n::T` and on MySQL and MariaDB `CAST(? AS T)` where `T` is one of the contract's types (`text`, `integer`, `bigint`, `numeric(p,s)`/`DECIMAL(p,s)`, `boolean`, `date`, `timestamp`) | a function call, a subquery, an operator, a column, a variable, `CURRENT_TIMESTAMP`, a named placeholder |
| `p` (a predicate) | `AND`, `OR`, `NOT`, parentheses, over comparisons of one column of the table with one value: `=`, `<>`, `!=`, `<`, `<=`, `>`, `>=`, `IS [NOT] NULL`, `[NOT] IN (v, …)` (at most 100), `[NOT] BETWEEN v AND v`, `[NOT] LIKE v` | a comparison of two columns or two values (`1 = 1`), a function, a subquery, `EXISTS`, a cast of a column, `COLLATE`, `ESCAPE`, a row value, a predicate that names no column |

- **Comments** are refused (`not_allowed`): what the person reads is what
  runs, and a comment can say anything. String literals may hold any text;
  the desktop shows control and bidirectional characters escaped.
- **Placeholders** are counted with `agent::placeholders`; each must stand
  where a column decides its type (a `SET` value, an `INSERT` value, the
  value side of a comparison), so every value is read by its column's
  type, as structured values are. A placeholder whose column cannot be
  told refuses (`invalid_params`). Values are bound, never written into a
  statement: the statements that run are built from the parsed tree with
  the dialect's own quoting of names and parameters for values
  (`Dialect::update_row`, `insert_row`, `delete_row` and a new
  `Dialect::predicate`).
- **No regular expressions** decide anything: the parse tree does, and
  the app's tokenizer (`sql::TokenKind`, as `check_read`) is a second
  reading that refuses what sqlparser and it read differently.
- Bounds: 20 kB of SQL, 100 placeholders, 100 rows of `VALUES`, 100 kB of
  values.

### 5. The plan

Both inputs compile to one type in `tabletist-db` (`proposal.rs`, new).
Nothing in it is a statement's text to be run; statements are built from
it at execution, by the same builders that built the preview's Review SQL.

```rust
pub struct ChangePlan {
    pub dialect: Dialect,
    pub table: Pinned,              // §6: identity and fingerprint
    pub source: Source,             // what the program sent, for the person
    pub changes: Changes,           // what will be written
    pub preconditions: Vec<Precondition>,
    pub effects: Vec<Effect>,       // §7: what else happens, each shown
    pub limits: PlanLimits,         // rows, timeouts
}

pub enum Source {
    Structured,                                     // the JSON is shown as rows
    Sql { text: String, bindings: Vec<Binding> },   // exact text and each value with its column and type
}

pub enum Changes {
    Update { set: Vec<(Column, Bound)>, rows: Vec<Before> },
    Delete { rows: Vec<Before> },
    Insert { rows: Vec<Vec<(Column, Bound)>> },
    Mixed  { updates: Vec<(Before, Vec<(Column, Bound)>)>, deletes: Vec<Before>,
             inserts: Vec<Vec<(Column, Bound)>> },  // structured only
}

pub struct Before {
    pub key: Vec<(String, Value)>,  // the primary key
    pub row: Vec<Value>,            // every column of the table, in catalog order
}

pub enum Precondition {
    /// Under the lock, this predicate (or these keys) matches exactly
    /// these rows, each holding exactly `Before::row`.
    Matches { predicate: Predicate, rows: usize },
    /// No row has any of these keys.
    Absent { keys: Vec<Vec<(String, Value)>> },
}
```

- `Predicate` is the parsed predicate as a tree of columns, operators and
  `Bound` values (structured changes: `key IN (…)`), rendered per dialect
  with bound parameters.
- **Immutable and canonical.** A plan is built once, at submission, and
  kept as an `Arc<ChangePlan>`; its canonical JSON (fields in declaration
  order, rows sorted by key, values in `Value`'s tagged form, floats by
  bits) is hashed with SHA-256 into its digest. `Debug` prints counts, not
  values.
- **Deterministic preimage.** `Before::row` is every column of the table,
  read by the same driver code (`run_agent_read`'s value decoding) at
  preview and at execution, compared with `write::same` (floats by bits).
  Equal counts prove nothing; every row is compared whole, keyed by its
  primary key, in key order. A column whose value the driver reads
  truncated or lossy refuses the proposal (`not_supported`), and a row
  over 64 kB of values, or a preview over 4 MB, refuses it
  (`too_large`).
- **Desktop view of the plan**: the original (`Source`), the rows before
  and after (`Changes` with `Before`), the statements that will run
  (`review::of` over the `ChangeSet` the plan makes, plus the lock and the
  checks, §9), each `Effect`, and each `Precondition` in words.

### 6. Resolving the target and pinning it

At submission, on the program's read-only session:

1. The name resolves to exactly one table: PostgreSQL by
   `to_regclass` of the quoted name in the home schema or the one given,
   then `relkind`; MySQL and MariaDB by `information_schema.TABLES` with
   the name as stored (a name that matches only in other letters refuses,
   whatever `lower_case_table_names` says); SQLite by `sqlite_schema` in
   `main`. No match is `unknown_table`; more than one, or one that is not
   spelled as stored, is `not_supported` ("ambiguous").
2. **Guards.** A table hidden by the person or the administrator is
   `table_hidden` (exactly as a read is told). A table with any masked
   column refuses the whole proposal (`not_supported`: "changes to a
   table with masked columns are not offered"): its preview, its keys and
   its predicates would tell what the mask keeps back. A proposal never
   names a hidden or masked thing in a refusal beyond what a read on the
   connection is already told.
3. **Pinned** records what execution checks again:

| Pin | PostgreSQL | MySQL, MariaDB | SQLite |
|---|---|---|---|
| connection | approvals `Target` (host, port, database, user, SSH, credential source) and `current_database()`, `current_user` | `Target`, `DATABASE()`, `CURRENT_USER()`, `@@version_comment` vendor | `Target` (absolute path) |
| object identity | `pg_class.oid`, `relkind = 'r'`, `relpersistence`, `relispartition` false, `relhassubclass` false | `TABLES.TABLE_TYPE = 'BASE TABLE'`, `ENGINE = 'InnoDB'`, `CREATE_TIME`, no `WITH SYSTEM VERSIONING` (MariaDB) | `sqlite_schema` row `type = 'table'`, not `CREATE VIRTUAL TABLE`, the SHA-256 of its `sql` |
| shape | each column's name, type, nullability, default expression, identity and generated kind; primary key; unique constraints | the same from `COLUMNS` (with `EXTRA`), `STATISTICS` | `PRAGMA table_xinfo`, `index_list` |
| effects | triggers (`tgisinternal` false), rules, RLS (`relrowsecurity`, `relforcerowsecurity`), inbound and outbound foreign keys and their actions | `TRIGGERS`, inbound and outbound `REFERENTIAL_CONSTRAINTS` | triggers in `sqlite_schema`, `foreign_key_list` of every table, `PRAGMA foreign_keys` |

   The fingerprint is the SHA-256 of these, canonical. Execution reads
   them again inside the transaction, after the lock (§9); any difference
   is `stale` ("the table changed since it was reviewed"). A table dropped
   and made again with the same name and shape is caught by `oid` on
   PostgreSQL and `CREATE_TIME` on MySQL and MariaDB; on SQLite only by
   its `sql` text and the full preimage (documented as such).
4. Parameters are read by each column's pinned type; the plan keeps the
   type it read each value as.

### 7. Indirect effects

A change whose effects cannot be bounded and shown is refused at
submission (`side_effects`, naming the kind and the object) and again at
execution (`stale`). Rolling back a preview proves nothing, so no write is
ever run to find out.

| Effect | Decision |
|---|---|
| a trigger on the table (any event, enabled or not), a PostgreSQL rule | refused |
| row-level security on the table (PostgreSQL) | refused |
| a view, materialized view, foreign table, partitioned table, a partition, a table with inheritance children, a virtual table | refused |
| MySQL or MariaDB engine other than InnoDB (MyISAM, MEMORY, Aria, …), a system-versioned table | refused: not transactional, or writes history |
| `DELETE` from a table another table references `ON DELETE CASCADE`, `SET NULL` or `SET DEFAULT` | refused |
| `UPDATE` of a column another table references with an `ON UPDATE` action | refused (keys are never updated; this covers unique non-key columns, and on MySQL any indexed column, which InnoDB lets a foreign key reference) |
| a reference with `NO ACTION` or `RESTRICT`, or an outbound reference | allowed: it can only refuse the change, which rolls back whole |
| `INSERT` that leaves out a column whose default is not a constant (a sequence, a function, a non-constant expression) | refused: a sequence moves outside the transaction |
| `INSERT` that leaves out a column with a constant default or none (nullable) | allowed; the review shows "default: <expression>" or NULL |
| a PostgreSQL `GENERATED ALWAYS` identity key, or a `SET`/`INSERT` of a generated column | refused |
| a stored or virtual generated column, or a MySQL `ON UPDATE CURRENT_TIMESTAMP` column, of a changed row | allowed; the review shows "set by the database" and its after value as unknown |
| an explicit key on MySQL `AUTO_INCREMENT` or SQLite `AUTOINCREMENT` | allowed; the review says the counter may move past the largest key inserted (MySQL keeps that after a rollback) |
| an explicit key on a PostgreSQL `serial` or `BY DEFAULT` identity | allowed; the review says the sequence is not moved |

**Metadata visibility.** An effect that the session's user cannot see is
an effect that cannot be ruled out:

- PostgreSQL's catalogs (`pg_trigger`, `pg_rewrite`, `pg_constraint`,
  `pg_class`, `pg_policy`) are readable by every role: no further check.
- MySQL and MariaDB show a table's triggers only to a user with the
  `TRIGGER` privilege on it, and another table's foreign keys only where
  the user has some privilege on that table. The proposal is refused
  (`metadata_not_visible`) unless the user holds `TRIGGER` on the table,
  and, for a `DELETE` or an `UPDATE` of an indexed column, the referencing
  side is provably complete: the user can read
  `information_schema.INNODB_FOREIGN` (MySQL 8, `PROCESS`) or MariaDB's
  `INNODB_SYS_FOREIGN`, or holds a global privilege that makes every
  table visible. Otherwise the gap is reported, not guessed.
- SQLite: every table's `foreign_key_list` and every trigger is in the
  file: no further check. `PRAGMA foreign_keys` is read and pinned.

### 7a. The Bookshop, as the tests run it

| Proposal | Expected |
|---|---|
| update `orders` 12 `phone` to NULL (structured) | pending; one row; after approval exactly row 12 changed |
| `UPDATE orders SET phone = NULL WHERE placed_at < $1 AND customer_id = $2` | pending; the fixture's matching rows, each shown whole |
| `DELETE FROM orders WHERE id = ?` | `side_effects` (`order_items` cascades) |
| `DELETE FROM order_items WHERE order_id = ?` | pending |
| insert `customers` with explicit `id` | pending; key absent checked |
| insert `customers` without `id` | `not_allowed` (key column missing) |
| update `book_covers` (PostgreSQL, SQLite) | `side_effects` (trigger) |
| update `stock_moves` (PostgreSQL) | `side_effects` (partitioned) |
| `UPDATE orders SET total = total * 2 WHERE id = 1` | `not_allowed` (expression) |
| `UPDATE orders SET phone = NULL WHERE id > 0` over the row limit | `too_many_rows` |

### 8. Lifecycle

```
submitted ─► pending ─┬─► executing ─┬─► committed
                      │              ├─► stale       (rolled back: rows, table or target differ)
                      │              ├─► failed      (rolled back: the database refused; code only)
                      │              └─► uncertain   (COMMIT sent, no answer; never retried)
                      ├─► rejected   (the person)
                      ├─► expired    (time, or the app restarted)
                      ├─► revoked    (grant, level, target, guards, read-only, production, server, deleted)
                      └─► withdrawn  (the program, `--withdraw`)
```

- **One owner.** The backend's proposals actor (`backend/proposals.rs`,
  one task) holds every pending proposal in memory and makes every
  transition. A transition is a compare and swap on the state: only
  `pending → executing` starts a write, and it happens once.
- **Bounded.** Pending at most per connection as §2 sets, 100 in all;
  more is `queue_full`. Terminal proposals stay in memory for an hour (at
  most 1,000, oldest out) for `proposal` to answer quickly; after that the
  log (below) answers.
- **Restart.** Pending proposals are not kept: a program must not be able
  to queue a change that outlives the person's session, and a plan of
  rows read hours ago is stale anyway. On start every proposal the log
  holds as pending is marked `expired` (reason `restart`), and one held as
  `executing` is marked `uncertain`: the app may have died after its
  `COMMIT` was sent. Nothing is replayed.
- **Expiry** is checked by the actor's timer and again at each step of
  execution (§9) against the plan's `expires_ms`.
- **The log of calls** keeps each proposal's life in a new table
  (schema 2, migrated forward in place): id, connection id, created,
  expires, state, outcome code, counts (rows matched, written), digest,
  and the time of each transition. No SQL and no values there; the
  submitting call's own row keeps what the caller sent (`sql`, `params`,
  and `request` with the reason), as `query`'s calls do. An older app
  opening a schema 2 log treats it as it treats a newer one.

### 9. Approval and execution

**Review integrity.** The inbox draws a proposal from its `Arc<ChangePlan>`
and holds its digest. Approve sends `Action::ApproveProposal { id, digest
}`. The actor executes only if the proposal is `pending`, its digest is
that digest, it has not expired, and its grant is in force now (the
effective state of `App::programs`, recomputed). Any other is refused to
the desktop with what changed; a second click, a second window, a replayed
action or a duplicate message finds `executing` or a terminal state and
does nothing.

**Queued work is checked again.** An approval takes the proposal to
`executing` and queues its execution behind any other on the connection
(one at a time per connection). When it starts, and again at the commit
boundary, expiry, the grant, the target and `stop` are checked; a
proposal revoked or expired while it waited ends as `revoked` or
`expired`, with nothing opened.

**No transaction waits for a person.** Submission's preview runs on the
program's read-only session, which is released before the answer goes
back. A write transaction is opened only after Approve, on a session the
backend opens for that approval with the person's credentials (as the
library's run session is opened: stored secrets read quietly; a
connection that asks for a password each time refuses with words), and
closed when it ends.

**Execution**, in one transaction, every step bounded by the plan's
timeouts (`lock_timeout`/`innodb_lock_wait_timeout`/`lock_wait_timeout`/
`busy_timeout` 5 s, statement timeout 30 s, 60 s in all); `stop` is asked
before each statement, as `write::not_stopped`:

1. Begin (per engine below). Take the lock.
2. Read the pins again (§6): connection, identity, shape, effects,
   visibility. Any difference: `stale`.
3. **Re-evaluate under the lock.** Updates and deletes: read the plan's
   predicate (structured: its keys) with every column, `ORDER BY` the key,
   at most `rows + 1`; the result must equal the plan's `Before` rows,
   row for row, value for value. Inserts: read the keys; none may exist.
   Any difference (a row more, a row less, another key, another value):
   `stale`.
4. Run the keyed statements the plan makes (`ChangeSet`: each update by
   its key, each delete by its key, each insert with its explicit key),
   each required to affect exactly one row. MySQL and MariaDB count rows
   changed, not found, so a row given the value it holds counts none: there
   an update may affect zero or one (the row is locked and was read in
   step 3, as `mysql/write.rs` reasons), and a warning or a note (a value
   cut or rounded) fails the change, as the person's save does.
5. **Recheck.** Read back each row by key: updated rows hold the plan's
   values in the columns set and their preimage in every other column but
   those §7 shows as set by the database; deleted rows are gone; inserted
   rows exist and hold their values. A value set is compared in its
   contract type's one form (integers and booleans exactly, text byte for
   byte, decimals, dates and timestamps after canonicalising what the
   database reads back), and NULL as NULL; a column the database stores in
   another form (a SQLite `REAL` given an integer) is shown to the person
   in the outcome as it reads back, and differs only where the forms
   differ in value. Any difference:
   roll back, `failed` (`unexpected_effect`).
6. **The commit boundary** (below), then `COMMIT`.

Any failure in 1 to 6 rolls back the whole transaction. Nothing is
retried: a `stale` or `failed` proposal is finished, and the program is
told to propose again after reading the data again.

**Original or transformed.** The statement the program sent is never
run. What runs is its plan's keyed statements, after its predicate was
re-evaluated under a lock that no writer of the table can pass. The
desktop shows both: "As sent" (the SQL and its bindings) and "What will
run" (the lock, the re-check and the keyed statements, from `review::of`).
They are equivalent because, under the lock, the predicate matches exactly
the reviewed rows, and the subset's `SET` values are constants (§4) that
do not depend on the row: the keyed updates write what the original would
have written at that instant, to exactly those rows. Where equivalence
cannot be shown (an expression in `SET`, a `LIMIT`, a join, a trigger) the
subset or §7 has refused it already.

**Per engine, and two writers.** T1 is the approval; T2 another session
that changes the table.

*PostgreSQL.* `BEGIN ISOLATION LEVEL READ COMMITTED`, `SET LOCAL
lock_timeout`, `SET LOCAL statement_timeout`, then `LOCK TABLE ONLY s.t IN
SHARE ROW EXCLUSIVE MODE` for a plan with updates or deletes (`ROW
EXCLUSIVE` for inserts alone). SHARE ROW EXCLUSIVE conflicts with the ROW
EXCLUSIVE lock every `INSERT`, `UPDATE` and `DELETE` takes, with itself
and with every lock DDL takes; it lets reads through. Each statement after
it takes a new snapshot, so step 3 sees every commit before the lock.

| Time | T1 (approval) | T2 | Outcome |
|---|---|---|---|
| a | | `INSERT` a row matching the predicate, `COMMIT` | |
| b | `LOCK TABLE …` granted; step 3 reads | | the new row is read: rows differ, `stale`, nothing written |
| a | `LOCK TABLE …` granted | | |
| b | | `INSERT` a matching row: waits for T1's lock | |
| c | steps 3 to 6, `COMMIT` | proceeds after T1, its row untouched | T1 wrote exactly the reviewed rows, as if before T2 |
| a | | `UPDATE` a reviewed row, not committed | |
| b | `LOCK TABLE …` waits | | |
| c | `lock_timeout` | | `failed` (`busy`), nothing written |
| a | | `ALTER TABLE … ADD COLUMN` committed after review | |
| b | lock; step 2 | | shape differs: `stale` |

Taking SHARE ROW EXCLUSIVE needs `UPDATE`, `DELETE` or `TRUNCATE` on the
table. The privileges each operation needs are read with the pins
(`has_table_privilege`), and a role without them is refused at submission
with `not_allowed` ("the connection's user may not change this table").

*MySQL and MariaDB (InnoDB).* `SET TRANSACTION ISOLATION LEVEL REPEATABLE
READ`, `SET SESSION innodb_lock_wait_timeout = 5, lock_wait_timeout = 5,
foreign_key_checks = 1`, `START TRANSACTION`; `@@transaction_isolation`
(`@@tx_isolation` on older MariaDB) is read and must be `REPEATABLE-READ`.
The table is held first (`SELECT 1 FROM t LIMIT 0 FOR UPDATE`, as
`mysql/write.rs` holds it), which takes its metadata lock until the end, so
step 2's reads of `information_schema` describe a table no DDL can change
under T1. Step 3 is a locking read (`… FOR UPDATE`): under REPEATABLE READ
InnoDB takes next-key locks on every index record it scans and the gaps
before them, so no other session can insert or update a row into the
predicate's range until T1 ends (InnoDB's documented phantom protection
for locking reads; READ COMMITTED turns gap locks off, which is why the
level is forced and checked). Inserts: the locking read of the absent keys
locks their gaps.

| Time | T1 | T2 | Outcome |
|---|---|---|---|
| a | | `INSERT` a matching row, `COMMIT` | |
| b | step 3, locking read | | a locking read reads the latest committed rows: rows differ, `stale` |
| a | step 3 granted (records and gaps locked) | | |
| b | | `INSERT` a matching row: waits on the gap lock | |
| c | steps 4 to 6, `COMMIT` | proceeds after T1 | exactly the reviewed rows |
| a | | `UPDATE` a reviewed row, not committed | |
| b | step 3 waits on its row lock | | `innodb_lock_wait_timeout`: `failed` (`busy`) |
| a | | `ALTER TABLE` | T1's hold waits for it, or it waits for T1 (metadata lock); after it, step 2 finds the shape changed: `stale` |

*SQLite.* `BEGIN IMMEDIATE` (as `sqlite/write.rs`) takes the RESERVED
lock: no other connection can write until T1 ends; readers continue (WAL
or not). `busy_timeout` bounds the wait.

| Time | T1 | T2 | Outcome |
|---|---|---|---|
| a | | `INSERT` a matching row, committed | |
| b | `BEGIN IMMEDIATE`; step 3 | | rows differ: `stale` |
| a | `BEGIN IMMEDIATE` | | |
| b | | `BEGIN IMMEDIATE` or any write: `SQLITE_BUSY` until T1 ends | |
| c | steps 2 to 6, `COMMIT` | proceeds after | exactly the reviewed rows |
| a | | holds a write transaction | |
| b | `BEGIN IMMEDIATE` waits `busy_timeout` | | `failed` (`busy`) |

**The commit boundary and revocation.** Each connection has a revocation
guard (`tokio::sync::RwLock<Epoch>` in the actor). Execution takes it for
reading just before step 6 and checks: the proposal has not expired, its
grant is in force at the current epoch, the connection's target is the
plan's, and `stop` is not set. It holds the guard across `COMMIT` and
until `COMMIT` answers (bounded by the statement timeout). Any lowering
(§3) first marks the connection's pending proposals `revoked` and bumps
the epoch under the write side of the guard, so it waits for at most one
`COMMIT` in flight. The linearization point is the moment step 6 holds
the guard: a lowering before it rolls back (`revoked`); a lowering after
it applies to everything later, and the change it did not stop is
reported `committed`. The desktop says so where the person withdrew the
grant while a change was being saved ("This change was already being
saved when you turned proposals off").

**Timeouts and an unknown commit.** A timeout or cancel before `COMMIT` is
sent rolls back (`failed`, `timeout` or `cancelled`). Once `COMMIT` is
sent, an error, a lost connection or a timeout is `uncertain`: the app does
not know whether it was written, says so, and never sends it again. The
desktop offers "Open the table" (a read) for the person to look; a later
read-only check that the rows now hold the plan's after values is shown as
a hint ("The rows now hold the new values"), and the state stays
`uncertain`.

### 10. Protocol, revision 4

`REVISION = 4`; the command line greets with 4. Added, nothing old
changed:

```rust
Request::Propose { connection: String, proposal: Proposed }   // deny_unknown_fields
enum Proposed {
    Changes { reason: String, changes: Vec<StructuredChange> },
    Sql { reason: String, sql: String, params: Vec<serde_json::Value> },
}
Request::Proposal { id: String }
Request::Withdraw { id: String }
Response::Proposed { proposal: ProposalStatus }
Response::Proposal { proposal: ProposalStatus }
```

- Strict as revision 3: a duplicate key at any depth, an unknown field, a
  `changes` beside a `sql`, a value of another JSON type than its column
  reads, are `invalid_arguments` before anything is read.
- A session below revision 4 cannot send them (not parsed there). A
  command line that needs revision 4 from an older app says `app_too_old`
  (exit 3) before sending anything.
- `reason` is required: 1 to 500 characters, no control characters but
  newline; untrusted text, shown quoted.
- **Who may ask a proposal's status.** Its id (`prop_` and 128 random
  bits, base32) and a connection that is Read for programs now (the grant
  need not be: a revoked proposal must still be told). Anything else,
  another connection's id included, is `unknown_proposal`, whatever
  exists.

**`ProposalStatus`** (what a program is told, never more):

```json
{"proposal":"prop_7q2m…","connection":"Bookshop · staging",
 "status":"pending","created_at":"2026-12-22T10:00:00Z",
 "expires_at":"2026-12-22T10:15:00Z",
 "impact":{"table":"public.orders","operations":{"update":3},
           "columns":["phone"],"rows":3},
 "outcome":null}
```

- `status`: `pending`, `committed`, `rejected`, `expired`, `revoked`,
  `withdrawn`, `stale`, `failed`, `uncertain`. `outcome`, once finished:
  `{"code": …, "rows_written": n, "at": …}`; `code` is a stable word
  (`restart`, `timeout`, `rows_changed`, `table_changed`, `busy`,
  `database_error` with its SQLSTATE or MySQL code only, …); a person's
  rejection note, where they wrote one, is `note` (their words, at most 500
  characters, sent because they typed it for the program).
- **Never**: values, keys, rows, the before or after of anything, the
  SQL, the target's host, database, user or path, the person's name, a
  database's error words.
- New refusal codes: `proposals_off` (exit 5), `unknown_proposal` (4),
  `unknown_row` (4: a structured key that finds no row at submission),
  `queue_full` (5), `too_many_rows` (5), `side_effects` (5),
  `metadata_not_visible` (5). Reused: `not_allowed`, `not_parsed`,
  `too_many_statements`, `invalid_params`, `unknown_table`,
  `table_hidden`, `not_supported`, `too_large`, `operations_only`,
  `unknown_connection`.

### 11. Command line

```
tabletist propose <connection> (--json-stdin | --sql-stdin --reason TEXT [--params JSON])
    [--format table|json]
tabletist proposal <id> [--wait SECONDS] [--withdraw] [--format table|json]
```

- `--json-stdin`: one JSON object, `changes` or `sql` with `params`, and
  `reason`, read with `wire`'s strict reader (no key twice, 1 MB).
- `--sql-stdin`: the statement on stdin; `--params` a JSON array in argv
  (shown in the process list: the help says to prefer `--json-stdin` for
  anything private, and the skill uses it).
- **Submitting never implies success.** The answer is the status, with
  `pending` and its expiry; the table format says "Proposed. Nothing has
  been written. A person must approve it in Tabletist." Exit 0 means it
  was submitted.
- `proposal <id>`: the status now. `--wait N` (1 to 600) asks again every
  2 seconds until it is not `pending` or N seconds pass; Ctrl+C stops the
  waiting only. Exit 0 whenever a status was read, whatever it is: the
  status is in the answer, so a script reads it there and never takes
  exit 0 for committed. `--withdraw` withdraws a pending one (exit 5,
  `not_pending`, otherwise).
- Closing the submitting command line leaves the proposal pending: it is
  the app's, not the process's.
- `help`, `help --json` and the completion scripts list both commands;
  `tests/skill.rs` holds `SKILL.md` to them.

### 12. Desktop

Built from existing pieces: the Agents settings tab, the conflict prompt's
layout, Review SQL, the cell grid's read-only table, the held-changes bar.

- **Indicator, never focus.** A pending proposal raises a count on the
  Agents tab and a quiet line in the status bar ("2 changes proposed by
  programs"); no window is raised, no dialog opens, no OS notification
  steals focus, the keyboard stays where it is.
- **Inbox** (Settings › Agents › Proposals, and `:proposals` / a keymap
  command in both looks): one row per pending proposal: connection with
  its environment colour, table, operation and row count, "Sent by a
  program through the command line" with the session's claimed client
  name and project marked as claimed, the time left, the reason quoted.
- **Review** opens on a click or Enter on a row (opening is not
  approving): the target in words (connection, environment, driver, host
  or file, database, user), the reason quoted and marked as the
  program's words, the expiry, **As sent** (the SQL with its bindings, each
  value with its column and type; or "Structured change"), **Rows** (an
  accessible grid: each row's key, every column before and, for updates,
  after; changed cells marked by text and colour; inserts' values with
  defaults and database-set values written as such; deletes whole),
  **What will run** (the lock, the checks, the keyed statements from
  `review::of`), **Also happens** (each `Effect`), and counts in words
  ("3 rows of public.orders will change").
- **Buttons**: Reject (with an optional "Note to the program") and
  **Approve and save**. Approve is never the default button, has no Enter
  or Space binding while any other control has the keyboard, and is
  enabled one second after the review was last drawn changed (a status
  that moves under the cursor rearms it). Its keymap command
  (`ApproveProposal`) has no key in either look: it is a click, or Space
  on the button after Tab reaches it. Typing in another window or field
  cannot reach it.
- **Status updates** in place: executing ("Saving…"), committed, stale
  (with what differed: "Row 12 changed since it was proposed", "A matching
  row was added", "The table changed"), failed (the database's code and,
  to the person only, its words), uncertain (§9). A stale proposal offers
  no overwrite: the program must propose again.
- **History**: the person's own approvals go into the SQL history as `--
  proposal prop_… approved (n rows of t)`, no values; the Agents tab lists
  the last finished proposals by state.

### 13. Audit and privacy

- The log of calls: the submitting call keeps `sql`, `params` (the values
  as sent) and `request` (structured changes, the reason), as a `query`
  call keeps its statement and values; status and withdraw calls keep the
  id; the proposals table keeps life and counts, no values (§8).
- The app's log and diagnostics name a proposal by its id prefix and
  counts only: no SQL, value, reason, table name or database error words.
- `ChangePlan`, `Proposed`, `Before` and `Binding` implement `Debug`
  without values.
- A refusal names a column or a table only where a read on the
  connection would (never a hidden table, never a masked column's value).
  A database's error reaches the program as its code.

### 14. Skill and docs

`skills/tabletist/SKILL.md` gains "Proposing a change": only where the
person asked for a change; read first; propose with `--json-stdin`;
submitting writes nothing; tell the person it waits for them in
Tabletist; check with `proposal <id> --wait`; on `stale` read again and
propose anew only if the person still wants it; never resubmit blindly,
never loop, never look for another way to write; `proposals_off` means
ask the person. Pages: `agents.md`, `command-line.md`, `editing-data.md`,
`administrator-policy.md`, `connections-file.md`, a new
`proposed-changes.md` in the sidebar.

## Failure states

| What | Program sees | Person sees |
|---|---|---|
| Grant off, Read only | `proposals_off` | nothing |
| Published, Off, read-only, production, no environment | `operations_only`, `unknown_connection`, `proposals_off` | nothing |
| Files, BigQuery, Redis | `not_supported` | nothing |
| Unparsed, two statements, DDL, comment, function, expression | `not_parsed`, `too_many_statements`, `not_allowed` | nothing |
| Masked column on the table, hidden table | `not_supported`, `table_hidden` | nothing |
| Trigger, cascade, rule, RLS, view, non-InnoDB, partition | `side_effects` | nothing |
| Triggers or references not visible to the user (MySQL) | `metadata_not_visible` | nothing |
| Over the row limit, queue full | `too_many_rows`, `queue_full` | nothing |
| Pending | `pending`, expiry | the indicator and the inbox |
| Rejected | `rejected`, note | the history |
| Expired, app restarted | `expired` (`restart`) | the history |
| Grant withdrawn while pending | `revoked` | the history |
| Rows changed, row added, table altered, target changed | `stale` | what differed |
| Lock wait, timeout, constraint, cancel | `failed` with a code | the code and words |
| COMMIT sent, no answer | `uncertain` | "may have been saved", Open the table |
| Approve clicked twice, two windows | one write | the second click finds it saving or done |

## Testing (gates)

The plan names each test. Across batches:

- **Permission matrix**: {Off, Published, Read} × {grant off, grant on}
  × {writable, read-only, production, no environment} × {PostgreSQL,
  MySQL, MariaDB, SQLite, Files, BigQuery, Redis} × {propose, proposal,
  withdraw}, at the service, through a direct wire line that skips the
  command line, and through the CLI; the administrator's `proposals =
  false`, `access_max`, `read_only`, `proposal_rows_max`,
  `proposal_pending_max`; MCP and a revision 3 session cannot send them.
- **Trust**: an upgrade from Phase 2's files and record grants nothing;
  `propose = true` written into `connections.toml` by hand is held;
  a forged record, a deleted anchor, no keyring (session only), version 2
  refused by the Phase 2 reader (a fixture), version 1 kept byte for byte
  without proposals.
- **Lifecycle**: every transition; double approve, two windows, a
  duplicate action, a replayed digest, a digest of another plan; expiry
  while pending and between approval and commit; restart with pending and
  executing in the log; withdraw; queue bounds.
- **Revocation**: grant off, level lowered, target changed, guards
  loosened, read-only, production, server off, connection deleted, each
  while pending, while queued for execution, and during execution before
  and after the commit boundary (a test hook pauses execution at each
  step).
- **Concurrency, per engine** against real servers (the docker fixtures;
  SQLite in process): the §9 timelines, each as a test: a matching insert
  committed before the lock (stale), one attempted after (waits, untouched),
  equal-count key substitution (one row deleted and another inserted so the
  count matches: stale), a value changed in an unset column (stale), an
  uncommitted lock (busy), DDL between review and approval (stale), table
  dropped and made again (stale, PostgreSQL and MySQL by identity).
- **Effects**: each row of §7's table on each engine where the fixture can
  make it, including MySQL without `TRIGGER` privilege and without
  `INNODB_FOREIGN` access (refused), MyISAM (refused), system-versioned
  (MariaDB, refused).
- **SQL subset**: a table-driven parser test per dialect, accepted and
  refused (each row of §4's table, comments, `$1` on MySQL, `?` on
  PostgreSQL, a placeholder in an untypable place, a quoted identifier, a
  name in other letters, unicode and bidi in literals, 20 kB, 100
  placeholders, `WHERE 1 = 1`, `WHERE id = id`, `IN` of 101), fuzzed
  through `cargo test` with seeds against the tokenizer cross-check.
- **Values**: every contract type per engine, decimals exact, NUL, i64
  bounds, null on NOT NULL refused at submission.
- **Preview and execution never write before approval**: row counts and
  checksums of each fixture table before and after submit, reject, expire,
  withdraw, revoke, stale, failed; exactly one change after one approval;
  rollback on a partial failure (a later row's constraint refuses: earlier
  rows not written).
- **Lost commit acknowledgement**: a test driver hook that drops the
  connection after `COMMIT` is sent: `uncertain`, no second write.
- **Disclosure**: no value, key, SQL, host, database error words in any
  answer, refusal, status, the app's log or history; the log of calls
  keeps what the caller sent and nothing the database holds.
- **Desktop** (headless AccessKit, both looks): no focus change or window
  on arrival; Enter and Space with another control focused do nothing;
  Approve disabled for its arming time and after a redraw that changed;
  reject with a note; stale and uncertain shown; keyboard path to Approve
  is Tab then Space only; the grid reads every before/after cell by
  AccessKit name.
- **End to end**: both request forms through the real `tabletist` binary
  against the app's service over SQLite in process and PostgreSQL, MySQL
  and MariaDB where the servers are up; then approve through the headless
  desktop; `proposal --wait` sees `committed`.
- Existing suites unchanged: `query`, `run`, `queries`, Ask, MCP's byte
  for byte answers.

## Out of scope (this phase)

More than one table per proposal; key updates; expressions in `SET`;
`INSERT … SELECT`; upserts; subqueries and joins in predicates; tables
with masked columns; DuckDB, BigQuery, Redis, Files; partitioned tables;
tables with triggers; proposals that survive a restart; approval anywhere
but the desktop; batch approval; editing a proposal before approving it.

## Departures from the brief, and why

1. **A flag beside the level, not a fourth level** (§2): proposing is a
   different right, and a level would make every `AgentAccess` decision
   reconsider it.
2. **`schema` and `table` are separate fields** in structured changes
   (§4), not `"public.orders"`: a table's name may hold a dot.
3. **No environment set refuses** (§2), as production does.
4. **Comments in proposed SQL are refused** (§4): the person approves what
   they read, and a comment can say anything.
5. **Tables with any masked column, or triggers, are refused whole**
   (§6, §7) rather than partly supported.
6. **The submitted statement never runs** (§9): its plan's keyed
   statements run after its predicate is re-evaluated under a lock; both
   are shown.
7. **Exit 0 for any status read** (§11): the status is in the answer.
8. **Examples use `phone` and `email`**: the Bookshop has no `status`.
9. **Status needs Read now, not the grant** (§10), so that a revoked
   proposal can still be told.
