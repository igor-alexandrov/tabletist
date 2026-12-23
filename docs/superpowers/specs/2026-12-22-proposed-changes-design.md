# Phase 3: changes programs propose and a person approves

A program that may read a connection can ask for a change to one table of
it: structured rows by key, or one `INSERT … VALUES`, `UPDATE … WHERE` or
`DELETE … WHERE` with bound values. Tabletist checks it, reads what it
would touch in one consistent read-only preview, and holds it in memory as
a **proposal**. Nothing is written. The person sees it in the desktop
exactly as it would run. One explicit approval writes it once, in one
transaction, and only while the database still holds exactly the rows and
the table the person saw. Anything else writes nothing and says so.

The plan is `docs/superpowers/plans/2026-12-22-proposed-changes.md`.
Earlier phases: `2026-12-19-universal-read-access-design.md` (#491),
`2026-12-20-cli-first-access-design.md` (#495),
`2026-12-21-published-queries-design.md` (#500). The 2026-10-13 MCP plan's
approved writes are history only.

```
tabletist propose "Bookshop · staging" --json-stdin <<'JSON'
{"reason":"Customer asked us to remove the old phone number",
 "changes":[{"op":"update","schema":"public","table":"orders",
             "key":{"id":12},"set":{"phone":null}},
            {"op":"update","schema":"public","table":"orders",
             "key":{"id":11},"set":{"phone":null}}]}
JSON

tabletist propose "Bookshop · staging" --sql-stdin --reason "Drop phones of a customer's early orders" \
    --params '[5, 12]' <<'SQL'
UPDATE public.orders SET phone = NULL WHERE customer_id = $1 AND id < $2
SQL

tabletist proposal prop_7q2m… --format json
```

## What exists (read from the code at 750e4e59, 2026-12-22)

- **Levels**: `connections::AgentAccess { Off, Published, Read }`,
  `connections.toml` version 13, every decision an exhaustive `match`
  (`tests/agent_access.rs`). The administrator's `access_max` and
  `read_only` (`managed.rs`) only lower.
- **Approvals**: `approvals.json` (`approvals.rs`, `Record` version 1,
  `deny_unknown_fields`) anchored in the OS keyring (`approvals/store.rs`);
  `in_force` takes the least of the files, the administrator and the
  verified record; `Held` feeds the held-changes bar and Review
  programmatic access. `connections::target::Target` names every
  `ConnectSpec` field but not the environment or the read-only state.
  Without a keyring, kept approvals last the session.
- **Access service** (`tabletist-access`): `wire.rs` at `REVISION = 3`;
  `Service::serve_cli_at(io, origin, revision)` refuses a request only when
  `request.revision() >= OPERATIONS_REVISION && revision <
  OPERATIONS_REVISION` (`service.rs`), and the in-process client in
  `backend/agents.rs` always serves revision 3. `Gateway` has no write
  method. The log of calls (`log.rs`, SQLite, schema 1) is a writable file
  in the state directory.
- **Writes the person makes**: `tabletist_db::ChangeSet` (`write.rs`),
  `Dialect::update_row`/`insert_row`/`delete_row` builders, per-engine
  saves (`pg/write.rs`, `mysql/write.rs` holding the table with `SELECT 1
  … LIMIT 0 FOR UPDATE`, `sqlite/write.rs` with `BEGIN IMMEDIATE`),
  `WriteOutcome`, and `review::of` for Review SQL. MySQL's count of an
  update is rows changed, not found; a warning or note fails a save.
- **Bookshop fixtures**: `orders (id, customer_id, email, phone,
  placed_at, total)`, integer key, no `status`; `order_items` references
  `orders` `ON DELETE CASCADE`; `book_covers` has triggers (PostgreSQL,
  SQLite); `stock_moves` is partitioned (PostgreSQL).

## Decisions

### 1. Words

- A **proposal** is a program's request as Tabletist checked and
  previewed it. Immutable; a different change is a new proposal.
- Its **plan** (`ChangePlan`, §5) holds every statement that would run,
  already built with its bound values, and every condition under which it
  may run. It is the only thing executed and the only thing the desktop
  shows; approval names it by its **digest**.
- **Approve and save** is the person's one action that writes it. No
  approval request, flag, rule, API or MCP tool exists.
- A **proposal grant** lets programs submit proposals for named tables
  and operations of one connection. It never writes anything itself.

### 2. The grant, and who may propose

A grant beside the level, never a level: Read never implies it.

- **Anchored only.** A proposal grant is in force only from a record the
  keyring anchor verifies. Without a keyring, or with an unverified
  record, proposals are off (`proposals_off`), even where the person kept
  other grants for the session.
- **What it binds**, stored in the record's own `proposals` map, one
  entry per connection beside `connections` (departure 11; the shape
  built in batch 1 is in departure 12):

```rust
pub struct ProposeGrant {
    pub environment: Environment,      // Local, Dev or Staging when approved
    pub writable: bool,                // read-only state when approved: must be false
    pub tables: Vec<AllowedTable>,     // exact tables and operations
    pub rows: u32,                     // most rows one proposal touches (1..=100)
    pub bytes: u32,                    // most bytes of values and preview (<= 1 MB)
    pub pending: u32,                  // most pending on the connection (1..=10)
    pub expiry_s: u32,                 // 60..=3600
}
pub struct AllowedTable { pub schema: String, pub table: String, pub operations: Ops } // insert/update/delete
```

  together with the `target` and `guards` `Granted` already holds.
- **Effective** (every test an exhaustive `match` on `AgentAccess`,
  `Driver`, `Environment`; no `_` arm):

| Condition | Otherwise |
|---|---|
| effective level `Read` | Off: `unknown_connection`; Published: `operations_only` |
| a verified record grants it; the files ask for it (`propose = true`) | `proposals_off` |
| target, guards, environment and writable state now equal the grant's | `proposals_off` (held, §3) |
| environment `Local`, `Dev` or `Staging` (`Production` and `None` refuse) | `proposals_off` |
| writable: `SavedConnection::read_only()` false, no administrator rule forcing read-only | `proposals_off` |
| administrator: no matching rule with `proposals = false` or `access_max` below `read` | `proposals_off` |
| driver `Postgres`, `MySql` (MySQL, MariaDB), `Sqlite`; `DuckDb`, `BigQuery`, `Redis` refuse | `not_supported` |
| the table and operation are in `tables`; never through a Files attachment | `not_allowed` |

- **Limits in force**: the least of the files, the grant and the
  administrator (`proposal_rows_max`, `proposal_pending_max`; an older app
  meets an unknown key and fails closed). Global: 50 pending, 16 MB of
  pending plans, 1 executing and 4 approved-and-queued per connection, 8
  executing or queued in all.
- **MCP** never proposes. Sessions below revision 4 cannot send the new
  requests (§10).

### 3. Trust and migration

- `connections.toml`: `[connections.agents] propose = true` with its
  tables and limits; absent means off. Version 14 is written only when a
  connection holds it; a file without it stays 13 byte for byte.
- **Record**: version 2 only when some connection has `propose`; Phase 2's
  app refuses it (`Newer`), takes the record as unverified and holds
  everything: fail closed. Without `propose` the record stays version 1
  byte for byte.
- **Nothing grants silently.**
  - `Held::Propose` (the files ask for more than approved: the grant
    itself, a table, an operation, a limit) is never kept by the
    held-changes bar or by Review programmatic access's **Keep all** or
    **Keep one**. It is kept only by its own confirmation, "Let programs
    propose changes to these tables", which lists the connection, its
    environment, writable state, every table with its operations, and the
    limits.
  - Every other record write (a level, a guard, a publication, a
    description, Ask, the server switch) copies the record's own
    `propose` entry, never the files'. A level, target, guard,
    environment or writable change that does not match the grant drops
    the grant from what is in force until it is confirmed again.
- **Upgrade**: no Phase 2 file or record holds a grant; nothing proposes
  until the person confirms one.
- **Lowering** in force at once, in memory (grant off, a table or
  operation removed, level lowered, target, environment or writable state
  changed, guards loosened, administrator, server off, connection
  deleted): the connection's **policy epoch** (§9) increases, and every
  pending or queued proposal of it ends `revoked`.
- **Trust limits** (written in `agents.md`): this protects against
  programs that can write Tabletist's files but not the keyring; not
  against a program with the person's full rights, nor a database user
  that changes the table between review and approval in ways §6 cannot
  see (documented per engine).

### 4. What may be proposed

One table, one transaction, only what the grant allows. The subset is
narrow on purpose: each part of it is proven safe on all three engines.

**Tables accepted**: an ordinary table of the engine (§6) with a primary
key of one or more signed integer columns; every column of a type listed
here, read and compared exactly:

| Engine | Column types |
|---|---|
| PostgreSQL | `smallint`, `integer`, `bigint`, `text`, `varchar(n)`, `numeric(p,s)`, `date`, `timestamp` without zone, `boolean` (all `pg_catalog` types) |
| MySQL, MariaDB | signed `TINYINT`..`BIGINT`, `VARCHAR`, `TEXT`, `DECIMAL(p,s)`, `DATE`, `DATETIME` without fraction |
| SQLite | declared `INTEGER` (and the integer key), `TEXT`, `NUMERIC(p,s)` and `DATETIME` as the fixtures declare them, compared as stored |

Columns a proposal **writes** or **compares** are integer or text only:
those bind on every engine without a cast. Any other column is carried in
the preimage and compared, never written or filtered on.

**Structured** (`--json-stdin` with `changes`): a list of `update`
(`key`, `set`), `delete` (`key`) and `insert` (`values` naming every
column of the table). Every change names the same `schema` (optional:
the home schema) and `table`; names are exact, never split on dots. One
change per key. Values are JSON integers (integer columns), strings
without NUL (text columns) or `null` (nullable columns).

**SQL** (`--sql-stdin`, or `--json-stdin` with `sql` and `params`): one
statement, parsed by sqlparser's dialect, checked positively, then cross
checked with the app's tokenizer (as `check_read`):

| | Accepted | Refused (examples) |
|---|---|---|
| statement | one `INSERT`, `UPDATE` or `DELETE`, optional trailing `;` | two statements, transaction control, DDL, `SET`, `MERGE`, `REPLACE`, `TRUNCATE`, `CALL`, `EXPLAIN`, `WITH`, comments |
| target | `name` or `schema.name`, resolved exactly once (§6) | alias, `ONLY`, `IGNORE`, `OR REPLACE`/`OR IGNORE`, index hints, partitions |
| `INSERT` | `INSERT INTO t (every column) VALUES (v, …)[, (v, …)]` | a column left out, `DEFAULT`, `SELECT`, `ON CONFLICT`, `ON DUPLICATE KEY`, `RETURNING` |
| `UPDATE` | `UPDATE t SET c = v[, …] WHERE p`; `c` integer or text, not a key column | no `WHERE`, `FROM`, joins, `ORDER BY`, `LIMIT`, `RETURNING`, any expression |
| `DELETE` | `DELETE FROM t WHERE p` | no `WHERE`, `USING`, joins, `ORDER BY`, `LIMIT`, `RETURNING` |
| `v` | a placeholder (`$n` on PostgreSQL, `?` on MySQL, MariaDB, SQLite), or `NULL` | literals (quoting and escapes depend on server settings), casts, functions, columns, named placeholders |
| `p` | `AND`, `OR`, `NOT`, parentheses over `c op v` with `op` one of `=`, `<>`, `!=`, `<`, `<=`, `>`, `>=`; `c IS [NOT] NULL`; `c [NOT] IN (v, …)` (at most 100); `c [NOT] BETWEEN v AND v`; `c` an integer or text column of the table | two columns or two values, `LIKE`, functions, subqueries, `EXISTS`, `COLLATE`, row values, a predicate naming no column |

- Every placeholder stands where a column types it, and its value is read
  as that column's type (integer: JSON integer within the column's range;
  text: JSON string without NUL), or `null` where nullable.
- Bounds: 20 kB of SQL, 100 placeholders, 100 rows of `VALUES` or
  changes, and the grant's `bytes` (at most 1 MB) counted over the values
  as received and over the preview's cells as read.

### 5. The plan

`tabletist-db/src/proposal.rs` (new). Built once at submission and kept as
`Arc<ChangePlan>`.

```rust
pub struct ChangePlan {
    pub dialect: Dialect,
    pub pinned: Pinned,                 // §6, as read in the preview
    pub source: Source,                 // Structured, or Sql { text, bindings } exactly as sent
    pub rows: Vec<Before>,              // updates and deletes: every column of each row, key order
    pub absent: Vec<Key>,               // inserts: keys that must not exist
    pub statements: Vec<Sql>,           // exactly what runs, in order (§9), each with its bound values
    pub limits: PlanLimits,
    pub epoch: u64,                     // the connection's policy epoch at submission
    pub expires: tokio::time::Instant,  // monotonic; wall time only for display
}
```

- `statements` are built from the parsed tree by the dialect's builders
  (`Dialect::predicate`, new, and the `ChangeSet` builders) with names
  quoted and values as parameters: the lock, the pin reads, the locking
  re-read of the predicate (structured: of the keys), each keyed
  statement, and each read back. Execution runs these `Sql` values and no
  other; the desktop draws "What will run" from them, each placeholder
  beside its value. The digest is the SHA-256 of the plan's canonical
  JSON, `statements` included.
- **Preimage**: every column of each row, as the driver reads it; equal
  where `write::same` says so (floats by bits; text and bytes exactly). No
  normalisation, no rounding: a row whose cells cannot be read exactly
  refuses the proposal. A row count proves nothing; the rows are compared
  whole.
- `Debug` prints counts only.

### 6. Resolving, pinning, identity

**Preview** runs on the program's read-only session in **one read-only
transaction with one snapshot**: PostgreSQL `BEGIN READ ONLY ISOLATION
LEVEL REPEATABLE READ`; MySQL and MariaDB `START TRANSACTION READ ONLY,
WITH CONSISTENT SNAPSHOT`; SQLite one read transaction. It resolves the
table, reads the pins and the rows, and ends. Catalog functions are
written schema-qualified (`pg_catalog.to_regclass`,
`pg_catalog.has_table_privilege`, `pg_catalog.current_database()`), so no
function of the user's on the search path answers instead. Every
statement names the table schema-qualified and quoted.

- **Resolution**: exactly one ordinary table. PostgreSQL: its namespace
  is not a temporary one (`pg_temp_*` never resolves; a temporary table
  cannot shadow) and `relpersistence = 'p'`. MySQL and MariaDB: the name as
  stored in `information_schema.TABLES`, on a session that holds no
  temporary table (the preview's and the approval's sessions are opened
  fresh for the call). SQLite: `main` only. A name that matches only in
  other letters, or more than once, refuses.
- **Guards**: a hidden table is `table_hidden`; a table with any masked
  column refuses (`not_supported`).
- **Pins** (read again under the lock at execution, §9):

| Pin | PostgreSQL | MySQL, MariaDB | SQLite |
|---|---|---|---|
| connection | `Target`, `current_user`, database OID (`pg_database.oid` of `current_database()`) | `Target`, `CURRENT_USER()`, `@@server_uuid` (MySQL) or `@@server_id` and `@@hostname` (MariaDB) | `Target`, the file's identity (device and inode, or volume and file index on Windows, by the `same-file` crate already in the lock file) |
| table identity | `pg_class.oid` | InnoDB table id (`INNODB_TABLES.TABLE_ID`, MariaDB `INNODB_SYS_TABLES.TABLE_ID`); not visible (no `PROCESS`): refuse `metadata_not_visible`. `CREATE_TIME` alone is not identity | `PRAGMA schema_version`, the table's `rootpage`, the SHA-256 of its `sqlite_schema.sql` |
| kind | `relkind = 'r'`, not a partition, no inheritance children, no RLS | `BASE TABLE`, `ENGINE = InnoDB`, not system-versioned | `PRAGMA table_list` type `table` (not `virtual`, not `shadow`), not `WITHOUT ROWID` unless keyed by integers |
| shape | columns (name, type, nullability, default, identity, generated), keys, constraints, indexes with their opclasses and expressions | `COLUMNS` with `EXTRA`, `STATISTICS`, `CHECK_CONSTRAINTS` | `table_xinfo`, `index_list`, `index_xinfo` |
| effects | triggers, rules, inbound and outbound references with actions | `TRIGGERS`, references both ways | triggers, every table's `foreign_key_list`, `PRAGMA foreign_keys`, `journal_mode` |
| privileges | `has_table_privilege` for the operations proposed and `UPDATE` (for the lock) | `TRIGGER` and the operations on the table | none |

Trust limits: on PostgreSQL two servers can share a database OID, so the
`Target` (host, port, user, database) is what tells them apart; on MariaDB
`@@server_id` is set by the operator and may repeat. On SQLite a file
replaced by another at the same path has another identity, and a schema
change anywhere in the file (`schema_version`) makes every proposal of
it stale.

### 7. Refused effects

Refused at submission (`side_effects`, naming the kind) and found again
under the lock at execution (`stale`). No write runs to find out.

- A trigger (any, enabled or not) or a PostgreSQL rule; row-level
  security; a view, foreign, partitioned, partition, inherited, virtual or
  shadow table; a non-InnoDB or system-versioned MySQL/MariaDB table.
- **Generated or implicit values**: any generated column; any identity
  `ALWAYS`; MySQL `ON UPDATE CURRENT_TIMESTAMP`; MySQL and MariaDB
  `AUTO_INCREMENT` on a table proposed for `INSERT` (an explicit key
  still moves its counter, which a rollback does not put back). Inserts
  name every column, so no default is used; PostgreSQL sequences are not
  touched by an explicit key.
- **Executable effects in the table's definition**: on PostgreSQL any
  check constraint (departure 57), and an index expression, partial
  index predicate, exclusion constraint, column type, domain, collation,
  operator or operator class not in `pg_catalog`; on MySQL and MariaDB a
  functional index, and a check that calls anything but the built-ins
  list; on SQLite an expression or partial index, `foreign_keys` off or
  `ignore_check_constraints` on (departure 58). (A function of the user's can do
  anything; a built-in one cannot write.)
- **SQLite conflict resolution**: every statement says `OR ABORT`
  (`INSERT OR ABORT`, `UPDATE OR ABORT`), so a table's `ON CONFLICT
  REPLACE` cannot delete other rows. `journal_mode` `OFF` or `MEMORY`
  refuses: there is no rollback to rely on.
- **References**: a `DELETE` where another table references this one with
  `CASCADE`, `SET NULL` or `SET DEFAULT`; an `UPDATE` of a column another
  table references with an `ON UPDATE` action (on MySQL any indexed
  column, which InnoDB lets a reference name). `NO ACTION` and
  `RESTRICT` are allowed: they can only refuse, which rolls back whole.
- **Visibility**: what the user cannot see cannot be ruled out. MySQL and
  MariaDB show a table's triggers only with the `TRIGGER` privilege, and
  references from tables the user has no privilege on not at all: the
  references are enumerated from `INNODB_FOREIGN` (MySQL) or
  `INNODB_SYS_FOREIGN` (MariaDB), which needs `PROCESS`; otherwise
  `metadata_not_visible`. As built, every proposal there needs both
  (departure 24), whatever its operation.
  PostgreSQL's catalogs and SQLite's schema are visible to every user.

**The Bookshop, as the tests run it** (the fixture's tables, in a schema
or database each test makes for itself):

| Proposal | Expected |
|---|---|
| update `orders` 11 and 12, `phone` to NULL (structured) | pending; two rows; after approval exactly those changed |
| `UPDATE orders SET phone = NULL WHERE customer_id = $1 AND id < $2` | pending; the matching rows, each whole |
| `DELETE FROM order_items WHERE order_id IN ($1, $2)` | pending |
| `INSERT INTO customers (id, name, email, phone) VALUES ($1, $2, $3, NULL)` | pending; key absent checked |
| `DELETE FROM orders WHERE id = $1` | `side_effects` (`order_items` cascades) |
| `INSERT INTO customers (id, name, email) VALUES …` | `not_allowed` (a column left out) |
| update `book_covers` (PostgreSQL, SQLite) | `side_effects` (trigger) |
| `UPDATE orders SET phone = '1'` … | `invalid_statement` (literal; departure 63) |
| `UPDATE orders SET phone = NULL WHERE id > $1` over the rows limit | `too_many_rows` |

### 8. Lifecycle and status

```
pending ─┬─► executing ─┬─► committed
         │              ├─► stale       (rolled back: rows, table, target or policy differ)
         │              ├─► failed      (nothing written: refused, a timeout, a cancel, no session)
         │              └─► uncertain   (admitted to commit; no answer; never retried)
         ├─► rejected   (the person)
         ├─► expired    (also from executing, before commit admission)
         └─► revoked    (also from executing, before commit admission)
```

- **One owner**: the backend's proposals actor (`backend/proposals.rs`)
  holds every proposal in memory and makes every transition by compare
  and swap. Only `pending → executing` starts a write, once.
- **Status lives in memory only**, bounded (pending as §2; finished ones
  for one hour, at most 500). After a restart every id is unknown
  (`unknown_proposal`): pending ones are gone, and an execution the app
  died in is never looked up or replayed. No file decides a status.
- **Expiry** is a monotonic instant (`tokio::time::Instant`), checked by
  the actor's timer and at each admission (§9).
- **Audit events**: the log of calls records each call and each
  transition as an event: proposal id, connection id, operation kind,
  counts, state, outcome code, times. It never holds the SQL, bindings,
  reason, table or column names, keys, row digests, or the plan's digest,
  and is never read back for a status or a decision. `sql` and `params`
  are NULL on these rows; no schema change.

### 9. Approval and execution

**Review integrity**: the desktop holds the plan's digest; Approve sends
`ApproveProposal { id, digest }`; the actor goes on only for a pending
proposal with that digest. A second click, window or duplicate finds it
executing or finished and does nothing.

**No transaction waits for a person**: the preview's read-only
transaction ends before the answer is sent. A write session is opened
only after Approve, by the backend with the person's credentials, read
quietly (a connection that asks for a password each time refuses), and
closed when it ends.

**Policy epoch admission.** Each connection has a counter, raised by
every change of its effective grant (§3), even one that is later undone
(A to B to A raises it twice, so an old proposal never passes as new).
The actor compares the plan's `epoch` with the current one, under a
mutex held only for the comparison and the state change, never across
database I/O, at four admissions:

1. **enqueue** (Approve),
2. **start** (its turn in the connection's queue),
3. **pre-DML** (after the re-check, before the first change),
4. **commit** (before `COMMIT`): the state becomes `committing` under the
   mutex, and only then is `COMMIT` sent.

A lowering takes the same mutex: before admission 4 it wins and the
transaction rolls back (`revoked`); after it, the change was already
committing, is reported as it ends (`committed` or `uncertain`), and the
desktop says that it was already being saved. Expiry and `stop` are
checked at the same four points. A cancel (the person, the app quitting)
before admission 4 rolls back; after it, nothing is cancelled.

**Execution**, in one transaction, timeouts per statement (5 s lock
waits, 30 s statements, 60 s in all); each step runs the plan's own `Sql`:

1. Begin and **lock first**, then everything else.
2. Read the pins again (§6); any difference: `stale`.
3. Re-read the predicate's rows (structured: the keys), every column,
   `ORDER BY` the key, at most `rows + 1`, as a current, locking read;
   they must equal the plan's rows exactly; inserts' keys must be absent.
   Otherwise `stale`.
4. Admission 3; the keyed statements, each affecting exactly one row
   (MySQL and MariaDB: zero or one for an update, the row being locked and
   read; any warning or note fails).
5. Read back each row by key with a current read: updated rows hold the
   values set and their preimage elsewhere; deleted rows are gone;
   inserted rows hold their values. Otherwise `failed`
   (`unexpected_effect`).
6. Admission 4, `COMMIT`.

Any failure before admission 4 rolls back everything. Nothing is retried.

**The statement sent never runs.** What runs is the plan's keyed
statements after the predicate was re-read under a lock no writer of the
table passes. They write what the original would write at that instant,
to exactly those rows: the subset's values are bound constants that do
not depend on the row, and §7 has refused every effect beyond the rows
named. The desktop shows "As sent" and "What will run".

**PostgreSQL**: `BEGIN ISOLATION LEVEL READ COMMITTED`, `SET LOCAL
lock_timeout`, `SET LOCAL statement_timeout`, `LOCK TABLE ONLY s.t IN
SHARE ROW EXCLUSIVE MODE` for every plan, inserts included. It conflicts
with the lock each `INSERT`, `UPDATE` and `DELETE` takes, with itself and
with DDL, and lets reads through; each later statement takes a new
snapshot, so step 3 sees every commit made before the lock.

| T1 (approval) | T2 | Outcome |
|---|---|---|
| | inserts a matching row, commits | |
| lock, step 3 | | the row is read: `stale` |
| lock granted | | |
| | inserts a matching row: waits | |
| steps 3 to 6 | proceeds after T1 | exactly the reviewed rows |
| | updates a reviewed row, uncommitted | |
| lock waits | | `lock_timeout`: `failed` (`busy`) |
| | `ALTER TABLE`, committed after review | |
| lock, step 2 | | shape differs: `stale` |
| | drops and remakes the table | |
| lock, step 2 | | another OID: `stale` |

**MySQL and MariaDB (InnoDB)**: on the fresh session `SET SESSION
TRANSACTION ISOLATION LEVEL REPEATABLE READ`, `SET SESSION
innodb_lock_wait_timeout = 5, lock_wait_timeout = 5, foreign_key_checks =
1`; then `START TRANSACTION`; then `@@SESSION.transaction_isolation`
(MariaDB before 11.1: `@@SESSION.tx_isolation`) is read inside the
transaction and must be `REPEATABLE-READ`. Step 1 holds the table
(`SELECT 1 FROM t LIMIT 0 FOR UPDATE`), taking its metadata lock until
the end, before step 2 reads `information_schema`. Step 3 is `SELECT …
FROM t FORCE INDEX (PRIMARY) WHERE p ORDER BY key FOR UPDATE`: a scan of
the primary key whose next-key locks cover every record it passes and the
gaps between them, the supremum included where it reads to the end, so
no row can be inserted into or moved into the predicate until T1 ends,
whatever index the optimizer would have chosen. Reads back are locking
reads (current, not the snapshot).

| T1 | T2 | Outcome |
|---|---|---|
| | inserts a matching row, commits | |
| step 3 (a current read) | | read: `stale` |
| step 3 granted | | |
| | inserts a matching row: waits on the gap | |
| steps 4 to 6 | proceeds after T1 | exactly the reviewed rows |
| | updates a reviewed row, uncommitted | |
| step 3 waits | | `innodb_lock_wait_timeout`: `failed` (`busy`) |
| | `ALTER TABLE` | waits for T1's metadata lock, or T1's hold waits for it and step 2 finds the change: `stale` |

**SQLite**: `BEGIN IMMEDIATE` takes the write lock: no other connection
writes until T1 ends; `busy_timeout` bounds the wait. Every statement says
`OR ABORT`.

| T1 | T2 | Outcome |
|---|---|---|
| | inserts a matching row, commits | |
| `BEGIN IMMEDIATE`, step 3 | | read: `stale` |
| `BEGIN IMMEDIATE` | | |
| | any write: busy until T1 ends | |
| steps 2 to 6 | proceeds after | exactly the reviewed rows |
| | holds a write transaction | |
| `BEGIN IMMEDIATE` waits | | `busy_timeout`: `failed` (`busy`) |
| | `ALTER TABLE` or another table's DDL, committed | `schema_version` differs: `stale` |

**An unknown commit**: an error, a lost connection or a timeout after
admission 4 is `uncertain`. The app says it may have been saved, offers
to open the table, and never sends it again.

### 10. Protocol, revision 4

`REVISION = 4`, `PROPOSALS_REVISION = 4`; the command line greets with 4.

```rust
Request::Propose { connection: String, proposal: Proposed }   // deny_unknown_fields
enum Proposed {
    Changes { reason: String, changes: Vec<StructuredChange> },
    Sql { reason: String, sql: String, params: Vec<serde_json::Value> },
}
Request::Proposal { id: String }
Response::Proposal { proposal: ProposalStatus }
```

- The service's revision check becomes general: a request whose
  `revision()` is above the session's is refused unread, whatever the
  numbers (today's check names revision 3 only). The in-process client
  in `backend/agents.rs`, which serves revision 3, is tested sending the
  new requests and refused.
- Strict reading as revision 3 (duplicate keys at any depth, unknown
  fields, `changes` beside `sql`, a value of the wrong JSON type):
  `invalid_arguments`. An app of revision 3: `app_too_old` (exit 3).
- `reason`: 1 to 500 characters, no control characters but newline;
  shown to the person quoted, as the program's words; never logged.
- **Status** is told only while the connection is Read for programs now,
  its target, environment and writable state are those of submission, and
  the table is still visible (not hidden, no masked column). Otherwise,
  and for any id not in memory, `unknown_proposal`.

```json
{"proposal":"prop_7q2m…","connection":"Bookshop · staging","status":"pending",
 "created_at":"2026-12-22T10:00:00Z","expires_at":"2026-12-22T10:15:00Z",
 "impact":{"operation":"update","rows":2},"outcome":null}
```

  `status` is one of §8's; `outcome`, once finished, `{"code": …,
  "rows_written": n}` with a stable code (`rows_changed`, `table_changed`,
  `policy_changed`, `busy`, `timeout`, `database_error` with its SQLSTATE
  or MySQL code). Never a value, key, row, SQL, table or column name,
  host, database, user, path, the person's words, or a database's error
  words.
- New codes: `proposals_off` (exit 5), `unknown_proposal` (4),
  `unknown_row` (4), `queue_full` (5), `too_many_rows` (5),
  `side_effects` (5), `metadata_not_visible` (5),
  `invalid_statement` (2), `not_allowed` (5).

### 11. Command line

```
tabletist propose <connection> (--json-stdin | --sql-stdin --reason TEXT [--params JSON]) [--format table|json]
tabletist proposal <id> [--format table|json]
```

- `--json-stdin` keeps values out of the process list; the help says so
  and the skill uses it. Submitting answers the status, `pending`, and
  "Nothing has been written. A person must approve it in Tabletist."
  Exit 0 means submitted (or, for `proposal`, a status was read): the
  status is in the answer.
- Closing the command line leaves the proposal pending. `help`, `help
  --json`, completion and `tests/skill.rs` cover both commands.
- Withdrawing, waiting and notes to the program are left out of this
  phase.

### 12. Desktop

- **Indicator, never focus**: a count on the Agents tab and a status-bar
  line. No window raised, no dialog opened, no OS notification, the
  keyboard stays where it is.
- **Inbox** (Settings › Agents › Proposals, and a keymap command in both
  looks): connection and environment, table, operation, rows, time left,
  "Sent by a program through the command line" with its claimed client
  and project marked as claimed, the reason quoted.
- **Review**: target in words; the reason as the program's words; **As
  sent** (the SQL and each binding with its column, or "Structured
  change"); **Rows** (an accessible read-only grid, each row's key and
  every column before and, for updates, after, changed cells marked by
  text as well as colour; inserts' rows whole; deletes' rows whole);
  **What will run** (the plan's statements, each placeholder beside its
  value); counts in words.
- **Approving takes two deliberate acts**: a checkbox "I have checked the
  N rows above", then **Approve and save**. Approve is disabled until the
  box is ticked and for one second after the review last changed; any
  change unticks the box. Neither is focused when the review opens;
  Enter activates neither; no key in the keymap approves. Space works only
  on the control the person moved the keyboard to. **Reject** is beside
  it.
- **Outcomes** in place: saving, committed, stale with what differed,
  failed (the code, and the database's words to the person only),
  uncertain. A stale proposal offers no overwrite.
- **History**: the person's approvals go into the SQL history as
  "Approved a proposed change (2 rows)", with no table, SQL or value.

### 13. Privacy

- Never in the app's log, the log of calls, the SQL history, diagnostics
  or any answer: the SQL, bindings, reason, table and column names, keys,
  row values or digests. The desktop shows them to the person only.
- `ChangePlan`, `Proposed`, `Before` and bindings print counts only in
  `Debug`.
- A refusal names a table or column only where a read of the connection
  would; a database error reaches the program as its code.

### 14. Skill and docs

`skills/tabletist/SKILL.md`: propose only what the person asked for; read
first; `--json-stdin`; submitting writes nothing; tell the person it
waits in Tabletist; check with `proposal <id>`; on `stale` read again and
propose anew only if the person still wants it; never resubmit in a loop
or look for another way to write; `proposals_off` means ask the person.
Pages: a new `proposed-changes.md`, `agents.md`, `command-line.md`,
`editing-data.md`, `administrator-policy.md`, `connections-file.md`.

## Failure states

| What | Program | Person |
|---|---|---|
| No grant, no keyring, record not verified | `proposals_off` | nothing |
| Published, Off, read-only, production, no environment, admin | `operations_only`, `unknown_connection`, `proposals_off` | nothing |
| Files, BigQuery, Redis | `not_supported` | nothing |
| Table or operation not granted | `proposals_off` | nothing |
| Outside the subset (§4), literal, comment, expression, values that do not fit the statement | `invalid_statement` | nothing |
| Not the primary key, a value of another kind, an operation the database user may not run | `not_allowed` | nothing |
| Hidden table, masked column | `table_hidden`, `not_supported` | nothing |
| Trigger, cascade, generated, auto increment insert, user function in the definition, a check (any on PostgreSQL; outside the built-ins list on MySQL and MariaDB), references or checks not enforced, virtual, journal off | `side_effects` | nothing |
| Triggers, references or identity not visible | `metadata_not_visible` | nothing |
| Over the limits | `too_many_rows`, `too_large`, `queue_full` | nothing |
| Pending | `pending` | indicator and inbox |
| Rejected, expired, revoked | that status | the inbox's recent list |
| Rows, table, target or policy differ at approval | `stale` | what differed |
| Timeout, lock wait, constraint (a deferred one refused at `COMMIT` too), cancel | `failed` | code and words |
| No answer to `COMMIT` | `uncertain` | "may have been saved" |
| App restarted | `unknown_proposal` | nothing pending |

## Testing (gates)

- **Permission matrix**: level × grant (none, files only, record only,
  both) × keyring (anchored, none) × environment × writable × driver ×
  table and operation granted, at the service, by direct wire lines, and
  through the CLI; the administrator's keys; MCP and revision 3 sessions
  (the in-process client included) refused unread.
- **Trust**: Phase 2 files and record grant nothing; `propose = true`
  written by hand is held; Keep all, Keep one and the held bar never keep
  `Held::Propose`; an unrelated approval keeps the record's grant and
  never the files'; no keyring means off; version 2 refused by Phase 2's
  reader; version 1 byte for byte.
- **Lifecycle**: every transition; double approve, two windows, a stale
  digest; expiry by a paused monotonic clock; restart forgets; bounds of
  pending, bytes, executing and queued.
- **Policy epoch**: a lowering at each of the four admissions (a test
  hook pauses execution between steps); A to B to A between submission
  and approval (`revoked` or `stale`, never committed); no lock held
  while a statement runs (a test lowers while step 3 waits on a lock and
  sees it take effect at once).
- **Concurrency, per engine, on real servers**: each test makes its own
  schema (PostgreSQL), database (MySQL, MariaDB) or file (SQLite) from
  the Bookshop fixture with the privileged test URL, and drops it; a
  second connection plays T2 for every row of §9's tables; two approvals
  of two proposals on the same rows at once (one commits, one is stale);
  equal-count key substitution (stale); a change to a column not set
  (stale).
- **Refusals per engine**: every item of §7 the engine can make, a user
  without `TRIGGER`, without `PROCESS` (identity and invisible
  references refused), a reference from a table the user cannot see
  (refused), MyISAM, a system-versioned table, a functional index, a
  user function in a check (PostgreSQL), `ON CONFLICT REPLACE` (SQLite:
  `OR ABORT` refuses instead of deleting), `journal_mode = OFF`.
- **Subset**: a table-driven parser test per dialect for every row of
  §4, quoted names, names in other letters, temp-table shadowing
  (PostgreSQL), 100 and 101 `IN` items, bounds; the tokenizer cross-check.
- **Never written before approval**: each fixture table's rows compared
  before and after submit, reject, expiry, revocation, stale and failed;
  exactly one change after one approval; a later row failing rolls back
  the earlier.
- **Unknown commit**: a hook drops the connection after `COMMIT` is
  sent: `uncertain`, no second write.
- **Disclosure**: none of §13's items in any answer, refusal, status, log
  row, history line or `Debug` output.
- **Desktop** (headless AccessKit, both looks): no focus change on
  arrival; Enter does nothing; Approve disabled until the box is ticked
  and armed; a change unticks; keyboard path Tab, Space, Tab, Space only;
  every grid cell named.
- **End to end**: both forms through the real binary and the app's
  service on SQLite in process, and PostgreSQL, MySQL and MariaDB where
  the servers are up; approved in the headless desktop; `proposal` reads
  `committed`. Existing `query`, `run`, `queries`, Ask and MCP tests
  unchanged.

## Out of scope

More than one table; key updates; expressions, literals and casts;
`LIKE`; columns other than integer and text written or compared;
upserts; joins and subqueries; masked tables; triggers; generated
columns; DuckDB, BigQuery, Redis, Files; withdrawing and waiting from the
command line; notes to the program; proposals across a restart; approval
anywhere but the desktop.

## Departures from the brief, and why

1. **A grant beside the level** (§2), bound to exact tables and
   operations.
2. **`schema` and `table` separate** in structured changes: a name may
   hold a dot.
3. **No environment refuses**, as production does.
4. **Comments, literals and casts are refused** (§4): quoting depends on
   server settings, and the person approves what they read.
5. **Masked, triggered and generated tables are refused whole.**
6. **The sent statement never runs**; its plan does, and both are shown.
7. **Exit 0 whenever a status is told.**
8. **Examples use `phone`**: the Bookshop has no `status`.
9. **No withdraw, wait or notes** in this phase (§11).
10. **No status after a restart**: nothing in a writable file decides a
    status.
11. **The proposal grant is its own map**, `Record.proposals`, not a
    field of `Granted`: `Edit::Grant` (Keep all, Keep one, the bar, a
    level or limit change) replaces a `Granted` whole and cannot carry a
    proposal grant to another target or other guards. Each grant holds
    the `target` and `guards` it was confirmed for; after every edit
    (`apply` and `lowered`) a grant whose connection is not Read on that
    same target with those same guards is dropped, and the record is
    refused on read where one is not bound. A grant is never kept across
    a change and back (A to B to A): only `Edit::Propose` makes one.
    Lowering edits: `Unpropose` and `NarrowPropose` (what both give).
12. **Files key shape**: `propose = [{ table = "public.orders",
    operations = ["update"] }]` with `propose_rows`, `propose_bytes`,
    `propose_pending` and `propose_expiry_secs` (left out: the defaults),
    rather than `propose = true` and a separate list. A file of a version
    before 14 that holds `propose` is refused, not read. The connection
    dialog does not edit it yet; it keeps what the file asks.
13. **Record version**: read only in the version its contents need: a
    version 1 record with `proposals`, or a version 2 record without,
    is `Invalid`; 3 and later are `Newer`.
14. **Proposal ids** are `prop_` and the 32 hex digits of a v4 uuid (122
    random bits), as publication tokens are, not 128 random bits.
15. **Store time** is a `std::time::Instant` the caller passes, not
    `tokio::time::Instant`: tests choose it without pausing a runtime,
    and it is monotonic all the same.
16. **Authority** in the app is `approvals::State::authority()`:
    `Anchored` only where the record was read, verified at the start
    (`why` none), not session-only and its anchor known now; a grant being
    written is not in the record until its write lasts.
17. **A greeting with no revision** is served as revision 2, not 1: the
    command line of the apps before 2026-12-21 sends none and reads
    published queries. Each request names the revision that first had it,
    and the service refuses one above the session's unread.
18. **A grant entry names its schema**, as batch 1 requires; the
    preview matches the catalog's exact names. An entry without one
    (none can be written) would match only a request that names no
    schema, in the session's own.
19. **A preview is two read-only transactions**: the first resolves the
    names the program gave to the catalog's; the grant and the hidden and
    masked guards are checked on those; the second pins the metadata,
    resolves again (a different answer is `busy`), and reads the rows. On
    PostgreSQL the second takes `ACCESS SHARE` on the table first, under
    `search_path = pg_catalog, pg_temp` and the 5 s and 30 s timeouts.
20. **Sizes before rows**: the preview and the write read the rows'
    count and bytes before the rows (a count that differs is
    `unknown_row`; bytes over the grant `too_large`); metadata pins are
    capped at 1 MiB.
21. **Previews are bounded**: 2 reading at once on a connection and 4 in
    all, each counted as pending while it reads (`queue_full`). A write
    revoked or expired keeps its place until its worker ends.
22. **SQLite's lock is tried again**, every 20 ms for up to 5 s, with
    `busy_timeout = 0`: a wait in SQLite's busy handler cannot be
    interrupted. Each try asks `Admission::Waiting` (still current, as
    before the first change), so a stop or a lowering ends it at once.
    The servers' lock waits end by their cancels.
23. **Exit codes** of a proposal read wrong before it is sent:
    `invalid_arguments`, `too_large` and `not_supported` exit 2, as
    `query`'s do; the app's refusals as §10 says.
24. **MySQL and MariaDB need `PROCESS`** (the InnoDB table id, pin 2)
    and must see the table's triggers (the `TRIGGER` privilege): otherwise
    `metadata_not_visible`, never a plan that may miss a trigger.
25. **Status is gated** as §10 says: the connection served at Read now,
    on the same target (a SHA-256 of its spec and where its passwords come
    from, never a credential), environment and writable state, its table
    neither hidden nor masked; the connection told by its listed name. A
    grant withdrawn or narrowed, or guards changed that leave the table
    visible, revoke the proposal, and it is told as `revoked`.
26. **A stopped write** has its statement cancelled and 10 s to roll
    back before its session is let go of; a stop after the commit
    admission is not taken, and one past the grace is `uncertain` only
    if it was committing, otherwise `failed` as `cancelled` or `timeout`.
27. **SQLite file identity** is the device and inode the path names, read
    with `stat` on Unix: nothing is opened beside SQLite's own descriptor,
    since closing any descriptor of a file lets go of every POSIX lock the
    process holds on it. It is compared before and after the open, and
    under the write's lock and after its readback together with SQLite's
    `HAS_MOVED`. Windows keeps a handle's volume and file index (a lock
    there is the handle's, and an open file cannot be renamed). Limits: the
    identity is not held, so an inode reused by a new file at the path
    reads as the same file; its metadata and rows are then compared whole,
    and only the same logical state is written. A rename after the last
    check and before `COMMIT` commits to the file the session holds, which
    SQLite refuses where it can (`SQLITE_READONLY_DBMOVED`).
28. **Bounds before reads**: names at most 256 bytes, at most 256 columns
    named by one change; metadata counts every row and cell (16 bytes a
    row, at least 1 a cell) toward its 1 MiB; a plan's canonical JSON at
    most 8 MiB (`too_large`).
29. **SQLite text that is not UTF-8** is refused (`not_supported`), never
    read as bytes, which a BLOB of the same bytes would read as.
30. **MySQL and MariaDB previews hold the table's definition** from
    before the catalog is read (`SELECT 1 FROM t LIMIT 0`, its metadata
    lock held to the end, 5 s to take it); a definition changed since the
    snapshot (1412) is `busy`.
31. **An `AUTO_INCREMENT` column that is not the key** is never set
    (`side_effects`): a value past the counter moves it.
32. **The commit admission checks the write's deadline itself**, so a
    write never commits past its 60 s whichever of the timer and its last
    step is seen first.
33. **Same logical state**: a row deleted and inserted again with the
    same key and the same values between the preview and the write reads
    the same and is written; it is the same state the person reviewed.
34. **Programmatic access off is a change of every grant**: the gateway
    tells the actor when the service starts and stops, under the policy's
    lock. Off, no connection is granted (a policy refreshed while off
    included): everything not yet committing is revoked and its write
    stopped, and nothing is previewed, approved, admitted or told. On
    again, connections are granted under new epochs, so what was made
    before stays revoked.
35. **A grant also binds** the environment's rule as the backend reads it
    from the saved connection (`takes_proposals`, checked before any
    preview whatever grant the app gives), the effective limits, and the
    trusted SSH host keys of a connection that goes through SSH.
36. **A preview is bounded whole**: its session opens within the
    connection's open time; the guards' catalog read and the preview
    within the connection's statement time, never past 30 s; a stop or
    timeout cancels them and waits for them to end. Its answer is checked
    for a stop and for the epoch first: one a change overtook says only
    `proposals_off` (or `cancelled`), never what it read. Status is decided
    under the policy's lock. A proposal session that does not open is
    logged by a code alone, never by its words.
37. **The inbox is a Proposals view in the Agents tab** (Activity,
    Proposals, Log), not Settings › Agents › Proposals: the review needs
    the room of a tab, and the Agents tab is where programs' work is
    shown already. The keymap's Show proposals opens it in both looks
    (⌥⇧⌘P, `:proposals`, and `p` in the Agents tab). The actions carry the
    tab they act in: `OpenProposal { tab, id }` (no id for the list),
    `CheckProposal`, `ApproveProposal` and `RejectProposal`, each with the
    id and the digest shown.
38. **The indicator is the Agents tab's title and the sidebar's Agents
    line**: "Agents (1 waiting)" on the tab and "1 waiting" beside the
    sidebar's Agents, in both looks, stand for the status-bar line. The
    status bar says the keys of the tab in front, which a fixed line would
    crowd. Nothing is raised, focused or notified.
39. **Rows are read as a list, one block a row**, not as a grid: each
    block names the row's key and, column by column, its value before,
    "→ changes to" and its value after, or "(unchanged)"; changed cells
    are marked by those words as well as by colour. A screen reader reads
    each block as one label, in order. Every hidden or control character
    is written out as an escape on a mark of its own (`\u{202E}`), a
    backslash is doubled and a quote within quotes escaped, so no text
    can pass for an escape, a closing quote or NULL; a name that is not
    plain letters is in double quotes, a claimed agent or project within
    “ ” with those escaped; NULL is a word and text is quoted, and nothing
    is cut. The review says so in a line of its own. What it lays out is
    kept for the one review a tab shows, and let go the frame after it is
    no longer drawn.
40. **Approve stays focusable while it waits**, saying why in its name
    ("Approve and save. Tick the box first"), so that Tab goes box,
    Approve, Reject in that order every time; pressed while it waits, it
    does nothing. A screen reader's press counts as a deliberate press of
    the box and of Approve (Approve still needs the box ticked and its
    second); Enter, a held Space, typing and a press that began elsewhere
    never do. Space presses only with the keyboard on the control since
    the frame before and no other key in its frame (Space with Tab, or
    twice, presses nothing). That Space is fixed: a physical Space with no
    modifier, whatever the keymap's file says; no file can bind or unbind
    it, nor the confirmation's Esc.
    Where the box, the buttons and what was not taken do not fit on one
    line, each gets a line of its own.
41. **What the database said is shown by its code**, never its words: the
    words can carry values from other rows.
42. **The grant is edited in the connection editor** (Agents › Proposed
    changes: tables typed with their schema, each operation ticked, none
    by default, and the rows, waiting and expiry limits). Saving asks the
    files for it and opens the confirmation; Cancel there leaves it held.
    Review programmatic access lists a held ask with Review…, which opens
    the same confirmation; Keep all and Turn off leave it as it is. The
    byte limit is not edited: the confirmation shows it.
43. **A save that asks less lowers the grant at once**: none asked
    removes it (`Unpropose`), fewer tables or operations or lower limits
    narrow it (`NarrowPropose`), so asking again needs the confirmation
    again. The policy programs get drops it in the same frame, and the
    actor revokes what was waiting under it.
44. **The confirmation checks what it showed**: its button keeps exactly
    the tables, operations and limits shown, and only while the files,
    the environment and the writable state are still those; otherwise it
    keeps nothing and shows them as they are now. Without the keyring it
    says so and offers only Cancel.
45. **The confirmation is pinned when it opens**: the app keeps, away
    from the view, the target (host or file, database, user, route), the
    guards (tables hidden, columns masked, the administrator's too), the
    environment, the writable state and the grant, under a token of that
    showing. The button grants exactly what was pinned, only while the
    dialog still shows that token and all of it is unchanged; a showing
    replaced by another, even of the same tables, is refused. It shows
    what it reaches and what it hides, never a secret, each name escaped,
    and its facts scroll so that a hundred tables are read and answered in
    a small window. Esc is the keymap's.
46. **The history says an approval once the backend took it**: not as it
    is sent, never for one refused or rejected, and once however often
    it is answered.
47. **A save that grants Read and asks for proposals together** opens the
    confirmation once Read's approval is written, not before.
48. **The statement is read by a grammar of its own first** (batch 4):
    a recursive descent over the app's tokenizer that asks for each
    token where it stands, bounded in depth (16), conditions (100), list
    and `VALUES` rows (100) and placeholders (100) before it keeps
    anything; sqlparser's dialect must then read the same text as one
    statement of the same kind, on a deep stack off the async runtime.
    The order is the reverse of §4's; both must agree, and the plan is
    built from the grammar's tree. The predicate is written by the plan
    (`proposal.rs`) from that tree, every name quoted, every value a
    placeholder of its own, every part in parentheses, not by a new
    `Dialect::predicate`.
49. **Names are read as the engine reads them, or refused**: quoted only
    with the dialect's quote (backticks on MySQL and MariaDB, double
    quotes on PostgreSQL and SQLite); unquoted only plain ASCII, folded
    to lower case on PostgreSQL; a word the engine reads as a value
    without parentheses (`user`, `current_date`, `utc_date` and the
    like) refused unquoted. A name is compared exactly with the
    catalog's, so on MySQL and SQLite a column named in other letters is
    refused rather than matched.
50. **`NULL` is written only where it is written to**: in `SET` and
    `VALUES`. A condition says `IS [NOT] NULL`; a placeholder whose value
    is `null` compares with nothing, as the engine compares it.
51. **A placeholder stands for one kind**: a PostgreSQL `$n` used for an
    integer and a text column (in `SET`, `WHERE` or `VALUES`) is
    refused, typed `null` included. Its bytes count each time it is used.
52. **Inserts go only into tables of integer and text columns**: an
    insert names every column, and a column of another kind is never
    written. SQLite `AUTOINCREMENT` refuses inserts too (it writes
    `sqlite_sequence`), as MySQL's `AUTO_INCREMENT` does.
53. **A statement's rows are counted before they are read**: the count
    and the bytes of the rows its condition finds come first, in the
    snapshot and again under the lock (compared whole); none found is
    `unknown_row`, more than the grant's rows `too_many_rows`, before a
    cell is read.
54. **A plan runs its updates and deletes in key order, then its inserts
    in key order**; a key named twice, by any two operations, is
    refused. A status's `impact.operation` is `insert`, `update`,
    `delete`, or `mixed` for a batch of more than one.
55. **The command line takes `--sql-stdin`, also spelled `--stdin`**,
    with `--reason` (required) and `--params`, one JSON list. The help
    says `--params` is in the process list and `--json-stdin` with
    `sql` and `params` keeps the values out of it.
56. **The review shows each value of a statement with the columns it
    stands for** ("Value 2: 'pending', for status"), and each row as
    updated, deleted (every column, "deleted") or inserted (every
    column, "new"). A batch's card says "Change n rows", its operations
    counted each.
57. **A check constraint runs on every row written**: on PostgreSQL any
    check, validated or not, safe or not, refuses the table before a row
    is read; what its expression calls is never read from the catalog's
    node text. On MySQL and MariaDB a check's clause may call only a
    short list of built-ins that read their arguments alone
    (`CHAR_LENGTH`, `LOWER`, `ABS` …), never one named after a schema;
    anything else, a variable or a comment that runs, refuses the table.
    Neither server takes a sequence in a check.
58. **SQLite's references and checks are read, never assumed**: the
    session turns `foreign_keys` on and `ignore_check_constraints` off,
    and the plan pins both, before the preview and again under the lock;
    either otherwise refuses the table (`side_effects`).
59. **A constraint the database checks at `COMMIT` and refuses is
    `failed`**, with its code (PostgreSQL's SQLSTATE class 23, SQLite's
    `SQLITE_CONSTRAINT` codes), and SQLite's transaction is rolled back.
    `uncertain` is kept for a `COMMIT` whose answer did not come.
60. **A statement's SET counts once for every row it finds**: its values
    times the rows found count against the grant's bytes, and what the
    plan would hold (its values three times a row, its names, the table,
    JSON's escapes at their widest) against the plan's size, after the
    count and before a row is read or a value copied; the rows read are
    measured again the same way before the plan is made.
61. **A placeholder is never part of an operator**: `id>=?` is `>=` and
    `?`. On MySQL and MariaDB `NOT` goes only before parentheses, since
    `HIGH_NOT_PRECEDENCE` reads `NOT c = ?` as `(NOT c) = ?`; elsewhere
    it binds as the standard says.
62. **"What will run" writes placeholders as the engine does**: `$1` on
    PostgreSQL, `? #1` (the first `?`) on MySQL, MariaDB and SQLite.
    Integers are bare, text is quoted, `NULL` is a word.
63. **Refusals say which kind they are**: not granted stays
    `proposals_off`, as in the earlier batches; a statement outside the
    subset or not taking its values is `invalid_statement` (exit 2); a
    change the table does not take is `not_allowed`. None repeats a value,
    a name or the statement.
64. **Doctor counts the connections that take proposals** (batch 5):
    `Response::Status` carries `proposals`, a count, from revision 4
    only; a session below it is told nothing of proposals. Never which
    connections.
65. **Every status but `committed` has a line on standard error**, not
    only `pending`: nothing was written (rejected, expired, revoked,
    stale, failed), being saved (executing, committing), or may have
    been saved and is not to be proposed again (uncertain). The
    status's JSON is unchanged.
66. **Expiry keeps time from the backend's first command**: the
    proposals actor the backend's worker makes, off its runtime, starts
    its timer on the runtime once, at the first command. Before, a
    proposal in the running app never expired (found by the end to end
    tests).
67. **The endpoint's lock is waited for off the runtime, holding
    nothing**: a start waits up to 2 s for a lock a process being
    spawned still holds, on a blocking thread, without the server's
    mutex; a stop during the wait has the last word, and the start then
    ends silently.
68. **Programmatic access turned off revokes**; while the app runs, the
    program is told `revoked` once access is back. Only a restart of the
    app forgets (`unknown_proposal`). After a connection edit that
    leaves it served otherwise (its read-only state, target,
    environment, level or what it hides), the program is told
    `unknown_proposal`, as §10 says, and the desktop `revoked`.
69. **The agent instructions name `propose` and `proposal`**, so
    **Copy agent instructions** teaches them; `capabilities` says
    nothing of proposals, and a program learns from `proposals_off`.
70. **MySQL and MariaDB proposals need `PROCESS` and a direct
    `TRIGGER` whatever the operation** (departure 24 as built; the
    website once said `PROCESS` only for deletes and indexed updates).
    A Compose-style user with `ALL` on its database lacks `PROCESS`. The
    server end to end test asks the server's grants itself: without
    them it holds each form refused `metadata_not_visible` with nothing
    written, and reports the approval part skipped for that engine.
71. **The end to end tests build the program they run** through the
    cargo running them, once a run, so `cargo test --lib` neither misses
    it nor runs an older one; a test binary run without cargo needs
    `cargo build --locked -p tabletist --bin tabletist` first. The
    profile is read from where cargo put the test, in either layout
    (`<target>/<profile>/deps/`, or `<target>/<profile>/build/<package>/<hash>/out/`
    where intermediate files are kept apart by hash); anywhere else the
    test says so rather than guess. `TABLETIST_TEST_PROGRAM`, a full path,
    names a program already built instead: the rpm's `%check` gives the
    one its `%build` made, so release-check builds no second one.
72. **`expired` covers an approved proposal whose time ran out while it
    was written** (the store's check at each admission), and `failed` a
    write cancelled, out of time, or without a session or lock before
    any transaction, as well as one the database refused. The desktop
    says "Expired before it was saved" and "Not saved ({code}). Nothing
    was written."; the command line's notes and the website say the
    same. "It expired before it was approved" stays for an approval the
    store turned down.
73. **Every example proposal is taken as written**: the program's help,
    the skill and the website's command line page show proposals the
    Bookshop takes, with rows to change, and a test proposes each
    through the program. The help's delete went (the Bookshop's
    `order_items` references `orders` `ON DELETE CASCADE`, so a delete
    there is `side_effects`), and its statement uses `?`, as SQLite does.
74. **A restart serves no proposal until it listens**: a start that
    replaces a running server revokes proposals, lets their log go and
    closes the old sessions, under the server's lock and before the old
    listener stops; only a start that listens serves them again, so one
    that then fails leaves nothing to approve. A stop revokes before it
    stops. A start that fails before it touches the running server
    leaves it serving. What is admitted to `COMMIT` is not revoked.
75. **MySQL's partial revokes count no global `TRIGGER`**: with
    `partial_revokes` on, a global grant revoked on one database is
    still listed as global while that database's triggers are hidden,
    and no server function says a table's effective privilege. So there
    only `TRIGGER` granted on the table or its database counts; a
    global one is refused `metadata_not_visible`, at the preview and,
    the pin being read again, at the commit. MySQL will not turn
    `partial_revokes` off while any account has a partial revoke, so
    off, a global grant reaches everything. MariaDB has no partial
    revokes. A test of its own runs on a server started with
    `--partial-revokes=ON` (TABLETIST_TEST_MYSQL_PARTIAL_REVOKES_URL).
